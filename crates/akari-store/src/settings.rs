use std::fs;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::write_atomic;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Allow other computers on the LAN to open Akari (needs the access code)
    pub lan_access: bool,
    /// Access code for LAN clients (generated on first use)
    pub lan_code: String,
    /// Let the AI search Wikipedia and read web pages
    pub web_access: bool,
    /// Show and use the model's thinking
    pub thinking: bool,
    /// Model file name inside <data>/models (empty = the default model)
    pub model_file: String,
    pub n_ctx: i32,
    pub temperature: f32,
    pub max_tokens: i32,
    /// Look of the 3D space, changed from the settings panel or by the AI
    pub scene: SceneSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneSettings {
    pub light_color: String,
    pub brightness: f32,
    pub mood: String,
}

impl Default for SceneSettings {
    fn default() -> Self {
        Self { light_color: "#ffb760".into(), brightness: 1.0, mood: "night".into() }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lan_access: false,
            lan_code: String::new(),
            web_access: false,
            thinking: true,
            model_file: String::new(),
            n_ctx: 32768,
            temperature: 0.6,
            max_tokens: 12288,
            scene: SceneSettings::default(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        fs::read(path)
            .ok()
            .and_then(|d| serde_json::from_slice::<Settings>(&d).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    /// Applies a partial JSON update coming from the UI, keeping unknown fields out.
    pub fn merge(&mut self, patch: &serde_json::Value) -> Result<()> {
        let mut cur = serde_json::to_value(&*self)?;
        merge_json(&mut cur, patch);
        *self = serde_json::from_value(cur)?;
        self.clamp();
        Ok(())
    }

    pub fn clamp(&mut self) {
        self.n_ctx = self.n_ctx.clamp(4096, 131072);
        self.temperature = self.temperature.clamp(0.0, 1.5);
        self.max_tokens = self.max_tokens.clamp(256, 32768);
        self.scene.brightness = self.scene.brightness.clamp(0.2, 2.0);
        if !is_hex_color(&self.scene.light_color) {
            self.scene.light_color = SceneSettings::default().light_color;
        }
    }
}

pub fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn merge_json(dst: &mut serde_json::Value, patch: &serde_json::Value) {
    match (dst, patch) {
        (serde_json::Value::Object(d), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                if let Some(slot) = d.get_mut(k) {
                    merge_json(slot, v);
                }
            }
        }
        (d, p) => *d = p.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_ignores_unknown_and_clamps() {
        let mut s = Settings::default();
        s.merge(&serde_json::json!({"web_access": true, "bogus": 1, "scene": {"brightness": 9.0}}))
            .unwrap();
        assert!(s.web_access);
        assert_eq!(s.scene.brightness, 2.0);
        assert_eq!(s.scene.light_color, "#ffb760");
    }
}
