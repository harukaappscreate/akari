//! Splits the streamed model output into thinking, visible text and tool calls.
//!
//! Qwen-family models write `<think>…</think>` for reasoning and
//! `<tool_call>…</tool_call>` for tool use. The inside of a tool call is either
//! JSON (`{"name": …, "arguments": {…}}`) or the XML-like form used by newer
//! Qwen models (`<function=name><parameter=key>value</parameter></function>`).

use serde_json::{Map, Value};

const TAGS: [&str; 4] = ["<think>", "</think>", "<tool_call>", "</tool_call>"];

#[derive(Debug, Clone, PartialEq)]
pub enum ParseEvent {
    Thinking(String),
    Content(String),
    /// A tool call started (the UI can show "using a tool…")
    ToolCallStarted,
    ToolCall { name: String, arguments: Value },
    /// The model wrote a tool call that could not be understood
    BadToolCall(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Content,
    Think,
    Tool,
}

pub struct OutputParser {
    mode: Mode,
    buf: String,
    tool_buf: String,
    pub thinking: String,
    pub content: String,
    pub calls: Vec<(String, Value)>,
}

impl OutputParser {
    /// `starts_in_thinking`: the prompt already ended with `<think>\n`.
    pub fn new(starts_in_thinking: bool) -> Self {
        Self {
            mode: if starts_in_thinking { Mode::Think } else { Mode::Content },
            buf: String::new(),
            tool_buf: String::new(),
            thinking: String::new(),
            content: String::new(),
            calls: Vec::new(),
        }
    }

    pub fn feed(&mut self, text: &str) -> Vec<ParseEvent> {
        self.buf.push_str(text);
        let mut ev = Vec::new();
        self.process(false, &mut ev);
        ev
    }

    pub fn finish(&mut self) -> Vec<ParseEvent> {
        let mut ev = Vec::new();
        self.process(true, &mut ev);
        if self.mode == Mode::Tool && !self.tool_buf.trim().is_empty() {
            let raw = std::mem::take(&mut self.tool_buf);
            self.finish_call(&raw, &mut ev);
        }
        ev
    }

    fn emit_text(&mut self, s: &str, ev: &mut Vec<ParseEvent>) {
        if s.is_empty() {
            return;
        }
        match self.mode {
            Mode::Think => {
                self.thinking.push_str(s);
                ev.push(ParseEvent::Thinking(s.to_string()));
            }
            Mode::Content => {
                self.content.push_str(s);
                ev.push(ParseEvent::Content(s.to_string()));
            }
            Mode::Tool => self.tool_buf.push_str(s),
        }
    }

    fn process(&mut self, flush: bool, ev: &mut Vec<ParseEvent>) {
        loop {
            // the tags that matter in the current mode
            let wanted: &[&str] = match self.mode {
                Mode::Content => &["<think>", "<tool_call>"],
                Mode::Think => &["</think>"],
                Mode::Tool => &["</tool_call>"],
            };
            let hit = wanted
                .iter()
                .filter_map(|t| self.buf.find(t).map(|i| (i, *t)))
                .min_by_key(|(i, _)| *i);
            if let Some((i, tag)) = hit {
                let before = self.buf[..i].to_string();
                self.emit_text(&before, ev);
                self.buf.drain(..i + tag.len());
                match tag {
                    "<think>" => self.mode = Mode::Think,
                    "</think>" => {
                        self.mode = Mode::Content;
                        // the model usually puts blank lines after </think>
                        let trimmed = self.buf.trim_start_matches('\n').to_string();
                        self.buf = trimmed;
                    }
                    "<tool_call>" => {
                        self.mode = Mode::Tool;
                        self.tool_buf.clear();
                        ev.push(ParseEvent::ToolCallStarted);
                    }
                    "</tool_call>" => {
                        let raw = std::mem::take(&mut self.tool_buf);
                        self.mode = Mode::Content;
                        self.finish_call(&raw, ev);
                    }
                    _ => {}
                }
                continue;
            }
            // no complete tag: emit everything except a possible partial tag at the end
            let keep = if flush { 0 } else { partial_tag_suffix(&self.buf) };
            let cut = self.buf.len() - keep;
            let out = self.buf[..cut].to_string();
            self.emit_text(&out, ev);
            self.buf.drain(..cut);
            break;
        }
    }

    fn finish_call(&mut self, raw: &str, ev: &mut Vec<ParseEvent>) {
        match parse_tool_call(raw) {
            Some((name, args)) => {
                self.calls.push((name.clone(), args.clone()));
                ev.push(ParseEvent::ToolCall { name, arguments: args });
            }
            None => ev.push(ParseEvent::BadToolCall(raw.trim().chars().take(400).collect())),
        }
    }
}

/// Length of the longest suffix of `s` that is a proper prefix of one of the tags.
fn partial_tag_suffix(s: &str) -> usize {
    let mut best = 0;
    for t in TAGS {
        for k in (1..t.len()).rev() {
            if k <= s.len() && s.is_char_boundary(s.len() - k) && t.starts_with(&s[s.len() - k..]) {
                best = best.max(k);
                break;
            }
        }
    }
    best
}

pub fn parse_tool_call(raw: &str) -> Option<(String, Value)> {
    let t = raw.trim();
    if t.starts_with('{') {
        let v: Value = serde_json::from_str(t).ok().or_else(|| serde_json::from_str(&repair_json(t)).ok())?;
        let name = v.get("name")?.as_str()?.to_string();
        let args = match v.get("arguments").or_else(|| v.get("parameters")) {
            Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Object(Map::new())),
            Some(a @ Value::Object(_)) => a.clone(),
            _ => Value::Object(Map::new()),
        };
        return Some((name, args));
    }
    parse_xml_call(t)
}

