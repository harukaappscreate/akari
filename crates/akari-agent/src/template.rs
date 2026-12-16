//! Renders the model's own chat template (stored in the GGUF file) with minijinja,
//! configured like Hugging Face transformers does (trim/lstrip blocks, Python-style
//! string methods, `tojson` with Python separators). Falls back to a built-in
//! ChatML renderer if the template cannot be used.

use anyhow::{anyhow, Result};
use minijinja::{Environment, Error, ErrorKind, Value as JValue};
use serde_json::Value;

pub struct ChatTemplate {
    env: Option<Environment<'static>>,
    pub source_len: usize,
    pub fallback_reason: Option<String>,
}

/// json.dumps(x, ensure_ascii=False) with Python's default separators.
pub fn py_json(v: &Value, indent: Option<usize>, level: usize, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => out.push_str(&serde_json::to_string(s).unwrap_or_default()),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                    if indent.is_none() {
                        out.push(' ');
                    }
                }
                if let Some(n) = indent {
                    out.push('\n');
                    out.push_str(&" ".repeat(n * (level + 1)));
                }
                py_json(x, indent, level + 1, out);
            }
            if let Some(n) = indent {
                out.push('\n');
                out.push_str(&" ".repeat(n * level));
            }
            out.push(']');
        }
        Value::Object(m) => {
            if m.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                    if indent.is_none() {
                        out.push(' ');
                    }
                }
                if let Some(n) = indent {
                    out.push('\n');
                    out.push_str(&" ".repeat(n * (level + 1)));
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push_str(": ");
                py_json(x, indent, level + 1, out);
            }
            if let Some(n) = indent {
                out.push('\n');
                out.push_str(&" ".repeat(n * level));
            }
            out.push('}');
        }
    }
}

fn tojson(v: JValue, kwargs: minijinja::value::Kwargs) -> Result<JValue, Error> {
    let indent: Option<usize> = kwargs.get("indent")?;
    kwargs.assert_all_used().ok();
    let json: Value = serde_json::to_value(&v).map_err(|e| Error::new(ErrorKind::InvalidOperation, e.to_string()))?;
    let mut s = String::new();
    py_json(&json, indent, 0, &mut s);
    Ok(JValue::from_safe_string(s))
}

fn raise_exception(msg: String) -> Result<JValue, Error> {
    Err(Error::new(ErrorKind::InvalidOperation, msg))
}

fn strftime_now(fmt: String) -> String {
    chrono::Local::now().format(&fmt).to_string()
}

impl ChatTemplate {
    pub fn new(source: Option<String>) -> Self {
        let Some(src) = source else {
            return Self { env: None, source_len: 0, fallback_reason: Some("model has no chat template".into()) };
        };
        let mut env = Environment::new();
        env.set_trim_blocks(true);
        env.set_lstrip_blocks(true);
        env.set_unknown_method_callback(minijinja_contrib::pycompat::unknown_method_callback);
        env.add_filter("tojson", tojson);
        env.add_function("raise_exception", raise_exception);
        env.add_function("strftime_now", strftime_now);
        let len = src.len();
        match env.add_template_owned("chat", src) {
            Ok(()) => Self { env: Some(env), source_len: len, fallback_reason: None },
            Err(e) => Self { env: None, source_len: len, fallback_reason: Some(format!("{e:#}")) },
        }
    }

    pub fn is_native(&self) -> bool {
        self.env.is_some()
    }

    pub fn render(&self, messages: &[Value], tools: &[Value], enable_thinking: bool) -> Result<String> {
        if let Some(env) = &self.env {
            let tmpl = env.get_template("chat")?;
            let tools_v = if tools.is_empty() { JValue::from(()) } else { JValue::from_serialize(tools) };
            let ctx = minijinja::context! {
                messages => JValue::from_serialize(messages),
                tools => tools_v,
                add_generation_prompt => true,
                enable_thinking => enable_thinking,
                bos_token => "",
                eos_token => "<|im_end|>",
            };
            match tmpl.render(ctx) {
                Ok(s) => return Ok(s),
                Err(e) => tracing::warn!("chat template failed, using fallback: {e:#}"),
            }
        }
        render_chatml(messages, tools, enable_thinking)
    }
}

