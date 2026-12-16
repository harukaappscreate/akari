//! The tools Akari's AI can use. Everything the AI can touch is listed here.
//!
//! Safety rules:
//! - files: only inside `<data>/files` (see `akari_store::resolve_user_path`)
//! - overwriting or deleting anything asks the person first (`ToolContext::confirm`)
//! - apps run in a sandboxed iframe with no access to Akari's API
//! - the web tools exist only when the person turned "web access" on

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use akari_store::{resolve_user_path, Apps, Paths};
use serde_json::{json, Value};

mod web;

pub type ConfirmFn = Arc<dyn Fn(String, String) -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;
pub type EmitFn = Arc<dyn Fn(Value) + Send + Sync>;
pub type InfoFn = Arc<dyn Fn() -> Value + Send + Sync>;

#[derive(Clone)]
pub struct ToolContext {
    pub paths: Paths,
    pub apps: Apps,
    pub web_access: bool,
    /// Ask the person (title, detail) -> allowed?
    pub confirm: ConfirmFn,
    /// Send an instruction to the 3D desktop (open an app, change the scene)
    pub emit_ui: EmitFn,
    /// System information snapshot
    pub system_info: InfoFn,
}

#[derive(Debug, Clone)]
pub struct ToolOutput {
    pub ok: bool,
    /// What the model reads back
    pub content: String,
    /// One line for the person
    pub summary: String,
}

impl ToolOutput {
    fn ok(content: impl Into<String>, summary: impl Into<String>) -> Self {
        Self { ok: true, content: content.into(), summary: summary.into() }
    }
    fn err(msg: impl Into<String>) -> Self {
        let m = msg.into();
        Self { ok: false, content: format!("エラー: {m}"), summary: m }
    }
}

const MAX_READ_CHARS: usize = 24_000;
const MAX_WRITE_BYTES: usize = 2_000_000;

fn func(name: &str, description: &str, params: Value) -> Value {
    json!({"type": "function", "function": {"name": name, "description": description, "parameters": params}})
}

/// JSON-schema definitions given to the model.
pub fn schemas(web_access: bool) -> Vec<Value> {
    let mut v = vec![
        func(
            "list_files",
            "ファイル置き場（USB の files フォルダ）の中身を一覧します。",
            json!({"type":"object","properties":{"path":{"type":"string","description":"files からの相対パス。省略するといちばん上"}}}),
        ),
        func(
            "read_file",
            "ファイル置き場のテキストファイルを読みます。",
            json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        ),
        func(
            "write_file",
            "ファイル置き場にテキストファイルを書きます。既存のファイルを上書きするときは本人に確認が出ます。",
            json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}),
        ),
        func(
            "delete_file",
            "ファイル置き場のファイルを削除します。本人に確認が出ます。",
            json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        ),
        func(
            "create_app",
            "小さなアプリ（1 つの HTML ファイル）を作り、3D 空間に開きます。道具・ゲーム・計算機・可視化などを頼まれたときに使います。HTML には CSS と JavaScript をすべて含めてください。外部サイトは読み込めません。Three.js は <script type=\"importmap\">{\"imports\":{\"three\":\"/lib/three.module.js\",\"three/addons/\":\"/lib/addons/\"}}</script> で使えます。",
            json!({"type":"object","properties":{
                "title":{"type":"string","description":"アプリの名前（日本語で短く）"},
                "description":{"type":"string","description":"一行の説明"},
                "html":{"type":"string","description":"完全な HTML 文書"}
            },"required":["title","html"]}),
        ),
        func(
            "update_app",
            "作ったアプリを修正します（前の版も残ります）。",
            json!({"type":"object","properties":{
                "app_id":{"type":"string"},
                "html":{"type":"string","description":"修正後の完全な HTML 文書"},
                "title":{"type":"string"}
            },"required":["app_id","html"]}),
        ),
        func("list_apps", "これまでに作ったアプリの一覧を返します。", json!({"type":"object","properties":{}})),
        func(
            "open_app",
            "作ったアプリを 3D 空間に開きます。",
            json!({"type":"object","properties":{"app_id":{"type":"string"}},"required":["app_id"]}),
        ),
        func(
            "delete_app",
            "作ったアプリを削除します。本人に確認が出ます。",
            json!({"type":"object","properties":{"app_id":{"type":"string"}},"required":["app_id"]}),
        ),
        func(
            "system_info",
            "この PC の状態（CPU・メモリ・GPU・USB の空き・AI モデル）を調べます。",
            json!({"type":"object","properties":{}}),
        ),
        func(
            "set_scene",
            "3D 空間の雰囲気を変えます。灯りの色・明るさ・時間帯を指定できます。",
            json!({"type":"object","properties":{
                "light_color":{"type":"string","description":"灯りの色 #rrggbb"},
                "brightness":{"type":"number","description":"0.2〜2.0（標準 1.0）"},
                "mood":{"type":"string","enum":["night","dawn","dusk","day"],"description":"時間帯"}
            }}),
        ),
    ];
    if web_access {
        v.push(func(
            "web_search",
            "Wikipedia（日本語版）を検索します。最新の出来事は載っていないことがあります。",
            json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}),
        ));
        v.push(func(
            "fetch_url",
            "Web ページを読み、本文のテキストを返します。",
            json!({"type":"object","properties":{"url":{"type":"string"}},"required":["url"]}),
        ));
    }
    v
}

