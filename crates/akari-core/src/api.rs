//! HTTP routes and the WebSocket used by the 3D desktop.

use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::state::SharedApp;
use crate::turn;

type ApiResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

fn bad(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({"error": msg.into()})))
}

fn is_local(addr: &SocketAddr) -> bool {
    addr.ip().is_loopback()
}

/// LAN clients need the access code for /api; this PC never does.
async fn guard(State(app): State<SharedApp>, ConnectInfo(addr): ConnectInfo<SocketAddr>, req: Request, next: Next) -> Response {
    if is_local(&addr) {
        return next.run(req).await;
    }
    let (lan, code) = {
        let s = app.settings.read().unwrap();
        (s.lan_access, s.lan_code.clone())
    };
    if !lan {
        return (StatusCode::FORBIDDEN, "LAN access is off").into_response();
    }
    let path = req.uri().path().to_string();
    if !path.starts_with("/api/") {
        return next.run(req).await;
    }
    let given = req
        .headers()
        .get("x-akari-code")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .or_else(|| {
            req.uri().query().and_then(|q| {
                q.split('&').find_map(|kv| kv.strip_prefix("code=").map(|s| s.to_string()))
            })
        })
        .unwrap_or_default();
    if code.is_empty() || given != code {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "code"}))).into_response();
    }
    next.run(req).await
}

