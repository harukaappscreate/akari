//! The data area lives on the exFAT partition of the USB stick so that it can also
//! be opened from a Mac or Windows. Layout:
//!
//! ```text
//! <data>/models/            GGUF model files
//! <data>/files/             the user's files (the only place the AI may touch)
//! <data>/akari/settings.json
//! <data>/akari/chats/<id>.json
//! <data>/akari/apps/<id>/meta.json, v1.html, v2.html, ...
//! <data>/logs/              logs for troubleshooting
//! ```

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod settings;
pub use settings::Settings;

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
    pub models: PathBuf,
    pub files: PathBuf,
    pub akari: PathBuf,
    pub chats: PathBuf,
    pub apps: PathBuf,
    pub logs: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let akari = root.join("akari");
        Self {
            models: root.join("models"),
            files: root.join("files"),
            chats: akari.join("chats"),
            apps: akari.join("apps"),
            logs: root.join("logs"),
            akari,
            root,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        for d in [&self.models, &self.files, &self.akari, &self.chats, &self.apps, &self.logs] {
            fs::create_dir_all(d).with_context(|| format!("cannot create {}", d.display()))?;
        }
        Ok(())
    }

    pub fn settings_file(&self) -> PathBuf {
        self.akari.join("settings.json")
    }
}

/// Writes through a temporary file and renames, so a power cut never leaves half a file.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp~");
    {
        let mut f = fs::File::create(&tmp).with_context(|| format!("cannot write {}", tmp.display()))?;
        f.write_all(data)?;
        f.sync_all().ok();
    }
    fs::rename(&tmp, path).with_context(|| format!("cannot replace {}", path.display()))?;
    Ok(())
}

fn now() -> DateTime<Local> {
    Local::now()
}

fn short_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// ---------------------------------------------------------------- conversations

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub created: DateTime<Local>,
    pub updated: DateTime<Local>,
    /// Messages in the OpenAI-style shape used by chat templates:
    /// {role, content, reasoning_content?, tool_calls?, name?}
    pub messages: Vec<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
    pub updated: DateTime<Local>,
    pub n_messages: usize,
}

#[derive(Clone)]
pub struct Chats {
    dir: PathBuf,
}

impl Chats {
    pub fn new(paths: &Paths) -> Self {
        Self { dir: paths.chats.clone() }
    }

    pub fn create(&self) -> Conversation {
        let t = now();
        Conversation { id: short_id(), title: "新しい会話".into(), created: t, updated: t, messages: Vec::new() }
    }

    fn file(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            bail!("invalid conversation id");
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    pub fn load(&self, id: &str) -> Result<Conversation> {
        let data = fs::read(self.file(id)?).context("conversation not found")?;
        Ok(serde_json::from_slice(&data)?)
    }

    pub fn save(&self, conv: &mut Conversation) -> Result<()> {
        conv.updated = now();
        if conv.title == "新しい会話" {
            if let Some(first) = conv
                .messages
                .iter()
                .find(|m| m["role"] == "user")
                .and_then(|m| m["content"].as_str())
            {
                let t: String = first.trim().chars().take(28).collect();
                if !t.is_empty() {
                    conv.title = t;
                }
            }
        }
        write_atomic(&self.file(&conv.id)?, &serde_json::to_vec_pretty(conv)?)
    }

    pub fn list(&self) -> Vec<ConversationSummary> {
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(&self.dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                if let Ok(data) = fs::read(&p) {
                    if let Ok(c) = serde_json::from_slice::<Conversation>(&data) {
                        out.push(ConversationSummary {
                            id: c.id,
                            title: c.title,
                            updated: c.updated,
                            n_messages: c.messages.len(),
                        });
                    }
                }
            }
        }
        out.sort_by(|a, b| b.updated.cmp(&a.updated));
        out
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        fs::remove_file(self.file(id)?).context("conversation not found")?;
        Ok(())
    }
}

// ---------------------------------------------------------------- apps

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppMeta {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub created: DateTime<Local>,
    pub updated: DateTime<Local>,
    pub version: u32,
}

#[derive(Clone)]
pub struct Apps {
    dir: PathBuf,
}

pub const MAX_APP_BYTES: usize = 1_500_000;

impl Apps {
    pub fn new(paths: &Paths) -> Self {
        Self { dir: paths.apps.clone() }
    }

