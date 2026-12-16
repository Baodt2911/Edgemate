//! Edgemate's own folders: kept private to the user, and a neutral working folder for helper
//! processes that do not belong to any chat folder.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static NEUTRAL: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Create `dir` (and parents) and, on Unix, make it readable by the user only (0700). Refused
/// when `dir` is a symlink (or Windows reparse point), not a directory, or (Unix) owned by
/// another user.
pub fn make_private(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let meta = std::fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(io::Error::other("not a real directory"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("reparse point"));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // SAFETY: getuid has no preconditions and cannot fail.
        if meta.uid() != unsafe { libc::getuid() } {
            return Err(io::Error::other("owned by another user"));
        }
        if meta.mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

/// Set the working folder for helper processes (`<app_data_dir>/run`).
pub fn set_neutral_dir(dir: PathBuf) {
    if make_private(&dir).is_ok() {
        if let Ok(mut g) = NEUTRAL.lock() {
            *g = Some(dir);
        }
    }
}

/// The working folder for a helper process that does not run in a chat folder: Edgemate's own
/// private folder (else one in the user's local data folder), checked again on each use. None
/// (the helper is not started) when there is none: never the shared system temp folder, where
/// another user could leave files.
pub fn neutral_dir() -> Option<PathBuf> {
    // Before setup names one (or when the app data folder is unusable): a private folder in the
    // user's own local data or home folder.
    let d = NEUTRAL.lock().ok().and_then(|g| g.clone()).or_else(|| dirs::data_local_dir().or_else(dirs::home_dir).map(|h| h.join("edgemate-run")))?;
    make_private(&d).ok().map(|_| d)
}

/// Open a new file for writing that did not exist before and is not reached through a symlink.
pub fn create_new(path: &Path) -> io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    o.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn make_private_sets_0700() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("a/b");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        make_private(&d).unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn make_private_refuses_a_symlink() {
        let t = tempfile::tempdir().unwrap();
        let real = t.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = t.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(make_private(&link).is_err());
    }

    #[test]
    fn create_new_refuses_an_existing_file() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("x");
        std::fs::write(&f, b"old").unwrap();
        assert!(create_new(&f).is_err());
        assert_eq!(std::fs::read(&f).unwrap(), b"old");
    }

    #[cfg(unix)]
    #[test]
    fn create_new_refuses_a_symlink() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("target");
        let link = t.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(create_new(&link).is_err());
        assert!(!target.exists());
    }
}
