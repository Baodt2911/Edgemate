//! Images attached to a message, saved where every agent can read them
//! (`<app data>/attachments/<uuid>.<ext>`; Codex needs a path, the others read the file).
use std::path::{Path, PathBuf};

pub const MAX_BYTES: usize = 5 * 1024 * 1024;

fn ext_for(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// Validate and write an image under `<data_dir>/attachments`.
pub fn store(data_dir: &Path, bytes: &[u8], mime: &str) -> Result<PathBuf, &'static str> {
    let ext = ext_for(mime).ok_or("unsupported")?;
    if bytes.len() > MAX_BYTES {
        return Err("too_large");
    }
    let dir = data_dir.join("attachments");
    std::fs::create_dir_all(&dir).map_err(|_| "write_failed")?;
    let path = dir.join(format!("{}.{ext}", uuid::Uuid::new_v4()));
    std::fs::write(&path, bytes).map_err(|_| "write_failed")?;
    Ok(path)
}

/// Save a pasted or dropped image (base64) and return its path.
#[tauri::command]
pub fn save_attachment(app: tauri::AppHandle, data: String, mime: String) -> Result<String, String> {
    use base64::Engine;
    use tauri::Manager;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()).map_err(|_| "unsupported".to_string())?;
    let dir = app.path().app_data_dir().map_err(|_| "write_failed".to_string())?;
    store(&dir, &bytes, &mime).map(|p| p.display().to_string()).map_err(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsupported_types() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(store(d.path(), &[1, 2], "image/svg+xml").err(), Some("unsupported"));
        assert_eq!(store(d.path(), &[1, 2], "text/plain").err(), Some("unsupported"));
    }

    #[test]
    fn rejects_large_files() {
        let d = tempfile::tempdir().unwrap();
        let big = vec![0u8; MAX_BYTES + 1];
        assert_eq!(store(d.path(), &big, "image/png").err(), Some("too_large"));
    }

    #[test]
    fn writes_under_attachments_dir() {
        let d = tempfile::tempdir().unwrap();
        let p = store(d.path(), &[9, 8, 7], "image/jpeg").unwrap();
        assert!(p.starts_with(d.path().join("attachments")), "{p:?}");
        assert_eq!(p.extension().unwrap(), "jpg");
        assert_eq!(std::fs::read(&p).unwrap(), [9, 8, 7]);
        let q = store(d.path(), &[1], "image/png").unwrap();
        assert_ne!(p, q, "each image gets its own file");
    }
}
