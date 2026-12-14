//! `@` file suggestions: a gitignore-aware search of the working folder.
use serde::Serialize;
use std::path::Path;

/// Entries looked at, at most (keeps a search in a huge folder fast).
const MAX_ENTRIES: usize = 5_000;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    /// Relative to the searched folder, with `/` separators.
    pub path: String,
    pub dir: bool,
}

fn subsequence(hay: &str, q: &str) -> bool {
    let mut it = q.chars().peekable();
    for c in hay.chars() {
        if it.peek() == Some(&c) {
            it.next();
        }
    }
    it.peek().is_none()
}

/// Lower is better: basename prefix, basename contains, path contains, letters in order.
fn score(rel: &str, q: &str) -> Option<u8> {
    let rel = rel.to_lowercase();
    let name = rel.rsplit('/').next().unwrap_or(&rel);
    if q.is_empty() || name.starts_with(q) {
        Some(0)
    } else if name.contains(q) {
        Some(1)
    } else if rel.contains(q) {
        Some(2)
    } else if subsequence(&rel, q) {
        Some(3)
    } else {
        None
    }
}

/// Files and folders under `root` matching `query` (skips hidden and gitignored entries).
pub fn search(root: &Path, query: &str, limit: usize) -> Vec<FileHit> {
    let q = query.to_lowercase();
    let mut hits: Vec<(u8, FileHit)> = vec![];
    let walk = ignore::WalkBuilder::new(root).hidden(true).git_ignore(true).require_git(false).parents(true).follow_links(false).build();
    for entry in walk.filter_map(Result::ok).filter(|e| e.depth() > 0).take(MAX_ENTRIES) {
        // Links can lead outside the folder; hidden entries stay hidden even if an ignore file
        // whitelists them.
        if entry.path_is_symlink() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else { continue };
        if rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
            continue;
        }
        let rel = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        if let Some(s) = score(&rel, &q) {
            hits.push((s, FileHit { path: rel, dir: entry.file_type().is_some_and(|t| t.is_dir()) }));
        }
    }
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.path.len().cmp(&b.1.path.len())).then(a.1.path.cmp(&b.1.path)));
    hits.into_iter().take(limit).map(|(_, h)| h).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree(files: &[&str]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for f in files {
            let p = d.path().join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        d
    }

    fn paths(h: &[FileHit]) -> Vec<&str> {
        h.iter().map(|x| x.path.as_str()).collect()
    }

    #[test]
    fn finds_by_basename_prefix_first() {
        let d = tree(&["x/d_o_c_k.md", "a/undock.txt", "docs/mockups/dock.html", "src/dock.rs"]);
        let h = search(d.path(), "dock", 20);
        let p = paths(&h);
        assert_eq!(&p[..2], ["src/dock.rs", "docs/mockups/dock.html"]);
        assert!(p.iter().position(|x| *x == "a/undock.txt") < p.iter().position(|x| *x == "x/d_o_c_k.md"));
    }

    #[test]
    fn respects_gitignore() {
        let d = tree(&["build/out.txt", "keep/out.md"]);
        fs::write(d.path().join(".gitignore"), "build/\n").unwrap();
        let p: Vec<String> = search(d.path(), "out", 20).into_iter().map(|h| h.path).collect();
        assert_eq!(p, ["keep/out.md"]);
    }

    #[test]
    fn skips_hidden() {
        let d = tree(&[".secret/x.txt", "x.md"]);
        let p: Vec<String> = search(d.path(), "x", 20).into_iter().map(|h| h.path).collect();
        assert_eq!(p, ["x.md"]);
    }

    #[test]
    fn caps_results_at_20() {
        let names: Vec<String> = (0..30).map(|i| format!("f{i}.txt")).collect();
        let d = tree(&names.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(search(d.path(), "f", 20).len(), 20);
    }

    #[test]
    fn folders_are_marked() {
        let d = tree(&["src/a.rs"]);
        let h = search(d.path(), "src", 20);
        assert_eq!((h[0].path.as_str(), h[0].dir), ("src", true));
    }

    #[test]
    fn nested_project_honours_parent_gitignore() {
        let d = tree(&["app/build/out.txt", "app/src/out.rs"]);
        fs::write(d.path().join(".gitignore"), "build/\n").unwrap();
        let p: Vec<String> = search(&d.path().join("app"), "out", 20).into_iter().map(|h| h.path).collect();
        assert_eq!(p, ["src/out.rs"]);
    }

    #[test]
    fn a_whitelisted_hidden_folder_stays_hidden() {
        let d = tree(&[".hidden/x.txt", "x.md"]);
        fs::write(d.path().join(".gitignore"), "!.hidden/\n").unwrap();
        let p: Vec<String> = search(d.path(), "x", 20).into_iter().map(|h| h.path).collect();
        assert_eq!(p, ["x.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_suggested() {
        let d = tree(&["real/x.md"]);
        std::os::unix::fs::symlink("/etc", d.path().join("etc-link")).unwrap();
        std::os::unix::fs::symlink(d.path().join("real/x.md"), d.path().join("x-link.md")).unwrap();
        let p: Vec<String> = search(d.path(), "", 50).into_iter().map(|h| h.path).collect();
        assert!(!p.iter().any(|x| x.contains("link")), "{p:?}");
    }

    #[test]
    fn missing_folder_gives_nothing() {
        assert!(search(std::path::Path::new("/no/such/dir/edgemate"), "a", 20).is_empty());
    }
}
