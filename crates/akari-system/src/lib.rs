//! Reads system information straight from /proc and /sys (no extra daemons).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use anyhow::{bail, Result};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Default)]
pub struct CpuInfo {
    pub model: String,
    pub cores: usize,
    pub usage: f32,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct MemInfo {
    pub total: u64,
    pub available: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct DiskInfo {
    pub path: String,
    pub total: u64,
    pub free: u64,
}

/// Keeps the previous /proc/stat sample to compute CPU usage between calls.
pub struct CpuSampler {
    prev: Mutex<Option<(u64, u64)>>,
}

impl Default for CpuSampler {
    fn default() -> Self {
        Self { prev: Mutex::new(None) }
    }
}

impl CpuSampler {
    pub fn sample(&self) -> CpuInfo {
        let mut info = CpuInfo { model: cpu_model(), cores: num_cpus(), usage: 0.0 };
        if let Some((idle, total)) = read_proc_stat() {
            let mut prev = self.prev.lock().unwrap();
            if let Some((pi, pt)) = *prev {
                let dt = total.saturating_sub(pt);
                let di = idle.saturating_sub(pi);
                if dt > 0 {
                    info.usage = (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0);
                }
            }
            *prev = Some((idle, total));
        }
        info
    }
}

fn read_proc_stat() -> Option<(u64, u64)> {
    let s = fs::read_to_string("/proc/stat").ok()?;
    let line = s.lines().next()?;
    let nums: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    if nums.len() < 4 {
        return None;
    }
    let idle = nums[3] + nums.get(4).copied().unwrap_or(0);
    let total: u64 = nums.iter().sum();
    Some((idle, total))
}

pub fn cpu_model() -> String {
    fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split(':').nth(1))
                .map(|x| x.trim().to_string())
        })
        .unwrap_or_else(|| "CPU".into())
}

pub fn num_cpus() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

pub fn memory() -> MemInfo {
    let mut m = MemInfo::default();
    if let Ok(s) = fs::read_to_string("/proc/meminfo") {
        for l in s.lines() {
            let mut it = l.split_whitespace();
            let k = it.next().unwrap_or("");
            let v: u64 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0) * 1024;
            match k {
                "MemTotal:" => m.total = v,
                "MemAvailable:" => m.available = v,
                _ => {}
            }
        }
    }
    m
}

pub fn disk(path: &Path) -> Option<DiskInfo> {
    let c = std::ffi::CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some(DiskInfo {
        path: path.display().to_string(),
        total: st.f_blocks as u64 * st.f_frsize as u64,
        free: st.f_bavail as u64 * st.f_frsize as u64,
    })
}

pub fn uptime_secs() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|x| x.parse::<f64>().ok()))
        .map(|x| x as u64)
        .unwrap_or(0)
}

/// True when an NVIDIA display/3D controller is on the PCI bus (driver installed or not).
pub fn has_nvidia_gpu() -> bool {
    let Ok(rd) = fs::read_dir("/sys/bus/pci/devices") else { return false };
    for ent in rd.flatten() {
        let vendor = fs::read_to_string(ent.path().join("vendor")).unwrap_or_default();
        let class = fs::read_to_string(ent.path().join("class")).unwrap_or_default();
        if vendor.trim() == "0x10de" && (class.starts_with("0x03")) {
            return true;
        }
    }
    false
}

/// IPv4 addresses of this machine (for the LAN access screen).
pub fn ipv4_addresses() -> Vec<String> {
    let out = Command::new("hostname").arg("-I").output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout)
            .split_whitespace()
            .filter(|a| a.contains('.') && !a.starts_with("127."))
            .map(|s| s.to_string())
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Status written by the first-boot setup service (os/rootfs/usr/lib/akari/akari-setup).
pub fn setup_status(path: &Path) -> Value {
    match fs::read(path) {
        Ok(d) => serde_json::from_slice(&d).unwrap_or_else(|_| json!({"phase": "unknown"})),
        Err(_) => json!({"phase": "none"}),
    }
}

