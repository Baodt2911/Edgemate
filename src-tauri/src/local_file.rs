//! Opening a file named by an assistant's link: validated here, never by the page. The chat must
//! exist (looked up in Rust by conversation id); the target must be an existing file of an
//! approved document type on a local drive, anywhere on it (the owner's choice: like other agent
//! apps, a deliberate click opens any local document).
use crate::history::History;
use std::path::{Component, Path, PathBuf};

/// Types an answer's link may open (lower case, no dot). Opened by the system handler.
pub const APPROVED_EXTENSIONS: &[&str] = &["html", "htm", "pdf", "md", "txt", "png", "jpg", "jpeg"];

/// Error codes the page maps to a message.
pub const INVALID_PATH: &str = "invalid_path";
pub const NOT_FOUND: &str = "not_found";
pub const UNSUPPORTED_TYPE: &str = "unsupported_type";
pub const UNKNOWN_CHAT: &str = "unknown_chat";

/// The working folder of a saved chat, from Rust's own state. The page names only the chat: an
/// unknown chat, or a folder that is gone, is an error (never the default folder).
pub fn chat_folder(h: &History, conv: &str) -> Result<PathBuf, &'static str> {
    if !crate::commands::valid_id(conv) {
        return Err(UNKNOWN_CHAT);
    }
    let folder = h.folder(conv).ok().flatten().ok_or(UNKNOWN_CHAT)?;
    let dir = PathBuf::from(folder);
    if dir.is_dir() { Ok(dir) } else { Err(INVALID_PATH) }
}

/// Windows spellings that are not a plain local drive path: UNC shares, `\\?\` and `\\.\` device
/// namespaces, alternate data streams (a `:` after the drive letter) and components ending in a
/// dot or space (Win32 silently drops those, so the shell would open another name).
fn plain_drive_path(text: &str) -> bool {
    let b = text.as_bytes();
    if text.starts_with("\\\\") || text.starts_with("//") {
        return false;
    }
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || !(b[2] == b'\\' || b[2] == b'/') {
        return false;
    }
    let rest = &text[2..];
    !rest.contains(':') && !rest.split(['\\', '/']).any(|c| c.ends_with('.') || c.ends_with(' '))
}

/// Network drives and UNC targets are refused: a lookup there is slow and not ours to vouch for.
/// On Windows the drive letter's type decides (fixed, removable, CD and RAM disks are local).
#[cfg(windows)]
fn drive_is_local(letter: char) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
    // DRIVE_REMOTE = 4, DRIVE_UNKNOWN = 0, DRIVE_NO_ROOT_DIR = 1
    !matches!(unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) }, 0 | 1 | 4)
}
#[cfg(windows)]
fn is_local(real: &Path) -> bool {
    let s = for_shell(real);
    if s.starts_with("\\\\") || s.len() < 2 || s.as_bytes()[1] != b':' {
        return false;
    }
    drive_is_local(s.chars().next().unwrap_or('?'))
}
/// Linux: the file system type of the file (network and FUSE mounts such as NFS, SMB/CIFS, sshfs,
/// 9p, AFS and Ceph are refused).
#[cfg(target_os = "linux")]
fn is_local(real: &Path) -> bool {
    const REMOTE: &[i64] = &[0x6969, 0x517B, 0xFF53_4D42, 0xFE53_4D42, 0x7375_7245, 0x5346_414F, 0x00C3_6400, 0x6573_5546, 0x0102_1997];
    statfs(real).is_some_and(|st| !REMOTE.contains(&(st.f_type as i64)))
}
/// macOS: the mount must be flagged local.
#[cfg(target_os = "macos")]
fn is_local(real: &Path) -> bool {
    statfs(real).is_some_and(|st| st.f_flags & (libc::MNT_LOCAL as u32) != 0)
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn statfs(p: &Path) -> Option<libc::statfs> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0).then_some(st)
}
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn is_local(_: &Path) -> bool {
    false
}