/// Qwen-style ChatML, used when the model's own template is missing or fails.
pub fn render_chatml(messages: &[Value], tools: &[Value], enable_thinking: bool) -> Result<String> {
    let mut out = String::new();
    let mut system = String::new();
    let mut rest = messages;
    if let Some(first) = messages.first() {
        if first["role"] == "system" {
            system = first["content"].as_str().unwrap_or("").to_string();
            rest = &messages[1..];
        }
    }
    if !tools.is_empty() {
        if !system.is_empty() {
            system.push_str("\n\n");
        }
        system.push_str("# Tools\n\nYou may call one or more functions to assist with the user query.\n\nYou are provided with function signatures within <tools></tools> XML tags:\n<tools>");
        for t in tools {
            system.push('\n');
            let mut s = String::new();
            py_json(t, None, 0, &mut s);
            system.push_str(&s);
        }
        system.push_str("\n</tools>\n\nFor each function call, return a json object with function name and arguments within <tool_call></tool_call> XML tags:\n<tool_call>\n{\"name\": <function-name>, \"arguments\": <args-json-object>}\n</tool_call>");
    }
    if !system.is_empty() {
        out.push_str(&format!("<|im_start|>system\n{system}<|im_end|>\n"));
    }
    let mut i = 0;
    while i < rest.len() {
        let m = &rest[i];
        let role = m["role"].as_str().unwrap_or("user");
        let content = m["content"].as_str().unwrap_or("");
        match role {
            "tool" => {
                out.push_str("<|im_start|>user");
                while i < rest.len() && rest[i]["role"] == "tool" {
                    out.push_str(&format!("\n<tool_response>\n{}\n</tool_response>", rest[i]["content"].as_str().unwrap_or("")));
                    i += 1;
                }
                out.push_str("<|im_end|>\n");
                continue;
            }
            "assistant" => {
                out.push_str("<|im_start|>assistant\n");
                out.push_str(content);
                if let Some(calls) = m["tool_calls"].as_array() {
                    for c in calls {
                        let f = if c.get("function").is_some() { &c["function"] } else { c };
                        let mut args = String::new();
                        py_json(&f["arguments"], None, 0, &mut args);
                        out.push_str(&format!("\n<tool_call>\n{{\"name\": \"{}\", \"arguments\": {}}}\n</tool_call>", f["name"].as_str().unwrap_or(""), args));
                    }
                }
                out.push_str("<|im_end|>\n");
            }
            _ => out.push_str(&format!("<|im_start|>{role}\n{content}<|im_end|>\n")),
        }
        i += 1;
    }
    out.push_str("<|im_start|>assistant\n");
    if !enable_thinking {
        out.push_str("<think>\n\n</think>\n\n");
    } else {
        out.push_str("<think>\n");
    }
    Ok(out)
}

pub fn check(t: &ChatTemplate) -> Result<()> {
    let probe = vec![
        serde_json::json!({"role": "system", "content": "s"}),
        serde_json::json!({"role": "user", "content": "u"}),
    ];
    let s = t.render(&probe, &[], true)?;
    if !s.contains('u') {
        return Err(anyhow!("template produced unexpected output"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn python_json_style() {
        let mut s = String::new();
        py_json(&json!({"a": [1, "灯"], "b": {}}), None, 0, &mut s);
        assert_eq!(s, r#"{"a": [1, "灯"], "b": {}}"#);
    }

    #[test]
    fn fallback_chatml() {
        let t = ChatTemplate::new(None);
        let p = t
            .render(&[json!({"role":"system","content":"S"}), json!({"role":"user","content":"U"})], &[], true)
            .unwrap();
        assert!(p.starts_with("<|im_start|>system\nS<|im_end|>\n<|im_start|>user\nU<|im_end|>\n<|im_start|>assistant\n<think>\n"));
    }

    #[test]
    fn simple_jinja_template() {
        let src = "{% for m in messages %}<|im_start|>{{ m.role }}\n{{ m.content | trim }}<|im_end|>\n{% endfor %}{% if add_generation_prompt %}<|im_start|>assistant\n{% if enable_thinking %}<think>\n{% endif %}{% endif %}";
        let t = ChatTemplate::new(Some(src.into()));
        assert!(t.is_native());
        let p = t.render(&[json!({"role":"user","content":"  hi  "})], &[], true).unwrap();
        assert_eq!(p, "<|im_start|>user\nhi<|im_end|>\n<|im_start|>assistant\n<think>\n");
    }
}
