//! Linux: does a compositor blur what is behind the dock? Then the window stays transparent and
//! the glass is native, so it shows the real desktop (a live wallpaper included).
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

/// What `probe_cinnamon` found, read on the main thread by `glass()` (the probe spawns `gsettings`
/// and reads a file, so it runs on a blocking thread first).
static CINNAMON: AtomicBool = AtomicBool::new(false);

/// `EDGEMATE_GLASS=native` forces the native glass, `image` the wallpaper copy.
pub fn forced(v: Option<&str>) -> Option<bool> {
    match v.map(str::trim) {
        Some("native") => Some(true),
        Some("image") => Some(false),
        _ => None,
    }
}

fn desktop_has(desktop: &str, name: &str) -> bool {
    desktop.split(':').any(|d| d.trim().eq_ignore_ascii_case(name))
}

/// KWin may blur a window that asks for it (`_KDE_NET_WM_BLUR_BEHIND_REGION`, X11 only).
pub fn is_kde(desktop: &str) -> bool {
    desktop_has(desktop, "KDE")
}

/// Blur Cinnamon settings are only read inside a Cinnamon session.
pub fn is_cinnamon(desktop: &str) -> bool {
    desktop_has(desktop, "X-Cinnamon") || desktop_has(desktop, "Cinnamon")
}

/// Name of the row that applies to windows no other row names.
const DEFAULT_ROW: &str = "Default window settings";
/// Blur Cinnamon background types that blur: Simple, Gaussian, its dynamic form, Monte Carlo and
/// its dynamic form, Dual Kawase and its dynamic form, Liquid Glass and its dynamic form. None (0),
/// Transparent (3) and any type it adds later do not count.
const BLURS: [i64; 9] = [1, 2, 4, 5, 6, 7, 8, 9, 10];

/// Blur Cinnamon blurs the dock the way it picks a window's row: the first row whose application
/// is the window's app id or its WM_CLASS, else the default row. Cinnamon maps the DOCK window to
/// no app id, so only `Edgemate` (the WM_CLASS) names it. The row must be enabled, window effects
/// on, and the background it gets (the row's own when Custom is set, else the generic one) a blur.
pub fn blur_cinnamon_covers(enabled_extensions: &str, settings: &str) -> bool {
    if !enabled_extensions.contains("'BlurCinnamon@klangman'") {
        return false;
    }
    let Ok(v) = serde_json::from_str::<Value>(settings) else { return false };
    if v["enable-window-effects"]["value"] != Value::Bool(true) {
        return false;
    }
    let Some(rows) = v["windows-inclusion-list"]["value"].as_array() else { return false };
    let named = |name: &str| rows.iter().find(|r| r["application"].as_str() == Some(name));
    let Some(row) = named("Edgemate").or_else(|| named(DEFAULT_ROW)) else { return false };
    if row["enabled"] != Value::Bool(true) {
        return false;
    }
    let kind = if row["override"] == Value::Bool(true) { &row["blurtype"] } else { &v["blurType"]["value"] };
    kind.as_i64().is_some_and(|k| BLURS.contains(&k))
}

/// Read Blur Cinnamon's state (blocking: spawns `gsettings`, reads its settings file) and keep it
/// for the next `glass()`. Outside Cinnamon its settings may be left over and are ignored.
pub fn probe_cinnamon() {
    let on = is_cinnamon(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()) && {
        let extensions = crate::glass::gsettings("org.cinnamon", "enabled-extensions").unwrap_or_default();
        let settings = dirs::config_dir()
            .map(|d| d.join("cinnamon/spices/BlurCinnamon@klangman/BlurCinnamon@klangman.json"))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        blur_cinnamon_covers(&extensions, &settings)
    };
    CINNAMON.store(on, Ordering::Relaxed);
}

/// What the last `probe_cinnamon` found.
pub fn cinnamon_blurs() -> bool {
    CINNAMON.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: &str = "['BlurCinnamon@klangman']";

    fn settings(effects: bool, generic: i64, rows: &str) -> String {
        format!(
            r#"{{"enable-window-effects":{{"value":{effects}}},"blurType":{{"value":{generic}}},"windows-inclusion-list":{{"value":{rows}}}}}"#
        )
    }

    fn row(app: &str, enabled: bool, custom: bool, kind: i64) -> String {
        format!(r#"{{"enabled":{enabled},"application":"{app}","override":{custom},"blurtype":{kind}}}"#)
    }

    #[test]
    fn the_environment_can_force_either_glass() {
        assert_eq!(forced(Some("native")), Some(true));
        assert_eq!(forced(Some(" image ")), Some(false));
        assert_eq!(forced(Some("blur")), None);
        assert_eq!(forced(None), None);
    }

    #[test]
    fn desktops_are_found_in_a_desktop_list() {
        assert!(is_kde("KDE"));
        assert!(is_kde("ubuntu:KDE"));
        assert!(!is_kde("X-Cinnamon"));
        assert!(is_cinnamon("X-Cinnamon"));
        assert!(!is_cinnamon("GNOME"));
        assert!(!is_cinnamon(""));
    }

    #[test]
    fn an_enabled_edgemate_row_with_a_blur_counts() {
        let rows = format!("[{}]", row("Edgemate", true, true, 8));
        assert!(blur_cinnamon_covers(ON, &settings(true, 0, &rows)));
        assert!(!blur_cinnamon_covers("['other@x']", &settings(true, 0, &rows)), "extension off");
        assert!(!blur_cinnamon_covers(ON, &settings(false, 0, &rows)), "window effects off");
        assert!(!blur_cinnamon_covers(ON, "not json"));
    }

    #[test]
    fn only_the_wm_class_names_the_dock() {
        for app in ["Edgemate.desktop", "edgemate", "Edgemate-dev"] {
            let rows = format!("[{}]", row(app, true, true, 8));
            assert!(!blur_cinnamon_covers(ON, &settings(true, 8, &rows)), "{app}");
        }
    }

    #[test]
    fn the_first_edgemate_row_decides() {
        let rows = format!("[{},{}]", row("Edgemate", false, true, 8), row("Edgemate", true, true, 8));
        assert!(!blur_cinnamon_covers(ON, &settings(true, 8, &rows)));
    }

    #[test]
    fn the_default_row_applies_only_when_no_row_names_edgemate() {
        let on = format!("[{}]", row(DEFAULT_ROW, true, true, 8));
        assert!(blur_cinnamon_covers(ON, &settings(true, 0, &on)));
        let off = format!("[{}]", row(DEFAULT_ROW, false, true, 8));
        assert!(!blur_cinnamon_covers(ON, &settings(true, 8, &off)));
        let named = format!("[{},{}]", row(DEFAULT_ROW, true, true, 8), row("Edgemate", false, true, 8));
        assert!(!blur_cinnamon_covers(ON, &settings(true, 8, &named)), "the Edgemate row wins");
    }

    #[test]
    fn the_background_must_blur() {
        for (custom, kind, generic, blurs) in [
            (true, 8, 0, true),
            (true, 2, 0, true),
            (true, 0, 8, false),
            (true, 3, 8, false),
            (false, 0, 8, true),
            (false, 8, 0, false),
            (false, 8, 3, false),
            (true, 11, 0, false),
            (true, -1, 0, false),
        ] {
            let rows = format!("[{}]", row("Edgemate", true, custom, kind));
            assert_eq!(blur_cinnamon_covers(ON, &settings(true, generic, &rows)), blurs, "custom={custom} kind={kind} generic={generic}");
        }
    }
}
