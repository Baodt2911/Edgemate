use serde_json::Value;
use std::path::Path;

fn read_json(name: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", p.display()))
}

#[test]
fn os_window_equals_base_plus_transparent() {
    let base = read_json("tauri.conf.json");
    let mut expected = base["app"]["windows"][0].as_object().expect("base window").clone();
    expected.insert("transparent".into(), Value::Bool(true));

    for file in ["tauri.windows.conf.json", "tauri.macos.conf.json"] {
        let conf = read_json(file);
        let arr = conf["app"]["windows"].as_array().unwrap_or_else(|| panic!("{file}: app.windows array"));
        assert_eq!(arr.len(), 1, "{file}");
        let win = arr[0].as_object().expect("window object");
        assert_eq!(win, &expected, "{file}: windows[0] drifted from base + transparent");
        assert_eq!(win.get("label").and_then(Value::as_str), Some("dock"), "{file}");
        assert_eq!(win.get("skipTaskbar").and_then(Value::as_bool), Some(true), "{file}");
        assert_eq!(win.get("alwaysOnTop").and_then(Value::as_bool), Some(true), "{file}");
        assert_eq!(win.get("decorations").and_then(Value::as_bool), Some(false), "{file}");
        assert_eq!(win.get("visible").and_then(Value::as_bool), Some(false), "{file}");
    }
}

#[test]
fn base_window_is_not_transparent() {
    let base = read_json("tauri.conf.json");
    let win = base["app"]["windows"][0].as_object().expect("base window");
    assert_ne!(win.get("transparent").and_then(Value::as_bool), Some(true));
}

#[test]
fn bundle_targets_per_os() {
    let targets = |file: &str| {
        let conf = read_json(file);
        let t = &conf["bundle"]["targets"];
        assert_ne!(t.as_str(), Some("all"), "{file} must not use targets: \"all\"");
        t.as_array()
            .unwrap_or_else(|| panic!("{file}: bundle.targets must be an array"))
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(targets("tauri.conf.json"), vec!["deb", "appimage"]);
    assert_eq!(targets("tauri.windows.conf.json"), vec!["msi", "nsis"]);
    assert_eq!(targets("tauri.macos.conf.json"), vec!["dmg"]);
}

#[test]
fn macos_signs_ad_hoc_and_matches_cargo_features() {
    let mac = read_json("tauri.macos.conf.json");
    assert_eq!(mac["bundle"]["macOS"]["signingIdentity"].as_str(), Some("-"));
    // tauri-build 2.8 enforces exact feature parity across Cargo.toml and config;
    // tauri 2.13 always enables macOS private APIs natively, so macOSPrivateApi must not be set
    // unless Cargo.toml enables `macos-private-api`.
    let cargo = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let has_feature = cargo.contains("macos-private-api");
    let has_config = mac["app"].get("macOSPrivateApi").and_then(Value::as_bool) == Some(true);
    assert_eq!(has_config, has_feature, "macOSPrivateApi in tauri.macos.conf.json must match Cargo.toml features");
}

#[test]
fn windows_file_has_no_macos_keys() {
    let win = read_json("tauri.windows.conf.json");
    assert!(win["app"].get("macOSPrivateApi").is_none());
    assert!(win["bundle"].get("macOS").is_none());
}