/// `file:` URI → path text (percent-decoded). Anything else is returned unchanged.
fn decode_target(target: &str) -> Result<String, &'static str> {
    if target.trim() != target {
        return Err(INVALID_PATH); // a direct call must not have spaces dropped for it
    }
    let t = target;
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
pub fn resolve(_root: &Path, target: &str) -> Result<PathBuf, &'static str> {
    let text = decode_target(target)?;
    if text.is_empty() || text.chars().any(|c| c.is_control()) {
        return Err(INVALID_PATH);
    }
    let looks_windows = cfg!(windows) || text.starts_with("\\\\") || text.starts_with("//") || text.as_bytes().get(1) == Some(&b':');
    if looks_windows && !plain_drive_path(&text) {
        return Err(INVALID_PATH);
    }
    #[cfg(windows)]
    if !drive_is_local(text.chars().next().unwrap_or('?')) {
        return Err(INVALID_PATH); // a mapped network drive is refused before any lookup on it
    }
    let path = PathBuf::from(&text);
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(INVALID_PATH);
    }
    let ok_type = path.extension().and_then(|e| e.to_str()).is_some_and(|e| APPROVED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
    // Symlinks and junctions are followed here, so the type and drive tests are on the real file.
    let real = std::fs::canonicalize(&path).map_err(|_| if ok_type { NOT_FOUND } else { UNSUPPORTED_TYPE })?;
    if !is_local(&real) {
        return Err(INVALID_PATH);
    }
    // The handler gets the ordinary Win32 spelling: a real name ending in a dot or space (reached
    // through a link) would be read as another name there.
    if cfg!(windows) && !plain_drive_path(&for_shell(&real)) {
        return Err(INVALID_PATH);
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

/// `resolve` twice in a row: the answer must not change between the two. Right before the
/// handoff this narrows the window in which the file or a folder above it is swapped. It cannot
/// close it: the handler gets a name, not the validated handle (see RELIABILITY-13).
pub fn resolve_for_open(root: &Path, target: &str) -> Result<PathBuf, &'static str> {
    let first = resolve(root, target)?;
    let again = resolve(root, target)?;
    if first == again { Ok(again) } else { Err(INVALID_PATH) }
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
    fn opens_an_approved_file_outside_the_folder_too() {
        let root = tmp("in");
        let other = tmp("out");
        let f = other.join("a.html");
        std::fs::write(&f, "x").unwrap();
        assert!(resolve(&root, f.to_str().unwrap()).is_ok());
        std::fs::write(other.join("a.ini"), "x").unwrap();
        assert_eq!(resolve(&root, other.join("a.ini").to_str().unwrap()), Err(UNSUPPORTED_TYPE));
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
    fn a_symlink_is_judged_by_the_file_it_leads_to() {
        let root = tmp("link");
        std::fs::write(root.join("run.sh"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("run.sh"), root.join("a.txt")).unwrap();
        assert_eq!(resolve(&root, root.join("a.txt").to_str().unwrap()), Err(UNSUPPORTED_TYPE));
    }

    #[test]
    fn refuses_spaces_around_the_raw_target_and_an_encoded_parent() {
        let root = tmp("raw");
        std::fs::write(root.join("a.html"), "x").unwrap();
        let p = root.join("a.html");
        assert_eq!(resolve(&root, &format!("{} ", p.display())), Err(INVALID_PATH));
        assert_eq!(resolve(&root, &format!(" {}", p.display())), Err(INVALID_PATH));
        assert_eq!(resolve(&root, "file:///C:/Work/%2E%2E/a.html"), Err(INVALID_PATH));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_file_on_the_local_disk_counts_as_local() {
        let root = tmp("local");
        std::fs::write(root.join("a.txt"), "x").unwrap();
        assert!(is_local(&std::fs::canonicalize(root.join("a.txt")).unwrap()));
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_judged_by_the_file_it_leads_to() {
        let root = tmp("junc");
        let other = tmp("jtarget");
        std::fs::write(other.join("doc.txt"), "x").unwrap();
        std::fs::write(other.join("run.exe"), "x").unwrap();
        let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J", root.join("j").to_str().unwrap(), other.to_str().unwrap()]).output().is_ok_and(|o| o.status.success());
        assert!(ok, "mklink /J failed");
        assert!(resolve(&root, root.join("j").join("doc.txt").to_str().unwrap()).is_ok());
        assert_eq!(resolve(&root, root.join("j").join("run.exe").to_str().unwrap()), Err(UNSUPPORTED_TYPE));
    }

    #[test]
    fn a_chat_gets_its_own_folder_and_nothing_else() {
        use crate::history::ConvChoice;
        use crate::config::AgentKind;
        let (a, b) = (tmp("chat-a"), tmp("chat-b"));
        let h = History::open_in_memory().unwrap();
        let c = ConvChoice { agent: AgentKind::Claude, model: None, effort: None };
        h.ensure_conversation("chat-a", a.to_str().unwrap(), &c, 1).unwrap();
        h.ensure_conversation("chat-b", b.to_str().unwrap(), &c, 2).unwrap();
        h.ensure_conversation("gone", tmp("chat-gone").join("nope").to_str().unwrap(), &c, 3).unwrap();
        assert_eq!(chat_folder(&h, "chat-a").unwrap(), a);
        assert_eq!(chat_folder(&h, "chat-b").unwrap(), b);
        assert_eq!(chat_folder(&h, "nobody"), Err(UNKNOWN_CHAT));
        assert_eq!(chat_folder(&h, ""), Err(UNKNOWN_CHAT));
        assert_eq!(chat_folder(&h, "../chat-a"), Err(UNKNOWN_CHAT));
        assert_eq!(chat_folder(&h, "gone"), Err(INVALID_PATH));
        let f = b.join("a.html");
        std::fs::write(&f, "x").unwrap();
        assert!(resolve_for_open(&chat_folder(&h, "chat-a").unwrap(), f.to_str().unwrap()).is_ok());
    }

    // Windows path grammar: `\` is a separator and `C:` a drive only there.
    #[cfg(windows)]
    #[test]
    fn refuses_unc_device_stream_and_trailing_dot_spellings() {
        let root = tmp("win");
        for bad in [
            r"\\server\share\a.html",
            "//server/share/a.html",
            r"\\?\C:\Work\a.html",
            r"\\?\UNC\server\share\a.html",
            r"\\.\C:\Work\a.html",
            r"C:\Work\a.txt:stream",
            r"C:\Work\a.exe:x.txt",
            r"C:\Work\dir.\a.html",
            r"C:\Work\dir \a.html",
            r"C:\Work\a.html.",
            "file://server/share/a.html",
            "file:///%5C%5Cserver%5Cshare%5Ca.html",
            "file:///C:/Work/a.txt%3Astream",
        ] {
            assert_eq!(resolve(&root, bad), Err(INVALID_PATH), "{bad}");
        }
        assert!(plain_drive_path(r"C:\Work\Báo cáo.html"));
        assert!(plain_drive_path("c:/Work/a.html"));
        assert!(!plain_drive_path("C:Work"));
    }

    #[cfg(windows)]
    #[test]
    fn a_differently_cased_spelling_of_a_file_inside_is_allowed() {
        let root = tmp("case");
        let f = root.join("Report.HTML");
        std::fs::write(&f, "x").unwrap();
        let shouted = f.to_str().unwrap().to_uppercase();
        assert!(resolve(&root, &shouted).is_ok());
    }

    #[test]
    fn shell_path_drops_the_verbatim_prefix() {
        assert_eq!(for_shell(Path::new(r"\\?\C:\Work\a.html")), r"C:\Work\a.html");
        assert_eq!(for_shell(Path::new(r"\\?\UNC\srv\share\a.html")), r"\\?\UNC\srv\share\a.html");
    }
}