    fn app_dir(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            bail!("invalid app id");
        }
        Ok(self.dir.join(id))
    }

    pub fn list(&self) -> Vec<AppMeta> {
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(&self.dir) {
            for ent in rd.flatten() {
                if let Ok(data) = fs::read(ent.path().join("meta.json")) {
                    if let Ok(m) = serde_json::from_slice::<AppMeta>(&data) {
                        out.push(m);
                    }
                }
            }
        }
        out.sort_by(|a, b| b.updated.cmp(&a.updated));
        out
    }

    pub fn meta(&self, id: &str) -> Result<AppMeta> {
        let data = fs::read(self.app_dir(id)?.join("meta.json")).context("app not found")?;
        Ok(serde_json::from_slice(&data)?)
    }

    pub fn html(&self, id: &str) -> Result<String> {
        let m = self.meta(id)?;
        let p = self.app_dir(id)?.join(format!("v{}.html", m.version));
        Ok(fs::read_to_string(p)?)
    }

    pub fn find_by_title(&self, title: &str) -> Option<AppMeta> {
        self.list().into_iter().find(|m| m.title == title)
    }

    /// Creates a new app, or a new version when `id` is given.
    pub fn save(&self, id: Option<&str>, title: &str, description: &str, html: &str) -> Result<AppMeta> {
        if html.len() > MAX_APP_BYTES {
            bail!("app is too large ({} bytes, limit {MAX_APP_BYTES})", html.len());
        }
        let t = now();
        let mut meta = match id {
            Some(id) => {
                let mut m = self.meta(id)?;
                m.version += 1;
                m.updated = t;
                if !title.is_empty() {
                    m.title = title.to_string();
                }
                if !description.is_empty() {
                    m.description = description.to_string();
                }
                m
            }
            None => AppMeta {
                id: short_id(),
                title: if title.is_empty() { "無題のアプリ".into() } else { title.to_string() },
                description: description.to_string(),
                created: t,
                updated: t,
                version: 1,
            },
        };
        meta.title = meta.title.chars().take(60).collect();
        let dir = self.app_dir(&meta.id)?;
        fs::create_dir_all(&dir)?;
        write_atomic(&dir.join(format!("v{}.html", meta.version)), html.as_bytes())?;
        write_atomic(&dir.join("meta.json"), &serde_json::to_vec_pretty(&meta)?)?;
        Ok(meta)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let dir = self.app_dir(id)?;
        if !dir.exists() {
            bail!("app not found");
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}

// ---------------------------------------------------------------- user files

/// Resolves a user-supplied relative path inside `<data>/files`, refusing anything
/// that would escape it (absolute paths, `..`, symlinks pointing outside).
pub fn resolve_user_path(files_root: &Path, rel: &str) -> Result<PathBuf> {
    let mut rel = rel.trim().trim_start_matches(['/', '\\']);
    // models often write the folder name itself ("files/memo.txt")
    for prefix in ["files/", "files\\"] {
        if let Some(r) = rel.strip_prefix(prefix) {
            rel = r;
        }
    }
    if rel == "files" || rel == "." {
        rel = "";
    }
    let mut out = files_root.to_path_buf();
    for part in Path::new(rel).components() {
        match part {
            std::path::Component::Normal(p) => out.push(p),
            std::path::Component::CurDir => {}
            _ => bail!("「{rel}」はファイル置き場の外を指しています"),
        }
    }
    // if it already exists, make sure the real path is still inside
    if out.exists() {
        let real = out.canonicalize()?;
        let root = files_root.canonicalize()?;
        if !real.starts_with(&root) {
            bail!("「{rel}」はファイル置き場の外を指しています");
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("akari-store-{}", short_id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn user_paths_cannot_escape() {
        let root = tmp();
        assert!(resolve_user_path(&root, "../etc/passwd").is_err());
        assert!(resolve_user_path(&root, "a/../../b").is_err());
        assert_eq!(resolve_user_path(&root, "/memo.txt").unwrap(), root.join("memo.txt"));
        assert_eq!(resolve_user_path(&root, "dir/x.md").unwrap(), root.join("dir/x.md"));
        assert_eq!(resolve_user_path(&root, "files/memo.txt").unwrap(), root.join("memo.txt"));
        assert_eq!(resolve_user_path(&root, "files").unwrap(), root);
    }

    #[test]
    fn apps_and_chats_roundtrip() {
        let root = tmp();
        let paths = Paths::new(&root);
        paths.ensure().unwrap();
        let apps = Apps::new(&paths);
        let a = apps.save(None, "時計", "", "<p>1</p>").unwrap();
        let b = apps.save(Some(&a.id), "", "", "<p>2</p>").unwrap();
        assert_eq!(b.version, 2);
        assert_eq!(apps.html(&a.id).unwrap(), "<p>2</p>");
        assert_eq!(apps.list().len(), 1);

        let chats = Chats::new(&paths);
        let mut c = chats.create();
        c.messages.push(serde_json::json!({"role":"user","content":"こんにちは、灯"}));
        chats.save(&mut c).unwrap();
        assert_eq!(chats.load(&c.id).unwrap().title, "こんにちは、灯");
        assert_eq!(chats.list().len(), 1);
        chats.delete(&c.id).unwrap();
        assert!(chats.list().is_empty());
    }
}
