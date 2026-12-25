//! App configuration: stored as config.json in the app config dir.
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const WIDTH_MIN: u32 = 320;
pub const WIDTH_DEFAULT: u32 = 420;
/// The collapsed dock: a thin vertical rail, narrower than any width the user can choose.
pub const RAIL_WIDTH: u32 = 52;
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

/// Whether a model and thinking level from the page are fit to be stored: short, without control characters.
pub fn choice_is_sane(model: &str, effort: Option<&str>) -> bool {
    let ok = |s: &str, max: usize| !s.is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control);
    ok(model, 200) && effort.is_none_or(|e| ok(e, 64))
}

/// What an agent may do without asking (Settings → Provider, per agent). Full access is what
/// Edgemate always did, and stays the default.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Every action the CLI would ask about waits for the user.
    Ask,
    /// File edits go ahead; other actions wait for the user.
    AcceptEdits,
    /// The CLI's own automatic review decides; what it refers comes to the user.
    ApproveForMe,
    #[default]
    Full,
}

/// The modes an agent's CLI supports (agy has no edit-only or automatic-review mode).
pub fn modes_for(agent: AgentKind) -> &'static [PermissionMode] {
    use PermissionMode::*;
    match agent {
        AgentKind::Agy => &[Ask, Full],
        AgentKind::Claude | AgentKind::Codex => &[Ask, AcceptEdits, ApproveForMe, Full],
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Permissions {
    pub claude: PermissionMode,
    pub codex: PermissionMode,
    pub agy: PermissionMode,
}

impl Permissions {
    pub fn of(&self, agent: AgentKind) -> PermissionMode {
        match agent {
            AgentKind::Claude => self.claude,
            AgentKind::Codex => self.codex,
            AgentKind::Agy => self.agy,
        }
    }
    /// Set `agent`'s mode; false (nothing changed) when its CLI does not support it.
    pub fn set(&mut self, agent: AgentKind, mode: PermissionMode) -> bool {
        if !modes_for(agent).contains(&mode) {
            return false;
        }
        match agent {
            AgentKind::Claude => self.claude = mode,
            AgentKind::Codex => self.codex = mode,
            AgentKind::Agy => self.agy = mode,
        }
        true
    }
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
    pub hotkey_new_chat: String,
    pub hotkey_model: String,
    /// 0..=100; 100 is the clearest glass, 0 is solid.
    pub glass_opacity: u8,
    pub show_quota: bool,
    pub autostart: bool,
    /// Each agent's permission mode; a config written before it existed loads as Full access.
    pub permissions: Permissions,
    /// Look for a newer Edgemate release on GitHub at start and once a day.
    pub auto_update_check: bool,
    /// Tell the user on the desktop when an answer ends, or a request waits, in a chat they are not looking at.
    pub notifications: bool,
    /// macOS: move other windows out of the dock's strip while it shows (needs Accessibility).
    pub mac_push_windows: bool,
}

/// Default keyboard shortcuts for an operating system.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct DefaultHotkeys {
    pub toggle: String,
    pub new_chat: String,
    pub model: String,
}

pub fn default_hotkeys(os: crate::platform::Os) -> DefaultHotkeys {
    match os {
        crate::platform::Os::MacOs => DefaultHotkeys {
            toggle: "Ctrl+Alt+A".into(),
            new_chat: "Cmd+N".into(),
            model: "Cmd+Shift+M".into(),
        },
        crate::platform::Os::Linux | crate::platform::Os::Windows => DefaultHotkeys {
            toggle: "Ctrl+Alt+A".into(),
            new_chat: "Ctrl+N".into(),
            model: "Ctrl+Shift+M".into(),
        },
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let hk = default_hotkeys(crate::platform::Os::current());
        Self {
            // Super is taken by the Cinnamon menu on Linux; Ctrl+Alt+A works everywhere.
            hotkey_toggle: hk.toggle,
            dock_width: WIDTH_DEFAULT,
            language: Language::System,
            default_agent: AgentKind::Agy,
            default_cwd: home.join(".edgemate").join("work"),
            last_agent: AgentKind::Agy,
            choices: Default::default(),
            hotkey_new_chat: hk.new_chat,
            hotkey_model: hk.model,
            glass_opacity: 70,
            show_quota: true,
            autostart: false,
            permissions: Permissions::default(),
            auto_update_check: true,
            notifications: true,
            mac_push_windows: true,
        }
    }
}

