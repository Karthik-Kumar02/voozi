use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    English,
    Hindi,
    Hinglish,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Local,
    GeminiFree,
    GeminiPaid,
    Haiku,
}

/// Which engine serves `provider: local`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalEngineKind {
    Bundled,
    Ollama,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    Best,
    Fast,
}

/// New fields carry serde defaults so 0.1.5 files load, and 0.1.5 (which ignores unknown
/// fields) still reads files written by this version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub version: u32,
    pub language: Language,
    pub provider: ProviderKind,
    #[serde(deserialize_with = "known_hotkey")]
    pub hotkey: String,
    pub learn_from_corrections: bool,
    pub keep_history: bool,
    pub whisper_model: String,
    /// Missing means a 0.1.5 upgrader, who keeps Ollama.
    #[serde(default = "upgrade_engine")]
    pub local_engine: LocalEngineKind,
    /// Read and ignored since 1.0.0 (one model); kept so older files and older versions still load.
    #[serde(default)]
    pub speed: Option<Speed>,
    #[serde(default)]
    pub builtin_offer_done: bool,
    /// Input device name; `None` means the system default.
    #[serde(default)]
    pub mic: Option<String>,
}

fn upgrade_engine() -> LocalEngineKind {
    LocalEngineKind::Ollama
}

/// A hotkey this build offers, else `Fn`.
fn known_hotkey<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let k = String::deserialize(d)?;
    Ok(if HOTKEYS.contains(&k.as_str()) { k } else { default_hotkey().to_string() })
}

pub fn default_hotkey() -> &'static str {
    "Fn"
}

/// The hotkeys the settings page offers on macOS.
pub const HOTKEYS: [&str; 5] = ["Fn", "RightAlt", "RightCmd", "RightCtrl", "F13"];

impl Settings {
    /// Local served by the bundled engine (new installs), not by Ollama (0.1.5 upgraders).
    pub fn bundled(&self) -> bool {
        self.provider == ProviderKind::Local && self.local_engine == LocalEngineKind::Bundled
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: 1,
            language: Language::Auto,
            provider: ProviderKind::Local,
            hotkey: default_hotkey().to_string(),
            learn_from_corrections: true,
            keep_history: true,
            whisper_model: "ggml-large-v3-turbo-q8_0.bin".to_string(),
            local_engine: LocalEngineKind::Bundled,
            speed: None,
            builtin_offer_done: true,
            mic: None,
        }
    }
}