/// Tool names that need a "yes" from the person before they run (for the UI legend).
pub fn needs_confirmation(name: &str) -> bool {
    matches!(name, "delete_file" | "delete_app")
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str())
}

pub async fn execute(ctx: &ToolContext, name: &str, args: &Value) -> ToolOutput {
    let res = match name {
        "list_files" => list_files(ctx, args),
        "read_file" => read_file(ctx, args),
        "write_file" => write_file(ctx, args).await,
        "delete_file" => delete_file(ctx, args).await,
        "create_app" => create_app(ctx, args),
        "update_app" => update_app(ctx, args),
        "list_apps" => list_apps(ctx),
        "open_app" => open_app(ctx, args),
        "delete_app" => delete_app(ctx, args).await,
        "system_info" => Ok(system_info(ctx)),
        "set_scene" => Ok(set_scene(ctx, args)),
        "web_search" if ctx.web_access => web::search(args).await,
        "fetch_url" if ctx.web_access => web::fetch(args).await,
        "web_search" | "fetch_url" => Err(anyhow::anyhow!("Web アクセスは設定でオフになっています")),
        _ => Err(anyhow::anyhow!("「{name}」という道具はありません")),
    };
    res.unwrap_or_else(|e| ToolOutput::err(format!("{e:#}")))
}

fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1000.0 && i < U.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 { format!("{n} B") } else { format!("{v:.1} {}", U[i]) }
}

fn list_files(ctx: &ToolContext, args: &Value) -> anyhow::Result<ToolOutput> {
    let rel = arg_str(args, "path").unwrap_or("");
    let dir = resolve_user_path(&ctx.paths.files, rel)?;
    let mut lines = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .map_err(|_| anyhow::anyhow!("フォルダ「{rel}」が見つかりません"))?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries.iter().take(500) {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("._") || name == ".DS_Store" {
            continue;
        }
        let md = e.metadata().ok();
        if md.as_ref().map(|m| m.is_dir()).unwrap_or(false) {
            lines.push(format!("{name}/"));
        } else {
            lines.push(format!("{name}  ({})", human_size(md.map(|m| m.len()).unwrap_or(0))));
        }
    }
    let shown = if rel.is_empty() { "files".to_string() } else { format!("files/{rel}") };
    let body = if lines.is_empty() { "（空です）".to_string() } else { lines.join("\n") };
    Ok(ToolOutput::ok(format!("{shown} の中身:\n{body}"), format!("{shown} を一覧（{} 件）", lines.len())))
}

fn read_file(ctx: &ToolContext, args: &Value) -> anyhow::Result<ToolOutput> {
    let rel = arg_str(args, "path").ok_or_else(|| anyhow::anyhow!("path がありません"))?;
    let p = resolve_user_path(&ctx.paths.files, rel)?;
    let data = std::fs::read(&p).map_err(|_| anyhow::anyhow!("「{rel}」が見つかりません"))?;
    let text = String::from_utf8_lossy(&data);
    let total = text.chars().count();
    let mut body: String = text.chars().take(MAX_READ_CHARS).collect();
    if total > MAX_READ_CHARS {
        body.push_str(&format!("\n…（長いので先頭 {MAX_READ_CHARS} 文字だけ。全体は {total} 文字）"));
    }
    Ok(ToolOutput::ok(body, format!("{rel} を読みました")))
}

