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

pub const MAX_IMAGES: usize = 10;

fn mime_for_path(p: &Path) -> Option<&'static str> {
    match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// Copy an image file dropped on the dock into the attachments folder.
pub fn import_file(data_dir: &Path, src: &Path) -> Result<(PathBuf, &'static str), &'static str> {
    let meta = std::fs::metadata(src).map_err(|_| "unsupported")?;
    let mime = mime_for_path(src).filter(|_| meta.is_file()).ok_or("unsupported")?;
    if meta.len() as usize > MAX_BYTES {
        return Err("too_large");
    }
    let bytes = std::fs::read(src).map_err(|_| "unsupported")?;
    Ok((store(data_dir, &bytes, mime)?, mime))
}

/// An image from the clipboard (raw RGBA) as a file: PNG, or JPEG when the PNG is over the limit.
pub fn encode_clipboard(width: u32, height: u32, rgba: &[u8]) -> Result<(Vec<u8>, &'static str), &'static str> {
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec()).ok_or("unsupported")?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.clone()).write_to(&mut png, image::ImageFormat::Png).map_err(|_| "unsupported")?;
    if png.get_ref().len() <= MAX_BYTES {
        return Ok((png.into_inner(), "image/png"));
    }
    let mut jpg = std::io::Cursor::new(Vec::new());
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 85).encode_image(&rgb).map_err(|_| "unsupported")?;
    if jpg.get_ref().len() <= MAX_BYTES {
        Ok((jpg.into_inner(), "image/jpeg"))
    } else {
        Err("too_large")
    }
}

/// Ctrl+V with an image: WebKitGTK does not hand clipboard images to the page, so Rust reads the
/// system clipboard. None when it holds no image.
#[tauri::command]
pub async fn paste_image(app: tauri::AppHandle) -> Result<Option<Dropped>, String> {
    use base64::Engine;
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|_| "write_failed".to_string())?;
    // Fast path: the clipboard usually already holds an encoded file (screenshots are PNG); take
    // its bytes as they are instead of decoding to pixels and encoding again.
    if let Some((bytes, mime)) = clipboard_file(&app).await {
        if bytes.len() <= MAX_BYTES {
            let path = store(&dir, &bytes, mime).map_err(String::from)?;
            let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
            return Ok(Some(Dropped { path: Some(path.display().to_string()), url: Some(url), error: None }));
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(mut cb) = arboard::Clipboard::new() else { return Ok(None) };
        let Ok(img) = cb.get_image() else { return Ok(None) };
        let (bytes, mime) = match encode_clipboard(img.width as u32, img.height as u32, &img.bytes) {
            Ok(x) => x,
            Err(e) => return Ok(Some(Dropped { path: None, url: None, error: Some(e.into()) })),
        };
        let path = store(&dir, &bytes, mime).map_err(String::from)?;
        let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
        Ok(Some(Dropped { path: Some(path.display().to_string()), url: Some(url), error: None }))
    })
    .await
    .map_err(|_| "write_failed".to_string())?
}

/// The clipboard's image as an already-encoded file, if it offers one (GTK, main thread).
#[cfg(target_os = "linux")]
async fn clipboard_file(app: &tauri::AppHandle) -> Option<(Vec<u8>, &'static str)> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let cb = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
        let mut found = None;
        for mime in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
            if let Some(data) = cb.wait_for_contents(&gtk::gdk::Atom::intern(mime)) {
                let bytes = data.data();
                if !bytes.is_empty() {
                    found = Some((bytes, mime));
                    break;
                }
            }
        }
        let _ = tx.send(found);
    })
    .ok()?;
    tokio::time::timeout(std::time::Duration::from_secs(3), rx).await.ok()?.ok()?
}

#[cfg(not(target_os = "linux"))]
async fn clipboard_file(_app: &tauri::AppHandle) -> Option<(Vec<u8>, &'static str)> {
    None
}

/// What the dock receives for each dropped file: the saved path and a data URL to show, or why not.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Dropped {
    pub path: Option<String>,
    pub url: Option<String>,
    pub error: Option<String>,
}

/// Files dropped on the window (native drag and drop: the OS gives real paths).
pub fn import_dropped(app: &tauri::AppHandle, paths: &[PathBuf]) -> Vec<Dropped> {
    use base64::Engine;
    use tauri::Manager;
    let Ok(dir) = app.path().app_data_dir() else { return vec![] };
    paths
        .iter()
        .map(|p| match import_file(&dir, p) {
            Ok((saved, mime)) => {
                let url = std::fs::read(&saved).ok().map(|b| format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(b)));
                Dropped { path: Some(saved.display().to_string()), url, error: None }
            }
            Err(e) => Dropped { path: None, url: None, error: Some(e.into()) },
        })
        .collect()
}

