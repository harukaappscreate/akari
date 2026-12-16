//! Model manager: makes sure the model file is on the USB, then loads it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use akari_agent::Agent;
use akari_models::{resolve_model_file, DEFAULT_MODEL};
use akari_native::LoadOptions;

use crate::state::{ModelState, SharedApp};

pub fn spawn(app: SharedApp) {
    tokio::spawn(async move {
        loop {
            run_once(&app).await;
            // wait for a retry request (from the UI or a settings change)
            app.model_kick.notified().await;
        }
    });
}

/// While the first-boot setup installs the NVIDIA driver, wait before downloading:
/// writing 18 GB and installing packages at the same time is very slow on a USB stick.
async fn wait_for_driver_setup(app: &SharedApp) {
    if !app.has_nvidia {
        return;
    }
    let start = Instant::now();
    let mut announced = false;
    loop {
        let st = akari_system::setup_status(&app.cfg.setup_file);
        let busy = match st["phase"].as_str().unwrap_or("none") {
            "starting" | "network" | "driver" => true,
            // the setup service may not have written its status yet
            "none" | "unknown" => start.elapsed() < Duration::from_secs(90),
            _ => false,
        };
        if !busy {
            return;
        }
        if !announced {
            announced = true;
            tracing::info!("waiting for the driver setup before downloading the model");
            app.set_model_state(ModelState::WaitingForSetup);
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

fn cpu_allowed(app: &SharedApp) -> bool {
    app.cfg.allow_cpu_model.unwrap_or(!app.has_nvidia)
}

async fn run_once(app: &SharedApp) {
    *app.agent.write().unwrap() = None;
    let preferred = app.settings.read().unwrap().model_file.clone();
    let file = match resolve_model_file(&app.paths.models, &preferred) {
        Some(f) => f,
        None => {
            if app.cfg.no_download {
                app.set_model_state(ModelState::Missing);
                return;
            }
            wait_for_driver_setup(app).await;
            let app2 = app.clone();
            let mut last = Instant::now() - Duration::from_secs(5);
            let mut logged_step = u64::MAX;
            let res = akari_models::download(&DEFAULT_MODEL, &app.paths.models, move |p| {
                if last.elapsed() >= Duration::from_millis(400) || p.downloaded >= p.total {
                    last = Instant::now();
                    app2.set_model_state(ModelState::Downloading { progress: p.clone() });
                }
                // a line in the journal every 5 %: shows the real speed of the USB stick
                let step = if p.total > 0 { p.downloaded * 20 / p.total } else { 0 };
                if step != logged_step {
                    logged_step = step;
                    tracing::info!(
                        "model download {}% ({} MB of {} MB, {:.1} MB/s)",
                        step * 5,
                        p.downloaded / 1_000_000,
                        p.total / 1_000_000,
                        p.bytes_per_sec / 1e6
                    );
                }
            })
            .await;
            match res {
                Ok(f) => f,
                Err(e) => {
                    tracing::error!("model download failed: {e:#}");
                    app.set_model_state(ModelState::Error { message: format!("モデルのダウンロードに失敗しました: {e:#}") });
                    return;
                }
            }
        }
    };

    let Some(native) = app.native.clone() else {
        app.set_model_state(ModelState::Error {
            message: format!("推論ライブラリを読み込めませんでした: {}", app.native_errors.join(" / ")),
        });
        return;
    };
    if native.backend() == "cpu" && !cpu_allowed(app) {
        // The NVIDIA driver is not ready yet (first boot); setup will reboot the PC.
        app.set_model_state(ModelState::WaitingForDriver);
        return;
    }

    let file_name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    app.set_model_state(ModelState::Loading { progress: 0.0, file: file_name.clone() });
    let n_ctx = app.settings.read().unwrap().n_ctx;
    let app2 = app.clone();
    let fname2 = file_name.clone();
    let loaded = tokio::task::spawn_blocking(move || {
        // if the full context does not fit in video memory, try shorter ones
        let mut tries = vec![n_ctx];
        for c in [16384, 8192] {
            if c < n_ctx {
                tries.push(c);
            }
        }
        let mut last_err = None;
        for ctx in tries {
            let opts = LoadOptions { n_ctx: ctx, ..LoadOptions::default() };
            let mut last = Instant::now();
            match native.load_model(&file, &opts, |p| {
                if last.elapsed() >= Duration::from_millis(300) {
                    last = Instant::now();
                    app2.set_model_state(ModelState::Loading { progress: p, file: fname2.clone() });
                }
                true
            }) {
                Ok(e) => return Ok(e),
                Err(e) => {
                    tracing::warn!("loading with n_ctx={ctx} failed: {e:#}");
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("model load failed")))
    })
    .await;

    match loaded {
        Ok(Ok(engine)) => {
            let engine = Arc::new(engine);
            let info = engine.info();
            if engine.backend() == "cuda" && info["gpu_devices"].as_i64() == Some(0) && !cpu_allowed(app) {
                // CUDA build loaded but the GPU is not usable (yet): never run the big model on the CPU
                tracing::error!("CUDA backend sees no GPU: {info}");
                drop(engine);
                app.set_model_state(ModelState::Error {
                    message: "GPU を使える状態になっていません。再起動してください。".into(),
                });
                return;
            }
            let agent = Agent::new(engine);
            let native_tmpl = agent.template.is_native();
            if let Err(e) = akari_agent::template::check(&agent.template) {
                tracing::warn!("template check: {e:#}");
            }
            tracing::info!("model ready: {file_name} {info}");
            *app.agent.write().unwrap() = Some(Arc::new(agent));
            app.set_model_state(ModelState::Ready { file: file_name, info, template_native: native_tmpl });
        }
        Ok(Err(e)) => {
            tracing::error!("model load failed: {e:#}");
            app.set_model_state(ModelState::Error { message: format!("モデルを読み込めませんでした: {e:#}") });
        }
        Err(e) => {
            app.set_model_state(ModelState::Error { message: format!("モデルの読み込み中に問題が起きました: {e}") });
        }
    }
}