async fn write_file(ctx: &ToolContext, args: &Value) -> anyhow::Result<ToolOutput> {
    let rel = arg_str(args, "path").ok_or_else(|| anyhow::anyhow!("path がありません"))?;
    let content = arg_str(args, "content").unwrap_or("");
    if content.len() > MAX_WRITE_BYTES {
        anyhow::bail!("内容が大きすぎます");
    }
    let p = resolve_user_path(&ctx.paths.files, rel)?;
    if p.is_dir() {
        anyhow::bail!("「{rel}」はフォルダです");
    }
    if p.exists() {
        let ok = (ctx.confirm)(
            format!("「{rel}」を上書きしますか？"),
            format!("AI がファイルを書き換えようとしています（新しい内容 {}）。", human_size(content.len() as u64)),
        )
        .await;
        if !ok {
            return Ok(ToolOutput::err("本人が上書きを許可しませんでした"));
        }
    }
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    akari_store::write_atomic(&p, content.as_bytes())?;
    Ok(ToolOutput::ok(format!("files/{rel} に保存しました"), format!("{rel} に保存")))
}

async fn delete_file(ctx: &ToolContext, args: &Value) -> anyhow::Result<ToolOutput> {
    let rel = arg_str(args, "path").ok_or_else(|| anyhow::anyhow!("path がありません"))?;
    let p = resolve_user_path(&ctx.paths.files, rel)?;
    if !p.exists() {
        anyhow::bail!("「{rel}」が見つかりません");
    }
    if p == ctx.paths.files {
        anyhow::bail!("ファイル置き場そのものは削除できません");
    }
    let ok = (ctx.confirm)(format!("「{rel}」を削除しますか？"), "削除したファイルは元に戻せません。".into()).await;
    if !ok {
        return Ok(ToolOutput::err("本人が削除を許可しませんでした"));
    }
    if p.is_dir() {
        std::fs::remove_dir_all(&p)?;
    } else {
        std::fs::remove_file(&p)?;
    }
    Ok(ToolOutput::ok(format!("files/{rel} を削除しました"), format!("{rel} を削除")))
}

fn create_app(ctx: &ToolContext, args: &Value) -> anyhow::Result<ToolOutput> {
    let title = arg_str(args, "title").unwrap_or("").trim();
    let desc = arg_str(args, "description").unwrap_or("").trim();
    let html = arg_str(args, "html").ok_or_else(|| anyhow::anyhow!("html がありません"))?;
    if !html.to_ascii_lowercase().contains("<") {
        anyhow::bail!("html が HTML 文書になっていません");
    }
    // same title → new version of that app
    let existing = if title.is_empty() { None } else { ctx.apps.find_by_title(title) };
    let meta = ctx.apps.save(existing.as_ref().map(|m| m.id.as_str()), title, desc, html)?;
    (ctx.emit_ui)(json!({"action": "open_app", "app": meta}));
    Ok(ToolOutput::ok(
        format!("アプリ「{}」(app_id: {}, 版 {}) を保存して開きました。", meta.title, meta.id, meta.version),
        format!("アプリ「{}」を作成", meta.title),
    ))
}

fn update_app(ctx: &ToolContext, args: &Value) -> anyhow::Result<ToolOutput> {
    let id = arg_str(args, "app_id").ok_or_else(|| anyhow::anyhow!("app_id がありません"))?;
    let html = arg_str(args, "html").ok_or_else(|| anyhow::anyhow!("html がありません"))?;
    let title = arg_str(args, "title").unwrap_or("");
    let meta = ctx.apps.save(Some(id), title, "", html)?;
    (ctx.emit_ui)(json!({"action": "open_app", "app": meta}));
    Ok(ToolOutput::ok(
        format!("アプリ「{}」を版 {} に更新して開きました。", meta.title, meta.version),
        format!("アプリ「{}」を修正（版 {}）", meta.title, meta.version),
    ))
}

fn list_apps(ctx: &ToolContext) -> anyhow::Result<ToolOutput> {
    let apps = ctx.apps.list();
    if apps.is_empty() {
        return Ok(ToolOutput::ok("まだアプリはありません。", "アプリ一覧（0 件）"));
    }
    let lines: Vec<String> = apps
        .iter()
        .map(|a| format!("- {}（app_id: {}, 版 {}）{}", a.title, a.id, a.version, if a.description.is_empty() { String::new() } else { format!(": {}", a.description) }))
        .collect();
    Ok(ToolOutput::ok(lines.join("\n"), format!("アプリ一覧（{} 件）", apps.len())))
}

fn open_app(ctx: &ToolContext, args: &Value) -> anyhow::Result<ToolOutput> {
    let id = arg_str(args, "app_id").ok_or_else(|| anyhow::anyhow!("app_id がありません"))?;
    let meta = ctx.apps.meta(id).map_err(|_| anyhow::anyhow!("app_id「{id}」のアプリはありません"))?;
    (ctx.emit_ui)(json!({"action": "open_app", "app": meta}));
    Ok(ToolOutput::ok(format!("「{}」を開きました。", meta.title), format!("「{}」を開く", meta.title)))
}