/// The images of a send, checked at the trust boundary: at most ten regular files (not links)
/// that Edgemate itself saved under `<data_dir>/attachments`, of an image type and size it accepts.
pub fn validate(paths: &[PathBuf], data_dir: &Path) -> Result<Vec<PathBuf>, &'static str> {
    const BAD: &str = "bad_attachment";
    if paths.len() > MAX_IMAGES {
        return Err(BAD);
    }
    let dir = data_dir.join("attachments").canonicalize().map_err(|_| BAD)?;
    paths
        .iter()
        .map(|p| {
            let meta = std::fs::symlink_metadata(p).map_err(|_| BAD)?;
            if !meta.file_type().is_file() || meta.len() as usize > MAX_BYTES {
                return Err(BAD);
            }
            let real = p.canonicalize().map_err(|_| BAD)?;
            let ext_ok = matches!(real.extension().and_then(|e| e.to_str()), Some("png" | "jpg" | "gif" | "webp"));
            if real.parent() != Some(dir.as_path()) || !ext_ok {
                return Err(BAD);
            }
            Ok(real)
        })
        .collect()
}

/// Save a pasted or dropped image (base64) and return its path.
#[tauri::command]
pub fn save_attachment(app: tauri::AppHandle, data: String, mime: String) -> Result<String, String> {
    use base64::Engine;
    use tauri::Manager;
    if data.len() > MAX_BYTES / 3 * 4 + 8 {
        return Err("too_large".into());
    }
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
    fn accepts_files_it_saved() {
        let d = tempfile::tempdir().unwrap();
        let p = store(d.path(), &[1, 2], "image/png").unwrap();
        assert_eq!(validate(&[p.clone()], d.path()).unwrap(), vec![p]);
    }

    #[test]
    fn rejects_paths_outside_attachments() {
        let d = tempfile::tempdir().unwrap();
        let other = d.path().join("secret.png");
        std::fs::write(&other, [1]).unwrap();
        assert_eq!(validate(&[other], d.path()).err(), Some("bad_attachment"));
        let sneaky = d.path().join("attachments").join("..").join("secret.png");
        assert_eq!(validate(&[sneaky], d.path()).err(), Some("bad_attachment"));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let real = store(d.path(), &[1], "image/png").unwrap();
        let link = d.path().join("attachments").join("link.png");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(validate(&[link], d.path()).err(), Some("bad_attachment"));
    }

    #[test]
    fn rejects_more_than_ten() {
        let d = tempfile::tempdir().unwrap();
        let p = store(d.path(), &[1], "image/png").unwrap();
        assert_eq!(validate(&vec![p; 11], d.path()).err(), Some("bad_attachment"));
    }

    #[test]
    fn dropped_image_files_are_copied_in() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("Photo.JPG");
        std::fs::write(&src, [1, 2, 3]).unwrap();
        let (p, mime) = import_file(d.path(), &src).unwrap();
        assert_eq!(mime, "image/jpeg");
        assert!(p.starts_with(d.path().join("attachments")));
        assert_eq!(std::fs::read(p).unwrap(), [1, 2, 3]);
    }

    #[test]
    fn dropped_non_images_and_folders_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let txt = d.path().join("notes.txt");
        std::fs::write(&txt, "x").unwrap();
        assert_eq!(import_file(d.path(), &txt).err(), Some("unsupported"));
        assert_eq!(import_file(d.path(), d.path()).err(), Some("unsupported"));
        let big = d.path().join("big.png");
        std::fs::write(&big, vec![0u8; MAX_BYTES + 1]).unwrap();
        assert_eq!(import_file(d.path(), &big).err(), Some("too_large"));
    }

    #[test]
    fn clipboard_image_becomes_a_png() {
        let rgba: Vec<u8> = (0..4 * 4 * 4).map(|i| (i * 7) as u8).collect();
        let (bytes, mime) = encode_clipboard(4, 4, &rgba).unwrap();
        assert_eq!(mime, "image/png");
        let back = image::load_from_memory(&bytes).unwrap();
        assert_eq!((back.width(), back.height()), (4, 4));
    }

    #[test]
    fn a_huge_clipboard_image_falls_back_to_jpeg_or_is_refused() {
        // Noise compresses badly: as PNG it is far over the limit.
        let (w, h) = (2000u32, 1500u32);
        let mut x: u32 = 1;
        let rgba: Vec<u8> = (0..w * h * 4).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
        match encode_clipboard(w, h, &rgba) {
            Ok((bytes, mime)) => {
                assert_eq!(mime, "image/jpeg");
                assert!(bytes.len() <= MAX_BYTES);
            }
            Err(e) => assert_eq!(e, "too_large"),
        }
    }

    #[test]
    fn bad_clipboard_data_is_refused() {
        assert_eq!(encode_clipboard(10, 10, &[0u8; 3]).err(), Some("unsupported"));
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
