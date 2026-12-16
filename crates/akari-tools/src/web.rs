//! Opt-in web tools: Wikipedia search (official API) and reading a page as text.

use std::net::IpAddr;
use std::time::Duration;

use anyhow::{bail, Result};
use serde_json::Value;

use crate::ToolOutput;

const MAX_PAGE_BYTES: usize = 3_000_000;
const MAX_TEXT_CHARS: usize = 12_000;

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("akari/", env!("CARGO_PKG_VERSION"), " (local AI OS)"))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()?)
}

pub async fn search(args: &Value) -> Result<ToolOutput> {
    let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
    if q.is_empty() {
        bail!("query がありません");
    }
    let resp: Value = client()?
        .get("https://ja.wikipedia.org/w/api.php")
        .query(&[("action", "query"), ("list", "search"), ("srsearch", q), ("format", "json"), ("srlimit", "6"), ("utf8", "1")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let mut lines = Vec::new();
    if let Some(items) = resp["query"]["search"].as_array() {
        for it in items {
            let title = it["title"].as_str().unwrap_or("");
            let snippet = strip_tags(it["snippet"].as_str().unwrap_or(""));
            let url = format!("https://ja.wikipedia.org/wiki/{}", title.replace(' ', "_"));
            lines.push(format!("- {title}\n  {snippet}\n  {url}"));
        }
    }
    let n = lines.len();
    let body = if lines.is_empty() { "見つかりませんでした。".to_string() } else { lines.join("\n") };
    Ok(ToolOutput::ok(body, format!("Wikipedia で「{q}」を検索（{n} 件）")))
}

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local() || v.is_unspecified() || v.is_broadcast(),
        IpAddr::V6(v) => v.is_loopback() || v.is_unspecified() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
    }
}

pub async fn fetch(args: &Value) -> Result<ToolOutput> {
    let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    let parsed = reqwest::Url::parse(url).map_err(|_| anyhow::anyhow!("URL が正しくありません"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("http / https の URL だけ読めます");
    }
    let host = parsed.host_str().unwrap_or("");
    if host == "localhost" || host.ends_with(".local") {
        bail!("この PC や家の中のネットワークは読めません");
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    let addrs = tokio::net::lookup_host((host, port)).await?;
    for a in addrs {
        if is_private(a.ip()) {
            bail!("この PC や家の中のネットワークは読めません");
        }
    }
    let resp = client()?.get(parsed.clone()).send().await?.error_for_status()?;
    let ctype = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_PAGE_BYTES {
        bail!("ページが大きすぎます");
    }
    let raw = String::from_utf8_lossy(&bytes);
    let text = if ctype.contains("html") || raw.trim_start().starts_with('<') { html_to_text(&raw) } else { raw.into_owned() };
    let total = text.chars().count();
    let mut body: String = text.chars().take(MAX_TEXT_CHARS).collect();
    if total > MAX_TEXT_CHARS {
        body.push_str("\n…（以下省略）");
    }
    Ok(ToolOutput::ok(body, format!("{} を読みました", parsed.host_str().unwrap_or(url))))
}

fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out)
}

/// Very small HTML → text: drops script/style/nav blocks, keeps line structure.
pub fn html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut cleaned = String::with_capacity(html.len());
    let mut i = 0;
    let bytes = html.as_bytes();
    while i < bytes.len() {
        let mut skipped = false;
        for tag in ["script", "style", "noscript", "svg", "nav", "footer", "header"] {
            let open = format!("<{tag}");
            if lower[i..].starts_with(&open) {
                let close = format!("</{tag}>");
                if let Some(end) = lower[i..].find(&close) {
                    i += end + close.len();
                    skipped = true;
                    break;
                }
            }
        }
        if skipped {
            continue;
        }
        // keep line breaks for block elements
        for tag in ["<br", "<p", "<div", "<li", "<h1", "<h2", "<h3", "<h4", "<tr", "</p", "</div", "</li"] {
            if lower[i..].starts_with(tag) {
                cleaned.push('\n');
                break;
            }
        }
        let ch_len = html[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        cleaned.push_str(&html[i..i + ch_len]);
        i += ch_len;
    }
    let text = strip_tags(&cleaned);
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        let t = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            blank += 1;
            if blank == 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank = 0;
            out.push_str(&t);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_text() {
        let t = html_to_text("<html><head><style>x{}</style></head><body><h1>灯</h1><p>a &amp; b</p><script>evil()</script></body></html>");
        assert!(t.contains("灯"));
        assert!(t.contains("a & b"));
        assert!(!t.contains("evil"));
    }

    #[test]
    fn private_ips() {
        assert!(is_private("127.0.0.1".parse().unwrap()));
        assert!(is_private("192.168.1.2".parse().unwrap()));
        assert!(!is_private("8.8.8.8".parse().unwrap()));
    }
}
