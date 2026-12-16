//! One conversation turn: wiring the agent to the event bus and the confirm dialogs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use akari_agent::{AgentEvent, TurnConfig};
use akari_tools::ToolContext;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use tokio::sync::oneshot;

use crate::state::{SharedApp, TurnHandle};

pub fn tool_context(app: &SharedApp, conversation_id: &str) -> ToolContext {
    let web_access = app.settings.read().unwrap().web_access;
    let a1 = app.clone();
    let a2 = app.clone();
    let a3 = app.clone();
    let cid = conversation_id.to_string();
    ToolContext {
        paths: app.paths.clone(),
        apps: app.apps.clone(),
        web_access,
        confirm: Arc::new(move |title: String, detail: String| {
            let app = a1.clone();
            let cid = cid.clone();
            Box::pin(async move { ask(&app, &cid, &title, &detail).await })
        }),
        emit_ui: Arc::new(move |v: Value| {
            if v["action"] == "scene" {
                let mut s = a2.settings.write().unwrap();
                let _ = s.merge(&json!({"scene": v["scene"].clone()}));
                drop(s);
                a2.save_settings();
            }
            let mut msg = v.clone();
            msg["type"] = json!("ui");
            a2.publish(msg);
        }),
        system_info: Arc::new(move || a3.system_info()),
    }
}

/// Shows a yes/no dialog on every connected screen and waits for the answer.
pub async fn ask(app: &SharedApp, conversation_id: &str, title: &str, detail: &str) -> bool {
    let id = format!("cf_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
    let (tx, rx) = oneshot::channel();
    app.confirms.lock().unwrap().insert(id.clone(), tx);
    app.publish(json!({"type": "confirm_request", "id": id, "title": title, "detail": detail, "conversation_id": conversation_id}));
    let answer = match tokio::time::timeout(Duration::from_secs(600), rx).await {
        Ok(Ok(v)) => v,
        _ => false,
    };
    app.confirms.lock().unwrap().remove(&id);
    app.publish(json!({"type": "confirm_closed", "id": id, "allowed": answer}));
    answer
}

pub fn answer_confirm(app: &SharedApp, id: &str, allow: bool) {
    if let Some(tx) = app.confirms.lock().unwrap().remove(id) {
        let _ = tx.send(allow);
    }
}

pub fn cancel(app: &SharedApp) {
    if let Some(t) = app.turn.lock().unwrap().as_ref() {
        t.cancel.store(true, Ordering::SeqCst);
    }
    if let Some(agent) = app.agent.read().unwrap().as_ref() {
        agent.engine.cancel();
    }
    // reject any open confirmation
    let pending: Vec<_> = app.confirms.lock().unwrap().drain().collect();
    for (_, tx) in pending {
        let _ = tx.send(false);
    }
}

pub fn start(app: &SharedApp, conversation_id: Option<String>, text: String) -> Result<String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        bail!("メッセージが空です");
    }
    if text.chars().count() > 20_000 {
        bail!("メッセージが長すぎます");
    }
    let Some(agent) = app.agent.read().unwrap().clone() else {
        bail!("AI の準備がまだできていません");
    };
    let mut conv = match conversation_id.as_deref() {
        Some(id) if !id.is_empty() => app.chats.load(id).unwrap_or_else(|_| app.chats.create()),
        _ => app.chats.create(),
    };
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let mut t = app.turn.lock().unwrap();
        if t.is_some() {
            bail!("いま応答中です。終わるまでお待ちください");
        }
        *t = Some(TurnHandle { cancel: cancel_flag.clone(), conversation_id: conv.id.clone() });
    }
    conv.messages.push(json!({"role": "user", "content": text}));
    if let Err(e) = app.chats.save(&mut conv) {
        tracing::warn!("cannot save conversation: {e:#}");
    }
    let cid = conv.id.clone();
    app.publish(json!({"type": "turn_start", "conversation_id": cid, "title": conv.title, "text": text}));

    let s = app.settings.read().unwrap().clone();
    let cfg = TurnConfig {
        thinking: s.thinking,
        temperature: s.temperature,
        max_tokens: s.max_tokens,
        // the context actually loaded (it may be shorter if video memory was tight)
        n_ctx: agent.engine.info()["n_ctx"].as_i64().map(|v| v as i32).unwrap_or(s.n_ctx),
        web_access: s.web_access,
        max_rounds: 12,
    };
    let tools = tool_context(app, &cid);
    let app2 = app.clone();
    tokio::spawn(async move {
        let app3 = app2.clone();
        let cid2 = conv.id.clone();
        let emit: akari_agent::Emit = Arc::new(move |ev: AgentEvent| {
            let mut v = serde_json::to_value(&ev).unwrap_or(Value::Null);
            v["conversation_id"] = json!(cid2);
            app3.publish(v);
        });
        let res = agent.run_turn(&mut conv.messages, &cfg, &tools, cancel_flag, emit).await;
        if let Err(e) = app2.chats.save(&mut conv) {
            tracing::warn!("cannot save conversation: {e:#}");
        }
        *app2.turn.lock().unwrap() = None;
        match res {
            Ok(summary) => app2.publish(json!({"type": "turn_end", "conversation_id": conv.id, "title": conv.title, "summary": summary})),
            Err(e) => {
                tracing::error!("turn failed: {e:#}");
                app2.publish(json!({"type": "turn_end", "conversation_id": conv.id, "title": conv.title, "error": format!("{e:#}")}));
            }
        }
    });
    Ok(cid)
}