/// The part of the settings the page may write directly. Every other field changes only through
/// its own checked command (the default folder is the root Edgemate trusts for searches and agents).
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ConfigPatch {
    pub language: Option<Language>,
    pub default_agent: Option<AgentKind>,
    pub glass_opacity: Option<u8>,
    pub show_quota: Option<bool>,
    pub auto_update_check: Option<bool>,
    pub notifications: Option<bool>,
    pub mac_push_windows: Option<bool>,
}

/// `current` with the patch applied; everything the patch does not name is kept.
pub fn apply_patch(current: &AppConfig, p: ConfigPatch) -> AppConfig {
    let mut c = current.clone();
    if let Some(v) = p.language { c.language = v; }
    if let Some(v) = p.default_agent { c.default_agent = v; }
    if let Some(v) = p.glass_opacity { c.glass_opacity = v.min(100); }
    if let Some(v) = p.show_quota { c.show_quota = v; }
    if let Some(v) = p.auto_update_check { c.auto_update_check = v; }
    if let Some(v) = p.notifications { c.notifications = v; }
    if let Some(v) = p.mac_push_windows { c.mac_push_windows = v; }
    c
}

/// What the user may choose for the dock width, in logical px.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockBounds {
    pub min_width: u32,
    pub max_width: u32,
}

/// Width limits for a screen `screen_logical_w` logical px wide: at least 320, at most half of it.
pub fn dock_bounds_for(screen_logical_w: u32) -> DockBounds {
    DockBounds { min_width: WIDTH_MIN, max_width: (screen_logical_w / 2).max(WIDTH_MIN) }
}

/// Clamp a dock width to the limits for the screen. Both are logical px (divide a monitor's
/// physical width by its scale first).
pub fn clamp_width(w: u32, screen_logical_w: u32) -> u32 {
    let b = dock_bounds_for(screen_logical_w);
    w.clamp(b.min_width, b.max_width)
}

/// Load config; a missing or unreadable file gives the defaults.
pub fn load(dir: &Path) -> AppConfig {
    std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// One writer at a time for the files Edgemate keeps in its config dir.
static DISK: Mutex<()> = Mutex::new(());

/// Write `bytes` to `path` through a temp file in the same folder, so a crash never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _g = DISK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // A fresh, unpredictable temp name opened with create_new and no symlink following, so a
    // file or link left in the folder is never written through.
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", uuid::Uuid::new_v4().simple()));
    let tmp = PathBuf::from(tmp);
    let r = (|| {
        let mut f = crate::private_dir::create_new(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    } else {
        // A crash between create and rename leaves a temp file: those over an hour old go.
        for old in temp_leftovers(path) {
            let stale = std::fs::symlink_metadata(&old).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 3600);
            if stale {
                let _ = std::fs::remove_file(old);
            }
        }
    }
    r
}

/// The temp files `write_atomic` makes for `path` (`<name>.<32 hex>.tmp`) that are still there.
pub fn temp_leftovers(path: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return vec![] };
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten()
        .filter(|e| {
            let n = e.file_name();
            let Some(n) = n.to_str() else { return false };
            n.strip_prefix(name)
                .and_then(|r| r.strip_prefix('.'))
                .and_then(|r| r.strip_suffix(".tmp"))
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                && e.file_type().is_ok_and(|t| t.is_file())
        })
        .map(|e| e.path())
        .collect()
}

