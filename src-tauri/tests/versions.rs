//! Version and toolchain floor checks that read the manifests directly.

use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Value of `key = "..."` inside the `[package]` table of Cargo.toml.
fn package_field(toml: &str, key: &str) -> Option<String> {
    let mut in_package = false;
    for line in toml.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_package = t == "[package]";
            continue;
        }
        if in_package {
            if let Some((k, v)) = t.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    None
}

fn json_version(text: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(text).expect("valid json");
    v["version"].as_str().expect("version string").to_string()
}

#[test]
fn rust_version_is_1_88_or_newer() {
    let toml = read("Cargo.toml");
    let v = package_field(&toml, "rust-version").expect("rust-version is set in [package]");
    let mut parts = v.split('.').map(|p| p.parse::<u32>().expect("numeric part"));
    let major = parts.next().unwrap();
    let minor = parts.next().unwrap_or(0);
    assert!((major, minor) >= (1, 88), "rust-version {v} is below 1.88");
}

#[test]
fn package_versions_match() {
    let cargo = package_field(&read("Cargo.toml"), "version").expect("cargo version");
    let tauri = json_version(&read("tauri.conf.json"));
    let npm = json_version(&read("../package.json"));
    assert_eq!(cargo, tauri, "Cargo.toml vs tauri.conf.json");
    assert_eq!(cargo, npm, "Cargo.toml vs package.json");
}
