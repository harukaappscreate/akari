//! akari-core — the system service behind the Akari 3D desktop.
//!
//! Environment (defaults are what the USB image uses):
//!   AKARI_DATA=/data            data partition (models, files, chats, apps, logs)
//!   AKARI_UI=/usr/share/akari/ui
//!   AKARI_LIB=/usr/lib/akari     libakari_native_{cuda,cpu}.so
//!   AKARI_SETUP_STATUS=/run/akari/setup.json
//!   AKARI_PORT=7860
//!   AKARI_BACKENDS=cuda,cpu
//!   AKARI_ALLOW_CPU_MODEL=auto|1|0
//!   AKARI_NO_DOWNLOAD=1          never download the model (tests)

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use akari_native::NativeLib;
use akari_store::{Apps, Chats, Paths, Settings};
use akari_system::CpuSampler;
use anyhow::Context;
use serde_json::json;
use tokio::sync::{broadcast, Notify};

mod api;
mod model;
mod state;
mod turn;

use state::{App, Config, ModelState};

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_target(false)
        .init();

    let cfg = Config {
        data_dir: PathBuf::from(env_or("AKARI_DATA", "/data")),
        ui_dir: PathBuf::from(env_or("AKARI_UI", "/usr/share/akari/ui")),
        lib_dir: PathBuf::from(env_or("AKARI_LIB", "/usr/lib/akari")),
        setup_file: PathBuf::from(env_or("AKARI_SETUP_STATUS", "/run/akari/setup.json")),
        port: env_or("AKARI_PORT", "7860").parse().unwrap_or(7860),
        backends: env_or("AKARI_BACKENDS", "cuda,cpu").split(',').map(|s| s.trim().to_string()).collect(),
        allow_cpu_model: match env_or("AKARI_ALLOW_CPU_MODEL", "auto").as_str() {
            "1" | "true" | "yes" => Some(true),
            "0" | "false" | "no" => Some(false),
            _ => None,
        },
        no_download: env_or("AKARI_NO_DOWNLOAD", "0") == "1",
        version: env!("CARGO_PKG_VERSION"),
        build: serde_json::Value::Null,
        update_status_file: PathBuf::from(env_or("AKARI_UPDATE_STATUS", "/run/akari/update.json")),
    };
    let cfg = Config { build: akari_system::build_info(&cfg.ui_dir), ..cfg };
    tracing::info!("Akari build {}", cfg.build);

    let paths = Paths::new(&cfg.data_dir);
    paths.ensure().with_context(|| format!("data area {} is not usable", cfg.data_dir.display()))?;
    let mut settings = Settings::load(&paths.settings_file());
    settings.clamp();

    let backends: Vec<&str> = cfg.backends.iter().map(|s| s.as_str()).collect();
    let (native, native_errors) = NativeLib::open_best(&cfg.lib_dir, &backends, 1);
    match &native {
        Some(n) => tracing::info!("native backend: {} (llama.cpp {}) from {}", n.backend(), n.llama_version(), n.path().display()),
        None => tracing::error!("no native backend could be loaded: {native_errors:?}"),
    }
    for e in &native_errors {
        tracing::warn!("native backend skipped: {e}");
    }

    let bind_ip = if settings.lan_access { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
    let addr = SocketAddr::from((bind_ip, cfg.port));
    let (bus, _) = broadcast::channel(4096);
    let app = Arc::new(App {
        has_nvidia: akari_system::has_nvidia_gpu(),
        chats: Chats::new(&paths),
        apps: Apps::new(&paths),
        paths,
        settings: RwLock::new(settings),
        native,
        native_errors,
        model: RwLock::new(ModelState::Starting),
        agent: RwLock::new(None),
        bus,
        turn: Mutex::new(None),
        confirms: Mutex::new(Default::default()),
        cpu: CpuSampler::default(),
        started: Instant::now(),
        model_kick: Notify::new(),
        cfg,
    });

    model::spawn(app.clone());

    // live statistics for the HUD, only while someone is watching
    {
        let app = app.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(1000));
            loop {
                tick.tick().await;
                if app.bus.receiver_count() == 0 {
                    continue;
                }
                let info = app.system_info();
                app.publish(json!({
                    "type": "stats",
                    "system": info["system"],
                    "gpu": info["gpu"],
                    "setup": akari_system::setup_status(&app.cfg.setup_file),
                    "uptime_core": app.started.elapsed().as_secs(),
                }));
            }
        });
    }

    let router = api::router(app.clone());
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("cannot listen on {addr}"))?;
    tracing::info!("Akari core listening on http://{addr}");
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}