async fn delete_app(ctx: &ToolContext, args: &Value) -> anyhow::Result<ToolOutput> {
    let id = arg_str(args, "app_id").ok_or_else(|| anyhow::anyhow!("app_id がありません"))?;
    let meta = ctx.apps.meta(id).map_err(|_| anyhow::anyhow!("app_id「{id}」のアプリはありません"))?;
    let ok = (ctx.confirm)(format!("アプリ「{}」を削除しますか？", meta.title), "すべての版が消え、元に戻せません。".into()).await;
    if !ok {
        return Ok(ToolOutput::err("本人が削除を許可しませんでした"));
    }
    ctx.apps.delete(id)?;
    (ctx.emit_ui)(json!({"action": "close_app", "app_id": id}));
    Ok(ToolOutput::ok(format!("「{}」を削除しました。", meta.title), format!("アプリ「{}」を削除", meta.title)))
}

fn system_info(ctx: &ToolContext) -> ToolOutput {
    let info = (ctx.system_info)();
    ToolOutput::ok(serde_json::to_string_pretty(&info).unwrap_or_default(), "PC の状態を確認")
}

fn set_scene(ctx: &ToolContext, args: &Value) -> ToolOutput {
    let mut scene = serde_json::Map::new();
    if let Some(c) = arg_str(args, "light_color") {
        if akari_store::settings::is_hex_color(c) {
            scene.insert("light_color".into(), json!(c));
        }
    }
    if let Some(b) = args.get("brightness").and_then(|v| v.as_f64()) {
        scene.insert("brightness".into(), json!(b.clamp(0.2, 2.0)));
    }
    if let Some(m) = arg_str(args, "mood") {
        if ["night", "dawn", "dusk", "day"].contains(&m) {
            scene.insert("mood".into(), json!(m));
        }
    }
    if scene.is_empty() {
        return ToolOutput::err("変更する項目がありません");
    }
    (ctx.emit_ui)(json!({"action": "scene", "scene": Value::Object(scene.clone())}));
    ToolOutput::ok(format!("空間を変更しました: {}", Value::Object(scene)), "空間の雰囲気を変更")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn ctx(tag: &str, confirm_answer: bool) -> (ToolContext, Arc<Mutex<Vec<Value>>>) {
        let root = std::env::temp_dir().join(format!("akari-tools-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::new(&root);
        paths.ensure().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev2 = events.clone();
        let c = ToolContext {
            apps: Apps::new(&paths),
            paths,
            web_access: false,
            confirm: Arc::new(move |_, _| Box::pin(async move { confirm_answer })),
            emit_ui: Arc::new(move |v| ev2.lock().unwrap().push(v)),
            system_info: Arc::new(|| json!({"ok": true})),
        };
        (c, events)
    }

    #[tokio::test]
    async fn files_and_confirmation() {
        let (c, _) = ctx("files", false);
        let w = execute(&c, "write_file", &json!({"path": "memo/a.txt", "content": "灯"})).await;
        assert!(w.ok, "{}", w.content);
        let r = execute(&c, "read_file", &json!({"path": "memo/a.txt"})).await;
        assert_eq!(r.content, "灯");
        // overwrite is refused because confirm answers false
        let w2 = execute(&c, "write_file", &json!({"path": "memo/a.txt", "content": "x"})).await;
        assert!(!w2.ok);
        let d = execute(&c, "delete_file", &json!({"path": "memo/a.txt"})).await;
        assert!(!d.ok);
        let esc = execute(&c, "read_file", &json!({"path": "../akari/settings.json"})).await;
        assert!(!esc.ok);
        let web = execute(&c, "fetch_url", &json!({"url": "https://example.com"})).await;
        assert!(!web.ok);
        let l = execute(&c, "list_files", &json!({})).await;
        assert!(l.content.contains("memo/"));
    }

    #[tokio::test]
    async fn apps_open_in_ui() {
        let (c, ev) = ctx("apps", true);
        let a = execute(&c, "create_app", &json!({"title": "時計", "html": "<!doctype html><p>t</p>"})).await;
        assert!(a.ok, "{}", a.content);
        assert_eq!(ev.lock().unwrap()[0]["action"], "open_app");
        let again = execute(&c, "create_app", &json!({"title": "時計", "html": "<p>v2</p>"})).await;
        assert!(again.content.contains("版 2"));
        let s = execute(&c, "set_scene", &json!({"mood": "dawn", "brightness": 5})).await;
        assert!(s.ok);
        assert_eq!(ev.lock().unwrap().last().unwrap()["scene"]["brightness"], 2.0);
    }
}
