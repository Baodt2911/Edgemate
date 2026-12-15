use std::path::Path;

fn repo_file(rel: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

fn h2_count(md: &str) -> usize {
    md.lines().filter(|l| l.starts_with("## ")).count()
}

#[test]
fn license_is_mit() {
    let text = repo_file("LICENSE");
    assert!(text.starts_with("MIT License"), "LICENSE must begin with MIT License");
    assert!(text.contains("Permission is hereby granted"), "LICENSE missing MIT grant text");
}

#[test]
fn readme_has_the_required_sections() {
    let en = repo_file("README.md");
    for heading in [
        "## What it is",
        "## Requirements",
        "## Install",
        "## Shortcuts",
        "## Wayland and `--toggle`",
        "## Limits",
        "## Privacy",
        "## Agent permissions",
        "## Build from source",
        "## License",
    ] {
        assert!(en.contains(heading), "README.md missing section {heading}");
    }
}

#[test]
fn vietnamese_readme_has_the_same_number_of_sections() {
    let en = repo_file("README.md");
    let vi = repo_file("README.vi.md");
    assert_eq!(h2_count(&vi), h2_count(&en), "README.vi.md and README.md section counts differ");
    assert!(h2_count(&en) >= 10);
}

#[test]
fn readme_lists_the_six_packages_and_checksums() {
    let en = repo_file("README.md");
    for needle in [".deb", ".AppImage", ".msi", ".exe", ".dmg", "Apple Silicon", "Intel", "SHA256SUMS.txt"] {
        assert!(en.contains(needle), "README.md missing {needle}");
    }
    assert!(en.matches(".dmg").count() >= 2, "README.md should list both .dmg architectures");
}

#[test]
fn readme_has_the_unsigned_macos_instructions() {
    let en = repo_file("README.md");
    assert!(en.contains("Open Anyway"), "missing Open Anyway");
    assert!(en.contains("xattr -dr com.apple.quarantine"), "missing narrow xattr command");
    assert!(!en.contains("xattr -cr"), "must not recommend xattr -cr");
    assert!(en.contains("Sequoia") || en.contains("macOS 15"), "missing macOS 15 / Sequoia note");
}

#[test]
fn readme_names_every_default_hotkey() {
    let en = repo_file("README.md");
    for key in ["Ctrl+Alt+A", "Ctrl+Option+A", "Cmd+N", "Cmd+Shift+M", "Ctrl+N", "Ctrl+Shift+M"] {
        assert!(en.contains(key), "README.md missing hotkey {key}");
    }
}

#[test]
fn readme_states_the_agent_switch_privacy_rule() {
    let en = repo_file("README.md");
    assert!(en.contains("2,000"), "README.md must state the 2,000-character command output handoff rule");
}

#[test]
fn checklist_covers_the_spec_acceptance_list() {
    let cl = repo_file("docs/testing/hardware-checklist.md");
    for needle in ["Task Manager", "kill -9", "Cmd+Q", "agy", "Acrylic", "Open Anyway", "SmartScreen", "Space"] {
        assert!(cl.contains(needle), "hardware checklist missing {needle}");
    }
    assert!(cl.contains("Explorer") || cl.contains("explorer.exe"), "hardware checklist missing Explorer");
}

fn files_under(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        out.push(path.clone());
        if path.is_dir() {
            files_under(&path, out);
        }
    }
}

#[test]
fn docs_follow_the_documented_structure() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    // Plans and specs of the superpowers workflow are local only: they live in `.superpowers/`.
    assert!(!root.join("docs/superpowers").exists(), "plans and specs belong in .superpowers/, not in docs/");
    let ignore = repo_file(".gitignore");
    assert!(ignore.lines().any(|l| l.trim() == ".superpowers/"), ".gitignore must keep .superpowers/ out of git");
    // docs/README.md defines the structure.
    let index = repo_file("docs/README.md");
    for part in ["docs/testing/", "docs/design/", ".superpowers/plans/", ".superpowers/specs/", "kebab-case", ".vi.md"] {
        assert!(index.contains(part), "docs/README.md must define {part}");
    }
    // Names: lower-case kebab-case, an optional `.vi` language mark, nothing else.
    let mut all = Vec::new();
    files_under(&root.join("docs"), &mut all);
    for path in all {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name == "README.md" {
            continue;
        }
        let stem = if path.is_dir() { name.clone() } else { name.split('.').next().unwrap().to_string() };
        let ok = !stem.is_empty() && stem.split('-').all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
        assert!(ok, "docs name must be kebab-case: {}", path.display());
    }
}

#[test]
fn product_spec_is_tracked_and_follows_its_format() {
    // The project's own spec is a tracked document in docs/spec/, separate from the local superpowers specs.
    let index = repo_file("docs/spec/README.md");
    for part in ["PHẢI", "KHÔNG ĐƯỢC", "Xác minh", "Trạng thái", "AREA-N"] {
        assert!(index.contains(part), "docs/spec/README.md must define {part}");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut ids = std::collections::HashSet::new();
    let mut files = 0;
    for entry in std::fs::read_dir(root.join("docs/spec")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name == "README.md" || !name.ends_with(".vi.md") {
            continue;
        }
        files += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        let area = name.trim_end_matches(".vi.md").to_uppercase();
        let mut count = 0;
        for line in text.lines().filter(|l| l.starts_with("| ") && !l.starts_with("| ID") && !l.starts_with("|--")) {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            let id = cells[1];
            assert!(id.starts_with(&format!("{area}-")), "{name}: id {id} must start with {area}-");
            assert!(id[area.len() + 1..].chars().all(|c| c.is_ascii_digit()), "{name}: bad id {id}");
            assert!(ids.insert(id.to_string()), "duplicate requirement id {id}");
            assert!(cells.len() >= 6, "{name}: {id} needs ID | requirement | status | verification");
            assert!(["Đạt", "Chưa chạy", "Chưa làm"].contains(&cells[3]), "{name}: {id} has unknown status {}", cells[3]);
            assert!(!cells[4].is_empty(), "{name}: {id} has no verification");
            count += 1;
        }
        assert!(count > 0, "{name} has no requirements");
    }
    assert!(files >= 5, "expected one spec file per area");
}
