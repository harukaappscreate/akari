use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use akari_agent::Agent;
use akari_models::DownloadProgress;
use akari_native::NativeLib;
use akari_store::{Apps, Chats, Paths, Settings};
use akari_system::CpuSampler;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{broadcast, oneshot, Notify};

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelState {
    Starting,
    Missing,
    /// the NVIDIA driver is being installed; the model download waits so the two
    /// do not compete for the (slow) USB stick
    WaitingForSetup,
    WaitingForDriver,
    Downloading { progress: DownloadProgress },
    Loading { progress: f32, file: String },
    Ready { file: String, info: Value, template_native: bool },
    Error { message: String },
}

pub struct TurnHandle {
    pub cancel: Arc<AtomicBool>,
    pub conversation_id: String,
}

pub struct Config {
    pub data_dir: PathBuf,
    pub ui_dir: PathBuf,
    pub lib_dir: PathBuf,
    pub setup_file: PathBuf,
    pub port: u16,
    pub backends: Vec<String>,
    pub allow_cpu_model: Option<bool>,
    pub no_download: bool,
    pub version: &'static str,
    /// build.json of this image ({"build": N, "commit", "date", "repo"})
    pub build: Value,
    pub update_status_file: PathBuf,
}

pub struct App {
    pub cfg: Config,
    pub paths: Paths,
    pub chats: Chats,
    pub apps: Apps,
    pub settings: RwLock<Settings>,
    pub native: Option<Arc<NativeLib>>,
    pub native_errors: Vec<String>,
    pub has_nvidia: bool,
    pub model: RwLock<ModelState>,
    pub agent: RwLock<Option<Arc<Agent>>>,
    pub bus: broadcast::Sender<String>,
    pub turn: Mutex<Option<TurnHandle>>,
    pub confirms: Mutex<HashMap<String, oneshot::Sender<bool>>>,
    pub cpu: CpuSampler,
    pub started: Instant,
    pub model_kick: Notify,
}

pub type SharedApp = Arc<App>;

impl App {
    pub fn publish(&self, v: Value) {
        if let Ok(s) = serde_json::to_string(&v) {
            let _ = self.bus.send(s);
        }
    }

    pub fn set_model_state(&self, st: ModelState) {
        *self.model.write().unwrap() = st;
        self.publish(json!({"type": "status", "status": self.status_json(true)}));
    }

    pub fn backend(&self) -> &str {
        self.native.as_ref().map(|n| n.backend()).unwrap_or("none")
    }

    pub fn save_settings(&self) {
        let s = self.settings.read().unwrap().clone();
        if let Err(e) = s.save(&self.paths.settings_file()) {
            tracing::warn!("cannot save settings: {e:#}");
        }
    }

    /// `local`: whether the client is this PC (only then the LAN code is included)
    pub fn status_json(&self, local: bool) -> Value {
        let s = self.settings.read().unwrap().clone();
        let model = self.model.read().unwrap().clone();
        let turn = self.turn.lock().unwrap().as_ref().map(|t| t.conversation_id.clone());
        json!({
            "version": self.cfg.version,
            "build": self.cfg.build,
            "local": local,
            "backend": self.backend(),
            "llama_version": self.native.as_ref().map(|n| n.llama_version().to_string()),
            "native_errors": self.native_errors,
            "has_nvidia_gpu": self.has_nvidia,
            "model": model,
            "default_model": akari_models::DEFAULT_MODEL,
            "setup": akari_system::setup_status(&self.cfg.setup_file),
            "busy_conversation": turn,
            "settings": {
                "lan_access": s.lan_access,
                "lan_code": if local { s.lan_code.clone() } else { String::new() },
                "web_access": s.web_access,
                "thinking": s.thinking,
                "temperature": s.temperature,
                "scene": s.scene,
            },
            "lan_addresses": if s.lan_access { akari_system::ipv4_addresses() } else { Vec::new() },
            "port": self.cfg.port,
        })
    }

    pub fn system_info(&self) -> Value {
        let model = self.model.read().unwrap().clone();
        let model_desc = match &model {
            ModelState::Ready { file, info, .. } => json!({"file": file, "info": info}),
            other => serde_json::to_value(other).unwrap_or(Value::Null),
        };
        json!({
            "system": akari_system::snapshot(&self.cpu, &self.paths.root),
            "gpu": self.native.as_ref().and_then(|n| n.gpu_stats()),
            "backend": self.backend(),
            "model": model_desc,
        })
    }
}
