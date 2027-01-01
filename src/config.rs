use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceLang {
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "ja")]
    Japanese,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "auto")]
    Auto,
}

impl SourceLang {
    pub fn code(self) -> &'static str {
        match self {
            SourceLang::Chinese => "zh-CN",
            SourceLang::Japanese => "ja",
            SourceLang::English => "en",
            SourceLang::Auto => "auto",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SourceLang::Chinese => "Trung (zh-CN)",
            SourceLang::Japanese => "Nhật (ja)",
            SourceLang::English => "Anh (en)",
            SourceLang::Auto => "Tự nhận diện",
        }
    }

    pub const ALL: [SourceLang; 4] = [
        SourceLang::Chinese,
        SourceLang::Japanese,
        SourceLang::English,
        SourceLang::Auto,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranslateMode {
    NovelPage,
    VideoSubtitle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub lang: SourceLang,
    pub mode: TranslateMode,
    pub eco: bool,
    pub poll_interval_ms: u64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            lang: SourceLang::Chinese,
            mode: TranslateMode::VideoSubtitle,
            eco: true,
            poll_interval_ms: 180,
        }
    }
}

pub fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_config(cfg: &AppConfig) {
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(config_path(), json);
    }
}