pub fn save(dir: &Path, cfg: &AppConfig) -> io::Result<()> {
    let json = serde_json::to_string_pretty(cfg).map_err(io::Error::other)?;
    write_atomic(&dir.join(FILE), json.as_bytes())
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
    fn new_fields_have_defaults_and_old_files_load() {
        let d = tempfile::tempdir().unwrap();
        let plan3 = r#"{"hotkey_toggle":"Ctrl+Alt+A","dock_width":420,"language":"vi","default_agent":"agy","default_cwd":"/tmp/w","last_agent":"codex","choices":{}}"#;
        std::fs::write(d.path().join("config.json"), plan3).unwrap();
        let c = load(d.path());
        let def = default_hotkeys(crate::platform::Os::current());
        assert_eq!(c.hotkey_new_chat, def.new_chat);
        assert_eq!(c.hotkey_model, def.model);
        assert_eq!(c.glass_opacity, 70);
        assert!(c.show_quota);
        assert!(!c.autostart);
        assert_eq!(c.last_agent, AgentKind::Codex);
    }

    #[test]
    fn patch_changes_only_page_fields() {
        let mut cur = AppConfig::default();
        cur.last_agent = AgentKind::Claude;
        cur.dock_width = 500;
        cur.autostart = true;
        cur.hotkey_new_chat = "Ctrl+K".into();
        cur.choices.insert(AgentKind::Codex, Choice { model: "m".into(), effort: None });
        let p = ConfigPatch { language: Some(Language::En), default_agent: Some(AgentKind::Codex), glass_opacity: Some(40), show_quota: Some(false), ..Default::default() };
        let n = apply_patch(&cur, p);
        assert_eq!(n.language, Language::En);
        assert_eq!(n.default_agent, AgentKind::Codex);
        assert_eq!(n.glass_opacity, 40);
        assert!(!n.show_quota);
        let expect = AppConfig { language: Language::En, default_agent: AgentKind::Codex, glass_opacity: 40, show_quota: false, ..cur.clone() };
        assert_eq!(n, expect);
        assert_eq!(n.default_cwd, cur.default_cwd);
        assert_eq!(n.dock_width, 500);
        assert_eq!(n.last_agent, AgentKind::Claude);
        assert_eq!(n.choices, cur.choices);
    }

    #[test]
    fn old_config_without_the_update_switch_loads_it_on() {
        let c: AppConfig = serde_json::from_str(r#"{"show_quota":false}"#).unwrap();
        assert!(c.auto_update_check);
        assert!(!c.show_quota);
    }

    #[test]
    fn notifications_are_on_until_the_user_turns_them_off() {
        let old: AppConfig = serde_json::from_str(r#"{"show_quota":false}"#).unwrap();
        assert!(old.notifications, "a config written before the setting");
        let n = apply_patch(&old, ConfigPatch { notifications: Some(false), ..Default::default() });
        assert_eq!(AppConfig { notifications: true, ..n }, old);
    }

    #[test]
    fn patch_sets_the_update_switch() {
        let cur = AppConfig::default();
        let n = apply_patch(&cur, ConfigPatch { auto_update_check: Some(false), ..Default::default() });
        assert!(!n.auto_update_check);
        assert_eq!(AppConfig { auto_update_check: true, ..n }, cur);
    }

    #[test]
    fn old_config_without_the_push_switch_loads_it_on() {
        let c: AppConfig = serde_json::from_str(r#"{"show_quota":false}"#).unwrap();
        assert!(c.mac_push_windows);
    }

    #[test]
    fn patch_sets_the_push_switch() {
        let cur = AppConfig::default();
        let n = apply_patch(&cur, ConfigPatch { mac_push_windows: Some(false), ..Default::default() });
        assert!(!n.mac_push_windows);
        assert_eq!(AppConfig { mac_push_windows: true, ..n }, cur);
    }

    #[test]
    fn empty_patch_changes_nothing() {
        let cur = AppConfig::default();
        assert_eq!(apply_patch(&cur, ConfigPatch::default()), cur);
    }

    #[test]
    fn patch_clamps_glass_opacity() {
        let n = apply_patch(&AppConfig::default(), ConfigPatch { glass_opacity: Some(250), ..Default::default() });
        assert_eq!(n.glass_opacity, 100);
    }

    #[test]
    fn an_old_temp_leftover_is_removed_on_the_next_write() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("config.json");
        let old = d.path().join(format!("config.json.{}.tmp", "a".repeat(32)));
        let fresh = d.path().join(format!("config.json.{}.tmp", "b".repeat(32)));
        std::fs::write(&old, b"x").unwrap();
        std::fs::write(&fresh, b"x").unwrap();
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(hour_ago).unwrap();
        write_atomic(&target, b"{}").unwrap();
        assert!(!old.exists());
        assert!(fresh.exists(), "a recent one may belong to a write in progress");
    }

    #[test]
    fn save_is_atomic() {
        let d = tempfile::tempdir().unwrap();
        save(d.path(), &AppConfig::default()).unwrap();
        assert!(temp_leftovers(&d.path().join("config.json")).is_empty());
        assert_eq!(load(d.path()), AppConfig::default());
        // A directory squatting on the target makes the rename fail; the temp file must not stay.
        let d2 = tempfile::tempdir().unwrap();
        std::fs::create_dir(d2.path().join("config.json")).unwrap();
        assert!(save(d2.path(), &AppConfig::default()).is_err());
        assert!(temp_leftovers(&d2.path().join("config.json")).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn save_failure_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = save(d.path(), &AppConfig::default());
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        if std::fs::write(d.path().join("probe"), b"").is_ok() {
            return; // running as a user who ignores permissions (root): nothing to assert
        }
        assert!(r.is_err());
    }

    #[test]
    fn the_normal_clamp_never_allows_the_rail_width() {
        // A drag or a saved width of 52 would squeeze the expanded dock for good.
        assert_eq!(clamp_width(RAIL_WIDTH, 1920), 320);
        assert_eq!(clamp_width(RAIL_WIDTH, 800), 320);
    }

    #[test]
    fn permission_modes_default_to_full_and_old_configs_load() {
        let c: AppConfig = serde_json::from_str(r#"{"dock_width": 420}"#).unwrap();
        assert_eq!(c.permissions, Permissions { claude: PermissionMode::Full, codex: PermissionMode::Full, agy: PermissionMode::Full });
        assert_eq!(c.permissions.of(AgentKind::Codex), PermissionMode::Full);
        let j = serde_json::to_value(PermissionMode::ApproveForMe).unwrap();
        assert_eq!(j, serde_json::json!("approve_for_me"));
    }

    #[test]
    fn each_agent_offers_only_what_its_cli_supports() {
        use PermissionMode::*;
        assert_eq!(modes_for(AgentKind::Claude), &[Ask, AcceptEdits, ApproveForMe, Full]);
        assert_eq!(modes_for(AgentKind::Codex), &[Ask, AcceptEdits, ApproveForMe, Full]);
        assert_eq!(modes_for(AgentKind::Agy), &[Ask, Full]);
        let mut p = Permissions::default();
        assert!(p.set(AgentKind::Claude, AcceptEdits));
        assert_eq!(p.claude, AcceptEdits);
        assert!(!p.set(AgentKind::Agy, AcceptEdits), "agy has no Accept edits");
        assert_eq!(p.agy, Full);
    }

    #[test]
    fn clamp_width_limits() {
        assert_eq!(clamp_width(200, 1920), 320);
        assert_eq!(clamp_width(2000, 1920), 960);
        assert_eq!(clamp_width(500, 1920), 500);
    }

    #[test]
    fn dock_bounds_for_1920_is_320_to_960() {
        assert_eq!(dock_bounds_for(1920), DockBounds { min_width: 320, max_width: 960 });
    }

    #[test]
    fn macos_defaults_use_cmd() {
        use crate::platform::Os;
        let d = default_hotkeys(Os::MacOs);
        assert_eq!(d.new_chat, "Cmd+N");
        assert_eq!(d.model, "Cmd+Shift+M");
    }

    #[test]
    fn windows_and_linux_defaults_keep_ctrl() {
        use crate::platform::Os;
        for os in [Os::Windows, Os::Linux] {
            let d = default_hotkeys(os);
            assert_eq!(d.new_chat, "Ctrl+N");
            assert_eq!(d.model, "Ctrl+Shift+M");
        }
    }

    #[test]
    fn toggle_default_is_ctrl_alt_a_everywhere() {
        use crate::platform::Os;
        for os in [Os::Linux, Os::Windows, Os::MacOs] {
            assert_eq!(default_hotkeys(os).toggle, "Ctrl+Alt+A");
        }
    }

    #[test]
    fn dock_bounds_for_tiny_screen_never_below_min() {
        assert_eq!(dock_bounds_for(500), DockBounds { min_width: 320, max_width: 320 });
        assert_eq!(dock_bounds_for(0), DockBounds { min_width: 320, max_width: 320 });
    }

    #[test]
    fn clamp_width_is_logical_on_hidpi() {
        // A 3840 px monitor at scale 2 is 1920 logical px: the limit is 960 logical, not 1920.
        let screen_logical = (3840.0_f64 / 2.0).round() as u32;
        assert_eq!(clamp_width(2000, screen_logical), 960);
        assert_eq!(clamp_width(100, screen_logical), 320);
    }

    #[test]
    fn a_choice_from_the_page_is_bounded() {
        assert!(choice_is_sane("gpt-5", Some("high")));
        assert!(choice_is_sane("gemini-4-neon", None));
        assert!(!choice_is_sane("", None));
        assert!(!choice_is_sane(&"m".repeat(201), None));
        assert!(!choice_is_sane("ok", Some(&"e".repeat(65))));
        assert!(!choice_is_sane("bad\nmodel", None));
        assert!(!choice_is_sane("ok", Some("")));
    }

    #[test]
    fn corrupt_config_gives_default() {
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
