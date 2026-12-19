//! Opening a file named by an assistant's link: validated here, never by the page. The target
//! must be an existing file of an approved document type inside the chat's working folder.
use std::path::{Component, Path, PathBuf};

/// Types an answer's link may open (lower case, no dot). Opened by the system handler.
pub const APPROVED_EXTENSIONS: &[&str] = &["html", "htm", "pdf", "md", "txt", "png", "jpg", "jpeg", "svg"];

/// Error codes the page maps to a message.
pub const INVALID_PATH: &str = "invalid_path";
pub const OUTSIDE_FOLDER: &str = "outside_folder";
pub const NOT_FOUND: &str = "not_found";
pub const UNSUPPORTED_TYPE: &str = "unsupported_type";

/// `file:` URI → path text (percent-decoded). Anything else is returned unchanged.
fn decode_target(target: &str) -> Result<String, &'static str> {
    let t = target.trim();
    let Some(rest) = t.get(..5).filter(|p| p.eq_ignore_ascii_case("file:")).map(|_| &t[5..]) else {
        return Ok(t.to_string());
    };
    // `file:///C:/x` and `file:/C:/x` are local; `file://host/x` is a network share.
    let rest = if let Some(r) = rest.strip_prefix("///") {
        r
    } else if rest.starts_with("//") {
        return Err(INVALID_PATH);
    } else {
        rest.strip_prefix('/').unwrap_or(rest)
    };
    let mut bytes = Vec::with_capacity(rest.len());
    let raw = rest.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            let hex = rest.get(i + 1..i + 3).ok_or(INVALID_PATH)?;
            bytes.push(u8::from_str_radix(hex, 16).map_err(|_| INVALID_PATH)?);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(bytes).map_err(|_| INVALID_PATH)?;
    // A POSIX file URI keeps its leading slash; a drive path has none.
    let drive = s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic();
    Ok(if drive || cfg!(windows) { s } else { format!("/{s}") })
}

