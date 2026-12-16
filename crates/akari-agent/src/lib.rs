//! The conversation loop: render the prompt, stream the model's answer, run the
//! tools it asks for, feed the results back, repeat until it answers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use akari_native::{Engine, SampleParams};
use akari_tools::ToolContext;
use anyhow::{bail, Result};
use serde::Serialize;
use serde_json::{json, Value};

pub mod parse;
pub mod prompt;
pub mod template;

pub use parse::{OutputParser, ParseEvent};
pub use template::ChatTemplate;

#[derive(Debug, Clone)]
pub struct TurnConfig {
    pub thinking: bool,
    pub temperature: f32,
    pub max_tokens: i32,
    pub n_ctx: i32,
    pub web_access: bool,
    pub max_rounds: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    RoundStart { round: usize },
    Thinking { text: String },
    Content { text: String },
    ToolCallStarted,
    ToolCall { id: String, name: String, arguments: Value },
    ToolResult { id: String, name: String, ok: bool, summary: String },
    #[serde(rename = "gen_stats")]
    Stats { prompt_tokens: i32, reused_tokens: i32, generated_tokens: i32, tokens_per_second: f64, prompt_ms: f64, stop: String },
    Notice { text: String },
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TurnSummary {
    pub rounds: usize,
    pub generated_tokens: i32,
    pub tokens_per_second: f64,
    pub cancelled: bool,
}

pub type Emit = Arc<dyn Fn(AgentEvent) + Send + Sync>;

pub struct Agent {
    pub engine: Arc<Engine>,
    pub template: Arc<ChatTemplate>,
}

const OLD_TOOL_CHARS: usize = 1500;

/// Builds the message list sent to the model: system prompt + history, with old
/// tool outputs shortened and the oldest turns dropped when `drop_turns` > 0.
fn prompt_view(system: &str, history: &[Value], drop_turns: usize) -> Vec<Value> {
    let last_user = history.iter().rposition(|m| m["role"] == "user").unwrap_or(0);
    // indices where user turns start
    let starts: Vec<usize> = history.iter().enumerate().filter(|(_, m)| m["role"] == "user").map(|(i, _)| i).collect();
    let from = if drop_turns > 0 && drop_turns < starts.len() { starts[drop_turns] } else { 0 };
    let mut out = vec![json!({"role": "system", "content": system})];
    for (i, m) in history.iter().enumerate().skip(from) {
        let mut m = m.clone();
        if i < last_user {
            if let Some(obj) = m.as_object_mut() {
                obj.remove("reasoning_content");
                if obj.get("role").and_then(|r| r.as_str()) == Some("tool") {
                    if let Some(c) = obj.get("content").and_then(|c| c.as_str()) {
                        if c.chars().count() > OLD_TOOL_CHARS {
                            let short: String = c.chars().take(OLD_TOOL_CHARS).collect();
                            obj.insert("content".into(), json!(format!("{short}\n…（省略）")));
                        }
                    }
                }
            }
        }
        out.push(m);
    }
    out
}

impl Agent {
    pub fn new(engine: Arc<Engine>) -> Self {
        let template = ChatTemplate::new(engine.chat_template());
        if let Some(r) = &template.fallback_reason {
            tracing::warn!("using the built-in ChatML template: {r}");
        }
        Self { engine, template: Arc::new(template) }
    }

    fn render_within_budget(&self, system: &str, history: &[Value], tools: &[Value], cfg: &TurnConfig) -> Result<(String, i32)> {
        let reserve = cfg.max_tokens.min(cfg.n_ctx / 3).max(1024);
        let budget = (cfg.n_ctx - reserve).max(1024) as usize;
        let n_turns = history.iter().filter(|m| m["role"] == "user").count();
        for drop in 0..n_turns.max(1) {
            let msgs = prompt_view(system, history, drop);
            let prompt = self.template.render(&msgs, tools, cfg.thinking)?;
            let n = self.engine.count_tokens(&prompt)?;
            if n <= budget {
                let max_new = (cfg.n_ctx - n as i32 - 8).min(cfg.max_tokens).max(64);
                return Ok((prompt, max_new));
            }
        }
        bail!("会話が長くなりすぎました。新しい会話を始めてください。")
    }

