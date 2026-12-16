//! Which model Akari runs, and how it gets onto the USB stick.
//!
//! The model is never shipped with Akari: on first boot the PC downloads it
//! directly from Hugging Face into `<data>/models`. Downloads resume after a
//! reboot or a dropped connection (HTTP Range requests on a `.part` file).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use serde::Serialize;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Serialize)]
pub struct ModelSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    /// Approximate size, used for the progress bar until the server says otherwise
    pub size_hint: u64,
    pub license: &'static str,
    pub source: &'static str,
}

/// The single model Akari is tuned for (the "careful thinking" mode).
pub const DEFAULT_MODEL: ModelSpec = ModelSpec {
    id: "qwen3.8-27b",
    name: "Qwen3.8 27B",
    file: "Qwen3.8-27B-UD-Q4_K_XL.gguf",
    url: "https://huggingface.co/unsloth/Qwen3.8-27B-GGUF/resolve/main/Qwen3.8-27B-UD-Q4_K_XL.gguf",
    size_hint: 17_700_000_000,
    license: "Apache-2.0",
    source: "Qwen/Qwen3.8-27B (quantized by Unsloth)",
};

/// Picks the model file: the one named in the settings if present, otherwise the
/// default model, otherwise any single .gguf found in the folder.
pub fn resolve_model_file(models_dir: &Path, preferred: &str) -> Option<PathBuf> {
    if !preferred.is_empty() {
        let p = models_dir.join(preferred);
        if p.is_file() {
            return Some(p);
        }
    }
    let d = models_dir.join(DEFAULT_MODEL.file);
    if d.is_file() {
        return Some(d);
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(models_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("gguf"))
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !n.starts_with("mmproj") && !n.starts_with("._")
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct DownloadProgress {
    pub file: String,
    pub downloaded: u64,
    pub total: u64,
    pub bytes_per_sec: f64,
    pub attempt: u32,
    pub message: String,
}

/// Downloads `spec` into `dir`, resuming from `<file>.part`. Retries with backoff.
pub async fn download(
    spec: &ModelSpec,
    dir: &Path,
    mut on_progress: impl FnMut(&DownloadProgress),
) -> Result<PathBuf> {
    tokio::fs::create_dir_all(dir).await?;
    let final_path = dir.join(spec.file);
    if final_path.is_file() {
        return Ok(final_path);
    }
    let part = dir.join(format!("{}.part", spec.file));

    let client = reqwest::Client::builder()
        .user_agent(concat!("akari/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()?;

    let mut progress = DownloadProgress { file: spec.file.to_string(), total: spec.size_hint, ..Default::default() };
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        progress.attempt = attempt;
        match download_once(&client, spec, &part, &mut progress, &mut on_progress).await {
            Ok(()) => break,
            Err(e) => {
                tracing::warn!("model download attempt {attempt} failed: {e:#}");
                progress.message = format!("通信が途切れました。再開します（{attempt}回目）");
                on_progress(&progress);
                if attempt >= 30 {
                    return Err(e);
                }
                tokio::time::sleep(Duration::from_secs((attempt as u64 * 3).min(30))).await;
            }
        }
    }
    tokio::fs::rename(&part, &final_path).await.context("cannot finalize the model file")?;
    Ok(final_path)
}

async fn download_once(
    client: &reqwest::Client,
    spec: &ModelSpec,
    part: &Path,
    progress: &mut DownloadProgress,
    on_progress: &mut impl FnMut(&DownloadProgress),
) -> Result<()> {
    let have = tokio::fs::metadata(part).await.map(|m| m.len()).unwrap_or(0);
    let mut req = client.get(spec.url);
    if have > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let resp = req.send().await?;
    let status = resp.status();
    let (mut file, mut downloaded) = if status == reqwest::StatusCode::PARTIAL_CONTENT {
        let f = tokio::fs::OpenOptions::new().append(true).open(part).await?;
        (f, have)
    } else if status.is_success() {
        (tokio::fs::File::create(part).await?, 0)
    } else if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && have > 0 {
        // already complete
        return Ok(());
    } else {
        bail!("HTTP {status}");
    };
    if let Some(len) = resp.content_length() {
        progress.total = downloaded + len;
    }
    if let Some(free) = akari_system::disk(part.parent().unwrap_or(Path::new("/"))).map(|d| d.free) {
        let need = progress.total.saturating_sub(downloaded);
        if free < need + 256 * 1024 * 1024 {
            bail!("USB の空き容量が足りません（必要 {} GB、空き {} GB）", need / 1_000_000_000, free / 1_000_000_000);
        }
    }

    progress.message.clear();
    let mut stream = resp.bytes_stream();
    let mut last = Instant::now();
    let mut last_bytes = downloaded;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;
        let dt = last.elapsed();
        if dt >= Duration::from_millis(500) {
            progress.downloaded = downloaded;
            progress.bytes_per_sec = (downloaded - last_bytes) as f64 / dt.as_secs_f64();
            last = Instant::now();
            last_bytes = downloaded;
            on_progress(progress);
        }
    }
    file.flush().await?;
    // the last part may still be in memory: say so while it goes to the USB stick
    progress.downloaded = downloaded;
    progress.bytes_per_sec = 0.0;
    progress.message = "受け取りました。USB に書き込んでいます（USB メモリによっては数分かかります）…".to_string();
    on_progress(progress);
    file.sync_all().await.ok();
    progress.message.clear();
    on_progress(progress);
    if progress.total > 0 && downloaded < progress.total {
        bail!("connection closed early ({downloaded} of {} bytes)", progress.total);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_default_then_any() {
        let d = std::env::temp_dir().join("akari-models-test");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert!(resolve_model_file(&d, "").is_none());
        std::fs::write(d.join("small.gguf"), b"x").unwrap();
        std::fs::write(d.join("mmproj-F16.gguf"), b"x").unwrap();
        assert_eq!(resolve_model_file(&d, "").unwrap(), d.join("small.gguf"));
        std::fs::write(d.join(DEFAULT_MODEL.file), b"x").unwrap();
        assert_eq!(resolve_model_file(&d, "").unwrap(), d.join(DEFAULT_MODEL.file));
        assert_eq!(resolve_model_file(&d, "small.gguf").unwrap(), d.join("small.gguf"));
    }
}