/// Saves a picture of the whole screen (X display) as PNG into `dir` and returns its path.
/// Uses `maim`; DISPLAY and XAUTHORITY come from the environment (see akari-core-run).
pub fn capture_screen(dir: &Path) -> Result<std::path::PathBuf> {
    fs::create_dir_all(dir)?;
    let name = format!("akari-{}.png", now_stamp());
    let path = dir.join(name);
    let out = Command::new("maim")
        .args(["--hidecursor", "--format=png"])
        .arg(&path)
        .output()
        .map_err(|e| anyhow::anyhow!("maim を起動できません: {e}"))?;
    if !out.status.success() {
        bail!("画面を保存できませんでした: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(path)
}

fn now_stamp() -> String {
    // local time from the system clock, formatted without extra crates
    let out = Command::new("date").arg("+%Y%m%d-%H%M%S").output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)),
    }
}

// ---------------------------------------------------------------- in-place update
// The work is done by /usr/lib/akari/akari-update (root through sudo for "apply");
// see os/rootfs/usr/lib/akari/akari-update.

/// The build this system runs (written by os/build-image.sh), `{"build": 0}` in development.
pub fn build_info(ui_dir: &Path) -> Value {
    ui_dir
        .parent()
        .map(|d| d.join("build.json"))
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| v.get("build").and_then(Value::as_u64).is_some())
        .unwrap_or_else(|| json!({"build": 0}))
}

/// Asks GitHub for the newest build: `{current, latest: {build, date, size}|null, available}`
/// or `{current, error}`.
pub fn update_check(lib_dir: &Path) -> Result<Value> {
    let script = lib_dir.join("akari-update");
    if !script.exists() {
        bail!("この環境ではアップデートできません（USB から起動した Akari で使えます）");
    }
    let out = Command::new(&script).arg("check").output()?;
    if !out.status.success() {
        bail!("確認できませんでした: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

/// Starts the update to `build` in the background (progress: [`update_status`]).
pub fn update_apply(lib_dir: &Path, build: u64) -> Result<()> {
    let out = Command::new("sudo")
        .arg("-n")
        .arg(lib_dir.join("akari-update"))
        .args(["apply", &build.to_string()])
        .output()?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        let msg = msg.trim().trim_start_matches("akari-update: ");
        bail!("アップデートを始められませんでした: {msg}");
    }
    Ok(())
}

/// Progress of the update (written by akari-update), if one ran since boot.
pub fn update_status(path: &Path) -> Option<Value> {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

#[derive(Debug, Clone, Copy)]
pub enum PowerAction {
    Poweroff,
    Reboot,
}

/// Uses a narrow sudoers rule installed with the image.
pub fn power(action: PowerAction) -> Result<()> {
    let verb = match action {
        PowerAction::Poweroff => "poweroff",
        PowerAction::Reboot => "reboot",
    };
    let st = Command::new("sudo").args(["-n", "/usr/lib/akari/akari-power", verb]).status()?;
    if !st.success() {
        bail!("akari-power {verb} failed");
    }
    Ok(())
}

pub fn snapshot(cpu: &CpuSampler, data_root: &Path) -> Value {
    json!({
        "cpu": cpu.sample(),
        "memory": memory(),
        "disk": disk(data_root),
        "uptime": uptime_secs(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_info_reads_the_image_stamp() {
        let dir = std::env::temp_dir().join(format!("akari-build-{}", std::process::id()));
        let ui = dir.join("ui");
        fs::create_dir_all(&ui).unwrap();
        assert_eq!(build_info(&ui)["build"], 0);
        fs::write(dir.join("build.json"), r#"{"build": 7, "commit": "abc1234"}"#).unwrap();
        assert_eq!(build_info(&ui)["build"], 7);
        fs::write(dir.join("build.json"), "not json").unwrap();
        assert_eq!(build_info(&ui)["build"], 0);
        assert!(update_status(&dir.join("missing.json")).is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reads_proc() {
        let s = CpuSampler::default();
        s.sample();
        let c = s.sample();
        assert!(c.cores >= 1);
        assert!(memory().total > 0);
        assert!(disk(Path::new("/")).unwrap().total > 0);
    }
}