    /// Runs one user turn. `history` must already end with the new user message;
    /// assistant and tool messages are appended to it.
    pub async fn run_turn(
        &self,
        history: &mut Vec<Value>,
        cfg: &TurnConfig,
        tools: &ToolContext,
        cancel: Arc<AtomicBool>,
        emit: Emit,
    ) -> Result<TurnSummary> {
        let mut summary = TurnSummary::default();
        let schemas = akari_tools::schemas(cfg.web_access);
        let mut total_ms = 0.0;
        let mut seen_calls: Vec<String> = Vec::new();

        for round in 0..cfg.max_rounds {
            if cancel.load(Ordering::SeqCst) {
                summary.cancelled = true;
                break;
            }
            summary.rounds = round + 1;
            emit(AgentEvent::RoundStart { round });

            let now = chrono::Local::now().format("%Y年%m月%d日（%a）%H:%M").to_string();
            let system = prompt::system_prompt(&now, cfg.web_access, self.engine.backend());
            let (prompt, max_new) = self.render_within_budget(&system, history, &schemas, cfg)?;
            let starts_thinking = prompt.trim_end().ends_with("<think>");

            let params = SampleParams {
                temperature: cfg.temperature,
                max_tokens: max_new,
                seed: rand_seed(),
                ..SampleParams::default()
            };
            let engine = self.engine.clone();
            let emit2 = emit.clone();
            let cancel2 = cancel.clone();
            let (parser, result) = tokio::task::spawn_blocking(move || {
                let mut parser = OutputParser::new(starts_thinking);
                let mut on_text = |t: &str| {
                    for ev in parser.feed(t) {
                        forward(&emit2, ev);
                    }
                    !cancel2.load(Ordering::SeqCst)
                };
                let r = engine.generate(&prompt, &params, &mut on_text);
                for ev in parser.finish() {
                    forward(&emit2, ev);
                }
                (parser, r)
            })
            .await?;
            let r = result?;
            total_ms += r.gen_ms;
            summary.generated_tokens += r.n_generated;
            emit(AgentEvent::Stats {
                prompt_tokens: r.n_prompt,
                reused_tokens: r.n_reused,
                generated_tokens: r.n_generated,
                tokens_per_second: r.tokens_per_second(),
                prompt_ms: r.prompt_ms,
                stop: r.stop_label().into(),
            });

            let mut msg = json!({"role": "assistant", "content": parser.content.trim()});
            if !parser.thinking.trim().is_empty() {
                msg["reasoning_content"] = json!(parser.thinking.trim());
            }
            let mut calls = Vec::new();
            for (name, args) in &parser.calls {
                let id = format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
                calls.push((id.clone(), name.clone(), args.clone()));
            }
            if !calls.is_empty() {
                msg["tool_calls"] = Value::Array(
                    calls
                        .iter()
                        .map(|(id, name, args)| json!({"id": id, "type": "function", "function": {"name": name, "arguments": args}}))
                        .collect(),
                );
            }
            history.push(msg);

            if r.stop_reason == 2 || cancel.load(Ordering::SeqCst) {
                summary.cancelled = true;
                break;
            }
            if r.stop_reason == 3 {
                emit(AgentEvent::Notice { text: "会話が長くなり、記憶の上限に達しました。新しい会話を始めてください。".into() });
                break;
            }
            if calls.is_empty() {
                if parser.content.trim().is_empty() && r.stop_reason == 1 {
                    emit(AgentEvent::Notice { text: "考えが長くなりすぎたため、途中で止めました。".into() });
                }
                break;
            }

            // stop a model that keeps repeating the very same call
            let sig: Vec<String> = calls.iter().map(|(_, n, a)| format!("{n}:{a}")).collect();
            let repeats = sig.iter().filter(|s| seen_calls.iter().filter(|x| x == s).count() >= 2).count();
            seen_calls.extend(sig);
            if repeats > 0 {
                emit(AgentEvent::Notice { text: "同じ操作を繰り返していたので止めました。言い方を変えて頼んでみてください。".into() });
                if let Some(last) = history.last_mut() {
                    if let Some(o) = last.as_object_mut() {
                        o.remove("tool_calls");
                    }
                }
                break;
            }
            for (id, name, args) in calls {
                emit(AgentEvent::ToolCall { id: id.clone(), name: name.clone(), arguments: args.clone() });
                let out = if cancel.load(Ordering::SeqCst) {
                    akari_tools::ToolOutput { ok: false, content: "中止されました".into(), summary: "中止".into() }
                } else {
                    akari_tools::execute(tools, &name, &args).await
                };
                emit(AgentEvent::ToolResult { id: id.clone(), name: name.clone(), ok: out.ok, summary: out.summary.clone() });
                history.push(json!({"role": "tool", "tool_call_id": id, "name": name, "content": out.content}));
            }
            if round + 1 == cfg.max_rounds {
                emit(AgentEvent::Notice { text: "道具を使う回数の上限に達したので、ここで止めました。".into() });
            }
        }
        if total_ms > 0.0 {
            summary.tokens_per_second = summary.generated_tokens as f64 * 1000.0 / total_ms;
        }
        Ok(summary)
    }
}

fn forward(emit: &Emit, ev: ParseEvent) {
    match ev {
        ParseEvent::Thinking(t) => emit(AgentEvent::Thinking { text: t }),
        ParseEvent::Content(t) => emit(AgentEvent::Content { text: t }),
        ParseEvent::ToolCallStarted => emit(AgentEvent::ToolCallStarted),
        ParseEvent::ToolCall { .. } => {}
        ParseEvent::BadToolCall(raw) => {
            tracing::warn!("unparsable tool call: {raw}");
            emit(AgentEvent::Notice { text: "道具の呼び出しを読み取れませんでした。".into() })
        }
    }
}

fn rand_seed() -> u32 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1);
    n ^ 0x5eed_a4a2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_view_drops_and_shortens() {
        let long = "x".repeat(3000);
        let h = vec![
            json!({"role":"user","content":"1"}),
            json!({"role":"assistant","content":"","reasoning_content":"r"}),
            json!({"role":"tool","content": long}),
            json!({"role":"user","content":"2"}),
        ];
        let v = prompt_view("S", &h, 0);
        assert_eq!(v.len(), 5);
        assert!(v[2].get("reasoning_content").is_none());
        assert!(v[3]["content"].as_str().unwrap().chars().count() < 1600);
        let v2 = prompt_view("S", &h, 1);
        assert_eq!(v2.len(), 2);
        assert_eq!(v2[1]["content"], "2");
    }
}
