//! App configuration: stored as config.json in the app config dir.
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const WIDTH_MIN: u32 = 320;
pub const WIDTH_DEFAULT: u32 = 420;
const FILE: &str = "config.json";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Vi,
    En,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    #[default]
    Agy,
    Codex,
    Claude,
}

/// The model and thinking level last chosen for an agent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub model: String,
    pub effort: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    pub hotkey_toggle: String,
    pub dock_width: u32,
    pub language: Language,
    pub default_agent: AgentKind,
    pub default_cwd: PathBuf,
    /// The agent used last; the dock opens with it.
    pub last_agent: AgentKind,
    pub choices: std::collections::HashMap<AgentKind, Choice>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            // Super is taken by the Cinnamon menu on Linux; Ctrl+Alt+A works everywhere.
            hotkey_toggle: "Ctrl+Alt+A".into(),
            dock_width: WIDTH_DEFAULT,
            language: Language::System,
            default_agent: AgentKind::Agy,
            default_cwd: home.join(".edgemate").join("work"),
            last_agent: AgentKind::Agy,
            choices: Default::default(),
        }
    }
}

/// Settings saved from the page. The default working folder is not the page's to set: it is the
/// root Edgemate trusts for searches and agents (it changes only through Rust).
pub fn from_page(current: &AppConfig, asked: AppConfig) -> AppConfig {
    AppConfig { default_cwd: current.default_cwd.clone(), ..asked }
}

/// Clamp a dock width to [320, 50% of the monitor width].
pub fn clamp_width(w: u32, monitor_w: u32) -> u32 {
    let max = (monitor_w / 2).max(WIDTH_MIN);
    w.clamp(WIDTH_MIN, max)
}

/// Load config; a missing or unreadable file gives the defaults.
pub fn load(dir: &Path) -> AppConfig {
    std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(dir: &Path, cfg: &AppConfig) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_string_pretty(cfg).map_err(io::Error::other)?;
    std::fs::write(dir.join(FILE), json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values() {
        let c = AppConfig::default();
        assert_eq!(c.hotkey_toggle, "Ctrl+Alt+A");
        assert_eq!(c.dock_width, 420);
        assert_eq!(c.language, Language::System);
        assert_eq!(c.default_agent, AgentKind::Agy);
        assert!(c.default_cwd.ends_with(".edgemate/work"));
    }

    #[test]
    fn old_config_files_still_load() {
        let d = tempfile::tempdir().unwrap();
        let plan1 = r#"{"hotkey_toggle":"Ctrl+Alt+A","dock_width":420,"language":"vi","default_agent":"agy","default_cwd":"/tmp/w"}"#;
        std::fs::write(d.path().join("config.json"), plan1).unwrap();
        let c = load(d.path());
        assert_eq!(c.language, Language::Vi);
        assert_eq!(c.last_agent, AgentKind::Agy);
        assert!(c.choices.is_empty());
    }

    #[test]
    fn choices_roundtrip_per_agent() {
        let d = tempfile::tempdir().unwrap();
        let mut c = AppConfig::default();
        c.last_agent = AgentKind::Codex;
        c.choices.insert(AgentKind::Codex, Choice { model: "gpt-a".into(), effort: Some("max".into()) });
        c.choices.insert(AgentKind::Claude, Choice { model: "sonnet".into(), effort: None });
        save(d.path(), &c).unwrap();
        assert_eq!(load(d.path()), c);
    }

    #[test]
    fn the_page_cannot_change_the_default_folder() {
        let cur = AppConfig::default();
        let mut asked = cur.clone();
        asked.default_cwd = PathBuf::from("/home/u/.ssh");
        asked.dock_width = 500;
        let merged = from_page(&cur, asked);
        assert_eq!(merged.default_cwd, cur.default_cwd);
        assert_eq!(merged.dock_width, 500);
    }

    #[test]
    fn clamp_width_limits() {
        assert_eq!(clamp_width(200, 1920), 320);
        assert_eq!(clamp_width(2000, 1920), 960);
        assert_eq!(clamp_width(500, 1920), 500);
    }

    #[test]
    fn load_missing_or_corrupt_file_gives_default() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load(d.path()), AppConfig::default());
        std::fs::write(d.path().join("config.json"), "{oops").unwrap();
        assert_eq!(load(d.path()), AppConfig::default());
    }

    #[test]
    fn save_then_load_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let mut c = AppConfig::default();
        c.dock_width = 500;
        c.language = Language::En;
        save(d.path(), &c).unwrap();
        assert_eq!(load(d.path()), c);
    }
}