pub fn router(app: SharedApp) -> Router {
    let ui = app.cfg.ui_dir.clone();
    let lib = ServeDir::new(ui.join("lib"));
    let api = Router::new()
        .route("/api/status", get(status))
        .route("/api/system", get(system))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/conversations", get(list_conversations).post(new_conversation))
        .route("/api/conversations/{id}", get(get_conversation).delete(delete_conversation))
        .route("/api/apps", get(list_apps))
        .route("/api/apps/{id}", get(get_app).delete(delete_app))
        .route("/api/power", post(power))
        .route("/api/capture", post(capture))
        .route("/api/update", get(update_info))
        .route("/api/update/check", post(update_check))
        .route("/api/update/apply", post(update_apply))
        .route("/api/model/retry", post(model_retry))
        .route("/api/ws", get(ws))
        .with_state(app.clone());

    Router::new()
        .merge(api)
        // Three.js for the AI-made apps (they run in sandboxed iframes with an opaque origin)
        .nest_service(
            "/lib",
            tower::ServiceBuilder::new()
                .layer(SetResponseHeaderLayer::overriding(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*")))
                .service(lib),
        )
        .fallback_service(ServeDir::new(&ui).not_found_service(ServeFile::new(ui.join("index.html"))))
        .layer(SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("no-cache")))
        .layer(middleware::from_fn_with_state(app, guard))
}

async fn status(State(app): State<SharedApp>, ConnectInfo(addr): ConnectInfo<SocketAddr>) -> Json<Value> {
    Json(app.status_json(is_local(&addr)))
}

async fn system(State(app): State<SharedApp>) -> Json<Value> {
    Json(app.system_info())
}

async fn get_settings(State(app): State<SharedApp>, ConnectInfo(addr): ConnectInfo<SocketAddr>) -> Json<Value> {
    let mut s = serde_json::to_value(app.settings.read().unwrap().clone()).unwrap_or(Value::Null);
    if !is_local(&addr) {
        s["lan_code"] = json!("");
    }
    Json(s)
}

async fn put_settings(State(app): State<SharedApp>, ConnectInfo(addr): ConnectInfo<SocketAddr>, Json(patch): Json<Value>) -> ApiResult {
    if !is_local(&addr) && patch.get("lan_access").is_some() {
        return Err(bad(StatusCode::FORBIDDEN, "LAN の設定はこの PC の画面からだけ変更できます"));
    }
    let (restart, model_changed) = {
        let mut s = app.settings.write().unwrap();
        let before_lan = s.lan_access;
        let before_model = (s.model_file.clone(), s.n_ctx);
        s.merge(&patch).map_err(|e| bad(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
        if s.lan_access && s.lan_code.is_empty() {
            let n = uuid::Uuid::new_v4().as_u128() % 1_000_000;
            s.lan_code = format!("{n:06}");
        }
        (before_lan != s.lan_access, before_model != (s.model_file.clone(), s.n_ctx))
    };
    app.save_settings();
    app.publish(json!({"type": "status", "status": app.status_json(true)}));
    if model_changed && app.turn.lock().unwrap().is_none() {
        app.model_kick.notify_one();
    }
    if restart {
        // rebind on the new address: systemd restarts the service
        tokio::spawn(async {
            tokio::time::sleep(Duration::from_millis(800)).await;
            std::process::exit(0);
        });
    }
    Ok(Json(json!({"ok": true, "restart": restart})))
}

async fn list_conversations(State(app): State<SharedApp>) -> Json<Value> {
    Json(json!(app.chats.list()))
}

async fn new_conversation(State(app): State<SharedApp>) -> Json<Value> {
    let c = app.chats.create();
    Json(json!({"id": c.id, "title": c.title}))
}

async fn get_conversation(State(app): State<SharedApp>, Path(id): Path<String>) -> ApiResult {
    let c = app.chats.load(&id).map_err(|_| bad(StatusCode::NOT_FOUND, "会話が見つかりません"))?;
    Ok(Json(json!(c)))
}

async fn delete_conversation(State(app): State<SharedApp>, Path(id): Path<String>) -> ApiResult {
    if app.turn.lock().unwrap().as_ref().map(|t| t.conversation_id == id).unwrap_or(false) {
        return Err(bad(StatusCode::CONFLICT, "応答中の会話は削除できません"));
    }
    app.chats.delete(&id).map_err(|_| bad(StatusCode::NOT_FOUND, "会話が見つかりません"))?;
    Ok(Json(json!({"ok": true})))
}

async fn list_apps(State(app): State<SharedApp>) -> Json<Value> {
    Json(json!(app.apps.list()))
}

async fn get_app(State(app): State<SharedApp>, Path(id): Path<String>) -> ApiResult {
    let meta = app.apps.meta(&id).map_err(|_| bad(StatusCode::NOT_FOUND, "アプリが見つかりません"))?;
    let html = app.apps.html(&id).map_err(|e| bad(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    Ok(Json(json!({"meta": meta, "html": html})))
}

async fn delete_app(State(app): State<SharedApp>, Path(id): Path<String>) -> ApiResult {
    app.apps.delete(&id).map_err(|_| bad(StatusCode::NOT_FOUND, "アプリが見つかりません"))?;
    app.publish(json!({"type": "ui", "action": "close_app", "app_id": id}));
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct PowerReq {
    action: String,
}

async fn power(State(app): State<SharedApp>, Json(req): Json<PowerReq>) -> ApiResult {
    let action = match req.action.as_str() {
        "poweroff" => akari_system::PowerAction::Poweroff,
        "reboot" => akari_system::PowerAction::Reboot,
        _ => return Err(bad(StatusCode::BAD_REQUEST, "unknown action")),
    };
    turn::cancel(&app);
    app.publish(json!({"type": "power", "action": req.action}));
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(600)).await;
        if let Err(e) = akari_system::power(action) {
            tracing::error!("power action failed: {e:#}");
        }
    });
    Ok(Json(json!({"ok": true})))
}

/// Saves a picture of the screen into files/スクリーンショット (only from this PC's screen).
async fn capture(State(app): State<SharedApp>, ConnectInfo(addr): ConnectInfo<SocketAddr>) -> ApiResult {
    if !is_local(&addr) {
        return Err(bad(StatusCode::FORBIDDEN, "画面の保存はこの PC の画面からだけできます"));
    }
    let dir = app.paths.files.join("スクリーンショット");
    let files_root = app.paths.files.clone();
    let res = tokio::task::spawn_blocking(move || akari_system::capture_screen(&dir))
        .await
        .map_err(|e| bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    match res {
        Ok(path) => {
            let rel = path.strip_prefix(&files_root).map(|p| p.display().to_string()).unwrap_or_default();
            tracing::info!("screen saved to files/{rel}");
            Ok(Json(json!({"ok": true, "path": format!("files/{rel}")})))
        }
        Err(e) => Err(bad(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))),
    }
}

/// The build this PC runs and the progress of an update, if one is running.
async fn update_info(State(app): State<SharedApp>) -> Json<Value> {
    Json(json!({
        "current": app.cfg.build,
        "status": akari_system::update_status(&app.cfg.update_status_file),
    }))
}

/// Asks GitHub for a newer build (only when the person presses the button: Akari
/// stays offline otherwise).
async fn update_check(State(app): State<SharedApp>) -> ApiResult {
    let lib = app.cfg.lib_dir.clone();
    let res = tokio::task::spawn_blocking(move || akari_system::update_check(&lib))
        .await
        .map_err(|e| bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    res.map(Json).map_err(|e| bad(StatusCode::SERVICE_UNAVAILABLE, format!("{e:#}")))
}

#[derive(Deserialize)]
struct UpdateReq {
    build: u64,
}

/// Starts the update (only from this PC's screen: it ends with a restart).
async fn update_apply(
    State(app): State<SharedApp>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<UpdateReq>,
) -> ApiResult {
    if !is_local(&addr) {
        return Err(bad(StatusCode::FORBIDDEN, "アップデートはこの PC の画面からだけできます"));
    }
    let current = app.cfg.build.get("build").and_then(Value::as_u64).unwrap_or(0);
    if req.build <= current {
        return Err(bad(StatusCode::BAD_REQUEST, "今の版より新しい版ではありません"));
    }
    turn::cancel(&app);
    let lib = app.cfg.lib_dir.clone();
    let build = req.build;
    tokio::task::spawn_blocking(move || akari_system::update_apply(&lib, build))
        .await
        .map_err(|e| bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| bad(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    tracing::info!("update to build {build} started");
    Ok(Json(json!({"ok": true})))
}

async fn model_retry(State(app): State<SharedApp>) -> ApiResult {
    if app.turn.lock().unwrap().is_some() {
        return Err(bad(StatusCode::CONFLICT, "応答中です"));
    }
    app.model_kick.notify_one();
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct WsQuery {
    #[allow(dead_code)]
    code: Option<String>,
}

async fn ws(
    State(app): State<SharedApp>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(_q): Query<WsQuery>,
    upgrade: WebSocketUpgrade,
) -> impl IntoResponse {
    upgrade.max_message_size(1 << 20).on_upgrade(move |socket| client(app, socket, is_local(&addr)))
}

async fn client(app: SharedApp, socket: WebSocket, local: bool) {
    let (mut tx, mut rx) = socket.split();
    let mut bus = app.bus.subscribe();
    let hello = json!({"type": "hello", "status": app.status_json(local)}).to_string();
    if tx.send(Message::Text(hello.into())).await.is_err() {
        return;
    }
    let writer = tokio::spawn(async move {
        loop {
            match bus.recv().await {
                Ok(msg) => {
                    if tx.send(Message::Text(msg.into())).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("websocket client lagged by {n} messages");
                }
                Err(_) => break,
            }
        }
    });
    while let Some(Ok(msg)) = rx.next().await {
        let Message::Text(text) = msg else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        match v["type"].as_str().unwrap_or("") {
            "chat" => {
                let cid = v["conversation_id"].as_str().map(|s| s.to_string());
                let text = v["text"].as_str().unwrap_or("").to_string();
                if let Err(e) = turn::start(&app, cid, text) {
                    app.publish(json!({"type": "error", "message": format!("{e:#}")}));
                }
            }
            "cancel" => turn::cancel(&app),
            "confirm" => {
                let id = v["id"].as_str().unwrap_or("");
                turn::answer_confirm(&app, id, v["allow"].as_bool().unwrap_or(false));
            }
            _ => {}
        }
    }
    writer.abort();
}