/// `<function=name>\n<parameter=key>\nvalue\n</parameter>\n</function>`
fn parse_xml_call(t: &str) -> Option<(String, Value)> {
    let start = t.find("<function=")? + "<function=".len();
    let end = t[start..].find('>')? + start;
    let name = t[start..end].trim().to_string();
    let body_end = t.rfind("</function>").unwrap_or(t.len());
    let mut body = &t[end + 1..body_end.max(end + 1)];
    let mut args = Map::new();
    while let Some(p) = body.find("<parameter=") {
        let ks = p + "<parameter=".len();
        let Some(ke) = body[ks..].find('>').map(|x| x + ks) else { break };
        let key = body[ks..ke].trim().to_string();
        let rest = &body[ke + 1..];
        let (val, next) = match rest.find("</parameter>") {
            Some(ve) => (&rest[..ve], &rest[ve + "</parameter>".len()..]),
            None => match rest.find("<parameter=") {
                Some(ve) => (&rest[..ve], &rest[ve..]),
                None => (rest, ""),
            },
        };
        let mut v = val.strip_prefix('\n').unwrap_or(val);
        v = v.strip_suffix('\n').unwrap_or(v);
        let parsed = match serde_json::from_str::<Value>(v.trim()) {
            Ok(j @ (Value::Number(_) | Value::Bool(_) | Value::Array(_) | Value::Object(_) | Value::Null)) => j,
            _ => Value::String(v.to_string()),
        };
        args.insert(key, parsed);
        body = next;
    }
    if name.is_empty() {
        return None;
    }
    Some((name, Value::Object(args)))
}

/// Fixes the most common slip: a trailing extra or missing closing brace.
fn repair_json(s: &str) -> String {
    let opens = s.matches('{').count() as i64;
    let closes = s.matches('}').count() as i64;
    let mut out = s.to_string();
    if closes > opens {
        for _ in 0..(closes - opens) {
            if let Some(i) = out.rfind('}') {
                out.remove(i);
            }
        }
    } else {
        for _ in 0..(opens - closes) {
            out.push('}');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(chunks: &[&str], think: bool) -> OutputParser {
        let mut p = OutputParser::new(think);
        for c in chunks {
            p.feed(c);
        }
        p.finish();
        p
    }

    #[test]
    fn thinking_then_answer_split_anywhere() {
        let p = run(&["考え", "中…</th", "ink>\n\n東京", "です。"], true);
        assert_eq!(p.thinking, "考え中…");
        assert_eq!(p.content, "東京です。");
    }

    #[test]
    fn json_tool_call() {
        let p = run(&["</think>\n\nはい。\n<tool", "_call>\n{\"name\": \"list_files\", \"arguments\": {\"path\": \"\"}}\n</tool_call>"], true);
        assert_eq!(p.content.trim(), "はい。");
        assert_eq!(p.calls, vec![("list_files".to_string(), json!({"path": ""}))]);
    }

    #[test]
    fn xml_tool_call_with_html() {
        let raw = "<tool_call>\n<function=create_app>\n<parameter=title>\n時計\n</parameter>\n<parameter=html>\n<!doctype html>\n<p>a < b</p>\n</parameter>\n</function>\n</tool_call>";
        let p = run(&[raw], false);
        assert_eq!(p.calls[0].0, "create_app");
        assert_eq!(p.calls[0].1["title"], "時計");
        assert_eq!(p.calls[0].1["html"], "<!doctype html>\n<p>a < b</p>");
    }

    #[test]
    fn xml_numbers_are_numbers() {
        let (_, a) = parse_tool_call("<function=set_scene>\n<parameter=brightness>\n1.5\n</parameter>\n</function>").unwrap();
        assert_eq!(a["brightness"], 1.5);
    }

    #[test]
    fn string_arguments_and_repair() {
        let (n, a) = parse_tool_call("{\"name\": \"read_file\", \"arguments\": \"{\\\"path\\\": \\\"a.txt\\\"}\"}").unwrap();
        assert_eq!(n, "read_file");
        assert_eq!(a["path"], "a.txt");
        let (n2, _) = parse_tool_call("{\"name\": \"list_apps\", \"arguments\": {}").unwrap();
        assert_eq!(n2, "list_apps");
    }

    #[test]
    fn lone_lt_is_not_swallowed() {
        let p = run(&["a <", " b"], false);
        assert_eq!(p.content, "a < b");
    }
}
