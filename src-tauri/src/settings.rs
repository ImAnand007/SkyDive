use serde::{Deserialize, Serialize};
use skydive_claude::Effort;
use skydive_core::broker::Autonomy;
use std::{fs, path::PathBuf};
use tauri::{AppHandle, Manager};

/// Runs on this computer through Ollama, with no key and no cost.
pub const LOCAL: &str = "local";
const MODELS: &[&str] = &["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5", LOCAL];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Thinking {
    Low,
    Medium,
    High,
}

impl From<Thinking> for Effort {
    fn from(t: Thinking) -> Self {
        match t {
            Thinking::Low => Effort::Low,
            Thinking::Medium => Effort::Medium,
            Thinking::High => Effort::High,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub model: String,
    pub effort: Thinking,
    pub autonomy: Autonomy,
    pub practice: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { model: MODELS[0].into(), effort: Thinking::Low, autonomy: Autonomy::default(), practice: false }
    }
}

#[derive(Serialize)]
pub struct Status {
    pub settings: Settings,
    pub has_key: bool,
    pub shortcuts: Shortcuts,
}

/// The names of the shortcuts that were free. `None` means other apps hold them all.
#[derive(Serialize, Clone)]
pub struct Shortcuts {
    pub show: Option<String>,
    pub stop: Option<String>,
}

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_config_dir().map_err(|e| e.to_string())?.join("settings.json"))
}

/// Missing or damaged settings fall back to the defaults, which are the safe ones.
pub fn load(app: &AppHandle) -> Settings {
    file(app)
        .ok()
        .and_then(|f| fs::read(f).ok())
        .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
        .filter(|s| MODELS.contains(&s.model.as_str()))
        .unwrap_or_default()
}

pub fn save(app: &AppHandle, s: &Settings) -> Result<(), String> {
    if !MODELS.contains(&s.model.as_str()) {
        return Err("That model is not supported".into());
    }
    let f = file(app)?;
    let json = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    f.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| fs::write(&f, json)).map_err(|e| format!("Could not save settings: {e}"))
}

/// Both names are from before the app was called Tiller. Changing them would lose saved keys.
fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("SkyDive", "claude-api-key").map_err(|e| format!("Windows Credential Manager is not available: {e}"))
}

pub fn key() -> Option<String> {
    entry().ok()?.get_password().ok().filter(|k| !k.is_empty())
}

pub fn has_key() -> bool {
    key().is_some() || std::env::var_os("ANTHROPIC_API_KEY").is_some_and(|k| !k.is_empty())
}

/// An empty key removes the saved one.
pub fn save_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        entry()?.delete_credential()
    } else {
        entry()?.set_password(key)
    }
    .map_err(|e| format!("Could not update the saved key: {e}"))
}
