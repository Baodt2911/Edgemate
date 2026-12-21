//! Linux: does a compositor blur what is behind the dock? Then the window stays transparent and
//! the glass is native, so it shows the real desktop (a live wallpaper included).
use serde_json::Value;

/// `EDGEMATE_GLASS=native` forces the native glass, `image` the wallpaper copy.
pub fn forced(v: Option<&str>) -> Option<bool> {
    match v.map(str::trim) {
        Some("native") => Some(true),
        Some("image") => Some(false),
        _ => None,
    }
}

/// KWin blurs a window that asks for it (`_KDE_NET_WM_BLUR_BEHIND_REGION`).
pub fn is_kde(desktop: &str) -> bool {
    desktop.split(':').any(|d| d.trim().eq_ignore_ascii_case("KDE"))
}

/// Blur Cinnamon blurs a window when the extension is on, its window effects are on and an
/// enabled row of its window list names Edgemate. A row holds a desktop file id or a WM_CLASS; the
/// dock is a DOCK window that Cinnamon does not map to `Edgemate.desktop`, so `Edgemate` is what matches.
pub fn blur_cinnamon_covers(enabled_extensions: &str, settings: &str) -> bool {
    if !enabled_extensions.contains("'BlurCinnamon@klangman'") {
        return false;
    }
    let Ok(v) = serde_json::from_str::<Value>(settings) else { return false };
    if v["enable-window-effects"]["value"] != Value::Bool(true) {
        return false;
    }
    v["windows-inclusion-list"]["value"].as_array().is_some_and(|rows| {
        rows.iter().any(|r| {
            r["enabled"] == Value::Bool(true)
                && r["application"].as_str().is_some_and(|a| a.to_ascii_lowercase().starts_with("edgemate"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: &str = "['BlurCinnamon@klangman']";

    fn settings(effects: bool, rows: &str) -> String {
        format!(r#"{{"enable-window-effects":{{"value":{effects}}},"windows-inclusion-list":{{"value":{rows}}}}}"#)
    }

    #[test]
    fn the_environment_can_force_either_glass() {
        assert_eq!(forced(Some("native")), Some(true));
        assert_eq!(forced(Some(" image ")), Some(false));
        assert_eq!(forced(Some("blur")), None);
        assert_eq!(forced(None), None);
    }

    #[test]
    fn kde_is_found_in_a_desktop_list() {
        assert!(is_kde("KDE"));
        assert!(is_kde("ubuntu:KDE"));
        assert!(!is_kde("X-Cinnamon"));
        assert!(!is_kde(""));
    }

    #[test]
    fn blur_cinnamon_counts_only_with_window_effects_and_an_enabled_edgemate_row() {
        let row = r#"[{"enabled":true,"application":"Edgemate"}]"#;
        assert!(blur_cinnamon_covers(ON, &settings(true, row)));
        let desktop = r#"[{"enabled":true,"application":"Edgemate.desktop"}]"#;
        assert!(blur_cinnamon_covers(ON, &settings(true, desktop)));
        assert!(!blur_cinnamon_covers("['other@x']", &settings(true, row)), "extension off");
        assert!(!blur_cinnamon_covers(ON, &settings(false, row)), "window effects off");
        let off = r#"[{"enabled":false,"application":"Edgemate.desktop"}]"#;
        assert!(!blur_cinnamon_covers(ON, &settings(true, off)), "row disabled");
        let other = r#"[{"enabled":true,"application":"Alacritty.desktop"}]"#;
        assert!(!blur_cinnamon_covers(ON, &settings(true, other)), "another app");
        assert!(!blur_cinnamon_covers(ON, "not json"));
    }
}