/// The canonical path of `target` when it may be opened; the error is a code (see above).
pub fn resolve(root: &Path, target: &str) -> Result<PathBuf, &'static str> {
    let text = decode_target(target)?;
    if text.is_empty() || text.contains('\0') {
        return Err(INVALID_PATH);
    }
    let path = PathBuf::from(&text);
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(INVALID_PATH);
    }
    let ok_type = path.extension().and_then(|e| e.to_str()).is_some_and(|e| APPROVED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
    // Symlinks and junctions are followed here, so the folder test is on the real location.
    let real = std::fs::canonicalize(&path).map_err(|_| if ok_type { NOT_FOUND } else { UNSUPPORTED_TYPE })?;
    let root = std::fs::canonicalize(root).map_err(|_| INVALID_PATH)?;
    if !real.starts_with(&root) {
        return Err(OUTSIDE_FOLDER);
    }
    // The real file decides the type too: a link named `a.txt` that leads to `a.exe` is refused.
    let real_ok = real.extension().and_then(|e| e.to_str()).is_some_and(|e| APPROVED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
    if !ok_type || !real_ok {
        return Err(UNSUPPORTED_TYPE);
    }
    if !real.is_file() {
        return Err(NOT_FOUND);
    }
    Ok(real)
}

/// Windows canonical paths carry a `\\?\` prefix the shell handlers do not all accept.
pub fn for_shell(p: &Path) -> String {
    let s = p.display().to_string();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => rest.to_string(),
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("edgemate-localfile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn allows_an_approved_file_inside_the_folder() {
        let root = tmp("ok");
        let f = root.join("Báo cáo.html");
        std::fs::write(&f, "<p>x</p>").unwrap();
        assert_eq!(resolve(&root, f.to_str().unwrap()).unwrap(), std::fs::canonicalize(&f).unwrap());
        let upper = root.join("A.PDF");
        std::fs::write(&upper, "x").unwrap();
        assert!(resolve(&root, upper.to_str().unwrap()).is_ok());
    }

    #[test]
    fn decodes_a_file_uri() {
        let root = tmp("uri");
        let f = root.join("Báo cáo.html");
        std::fs::write(&f, "x").unwrap();
        let p = std::fs::canonicalize(&f).unwrap();
        let p = for_shell(&p).replace('\\', "/");
        let enc: String = p.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/:.-_".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        let uri = if enc.starts_with('/') { format!("file://{enc}") } else { format!("file:///{enc}") };
        assert_eq!(resolve(&root, &uri).unwrap(), std::fs::canonicalize(&f).unwrap());
        assert_eq!(decode_target("file:///C:/B%C3%A1o%20c%C3%A1o.html").unwrap(), "C:/Báo cáo.html");
        assert_eq!(resolve(&root, "file://server/share/a.html"), Err(INVALID_PATH));
        assert_eq!(resolve(&root, "file:///C:/%zz.html"), Err(INVALID_PATH));
    }

    #[test]
    fn refuses_a_file_outside_the_folder() {
        let root = tmp("in");
        let other = tmp("out");
        let f = other.join("a.html");
        std::fs::write(&f, "x").unwrap();
        assert_eq!(resolve(&root, f.to_str().unwrap()), Err(OUTSIDE_FOLDER));
        // A sibling whose name only starts like the folder's is still outside.
        let sib = PathBuf::from(format!("{}-x", root.display()));
        std::fs::create_dir_all(&sib).unwrap();
        std::fs::write(sib.join("a.html"), "x").unwrap();
        assert_eq!(resolve(&root, sib.join("a.html").to_str().unwrap()), Err(OUTSIDE_FOLDER));
    }

    #[test]
    fn refuses_parent_components_even_when_they_stay_inside() {
        let root = tmp("dots");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.html"), "x").unwrap();
        let p = root.join("sub").join("..").join("a.html");
        assert_eq!(resolve(&root, p.to_str().unwrap()), Err(INVALID_PATH));
    }

    #[test]
    fn missing_unsupported_and_relative_targets() {
        let root = tmp("bad");
        assert_eq!(resolve(&root, root.join("none.html").to_str().unwrap()), Err(NOT_FOUND));
        std::fs::write(root.join("run.exe"), "x").unwrap();
        assert_eq!(resolve(&root, root.join("run.exe").to_str().unwrap()), Err(UNSUPPORTED_TYPE));
        std::fs::write(root.join("noext"), "x").unwrap();
        assert_eq!(resolve(&root, root.join("noext").to_str().unwrap()), Err(UNSUPPORTED_TYPE));
        assert_eq!(resolve(&root, "report.html"), Err(INVALID_PATH));
        assert_eq!(resolve(&root, ""), Err(INVALID_PATH));
        assert_eq!(resolve(&root, root.to_str().unwrap()), Err(UNSUPPORTED_TYPE)); // a folder
        std::fs::create_dir_all(root.join("dir.html")).unwrap();
        assert_eq!(resolve(&root, root.join("dir.html").to_str().unwrap()), Err(NOT_FOUND));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_symlink_that_leaves_the_folder() {
        let root = tmp("link");
        let other = tmp("target");
        std::fs::write(other.join("secret.txt"), "x").unwrap();
        std::os::unix::fs::symlink(other.join("secret.txt"), root.join("a.txt")).unwrap();
        assert_eq!(resolve(&root, root.join("a.txt").to_str().unwrap()), Err(OUTSIDE_FOLDER));
    }

    #[cfg(windows)]
    #[test]
    fn refuses_a_junction_that_leaves_the_folder() {
        let root = tmp("junc");
        let other = tmp("jtarget");
        std::fs::write(other.join("secret.txt"), "x").unwrap();
        let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J", root.join("j").to_str().unwrap(), other.to_str().unwrap()]).output().is_ok_and(|o| o.status.success());
        assert!(ok, "mklink /J failed");
        assert_eq!(resolve(&root, root.join("j").join("secret.txt").to_str().unwrap()), Err(OUTSIDE_FOLDER));
    }

    #[test]
    fn shell_path_drops_the_verbatim_prefix() {
        assert_eq!(for_shell(Path::new(r"\\?\C:\Work\a.html")), r"C:\Work\a.html");
        assert_eq!(for_shell(Path::new(r"\\?\UNC\srv\share\a.html")), r"\\?\UNC\srv\share\a.html");
    }
}
