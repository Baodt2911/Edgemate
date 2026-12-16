//! Images attached to a message, saved where every agent can read them
//! (`<app data>/attachments/<uuid>.<ext>`; Codex needs a path, the others read the file).
use std::path::{Path, PathBuf};

pub const MAX_BYTES: usize = 5 * 1024 * 1024;

/// The image type the bytes really are (magic numbers), whatever the name or claim says.
pub(crate) fn sniff(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes).ok()? {
        image::ImageFormat::Png => Some("image/png"),
        image::ImageFormat::Jpeg => Some("image/jpeg"),
        image::ImageFormat::Gif => Some("image/gif"),
        image::ImageFormat::WebP => Some("image/webp"),
        _ => None,
    }
}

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
    ext_for(mime).ok_or("unsupported")?;
    if bytes.len() > MAX_BYTES {
        return Err("too_large");
    }
    // Saved under the type the content really has.
    let ext = ext_for(sniff(bytes).ok_or("unsupported")?).ok_or("unsupported")?;
    std::fs::create_dir_all(data_dir.join("attachments")).map_err(|_| "write_failed")?;
    // Only into Edgemate's own folder (a linked one could lead anywhere), as a new file.
    let dir = owned_dir(data_dir).ok_or("write_failed")?;
    let path = dir.join(format!("{}.{ext}", uuid::Uuid::new_v4()));
    use std::io::Write;
    std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut f| f.write_all(bytes)).map_err(|_| "write_failed")?;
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
    use std::io::Read;
    // A link is never followed (it could point at any file of the user's).
    let meta = std::fs::symlink_metadata(src).map_err(|_| "unsupported")?;
    if !meta.file_type().is_file() || mime_for_path(src).is_none() {
        return Err("unsupported");
    }
    // Opened without following a link (the entry could be swapped for one after the check),
    // and the opened handle must still be a regular file.
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: open a link itself, so it is seen (and refused) below.
        opts.custom_flags(0x0020_0000);
    }
    let f = opts.open(src).map_err(|_| "unsupported")?;
    let regular = f.metadata().is_ok_and(|m| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            m.is_file() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        }
        #[cfg(not(windows))]
        {
            m.is_file()
        }
    });
    if !regular {
        return Err("unsupported");
    }
    let mut bytes = Vec::new();
    f.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| "unsupported")?;
    if bytes.len() > MAX_BYTES {
        return Err("too_large");
    }
    let mime = sniff(&bytes).ok_or("unsupported")?;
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
    // The clipboard usually holds an encoded file (screenshots are PNG): take its bytes as they
    // are. Only when it offers no file at all are raw pixels read and encoded.
    let clip = clipboard_file(&app).await;
    match paste_plan(&clip) {
        Plan::UseFile => {
            let Clip::Found(bytes, mime) = clip else { return Ok(None) };
            let path = store(&dir, &bytes, mime).map_err(String::from)?;
            let mime = sniff(&bytes).unwrap_or(mime);
            let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
            return Ok(Some(Dropped { path: Some(path.display().to_string()), url: Some(url), error: None, reference: None }));
        }
        Plan::TooLarge => return Ok(Some(Dropped { path: None, url: None, error: Some("too_large".into()), reference: None })),
        Plan::Nothing => return Ok(None),
        Plan::Pixels => {}
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(mut cb) = arboard::Clipboard::new() else { return Ok(None) };
        let Ok(img) = cb.get_image() else { return Ok(None) };
        let (bytes, mime) = match encode_clipboard(img.width as u32, img.height as u32, &img.bytes) {
            Ok(x) => x,
            Err(e) => return Ok(Some(Dropped { path: None, url: None, error: Some(e.into()), reference: None })),
        };
        let path = store(&dir, &bytes, mime).map_err(String::from)?;
        let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
        Ok(Some(Dropped { path: Some(path.display().to_string()), url: Some(url), error: None, reference: None }))
    })
    .await
    .map_err(|_| "write_failed".to_string())?
}

/// What the clipboard gave for one paste.
#[derive(Debug, PartialEq)]
pub enum Clip {
    /// An encoded image file (PNG, JPEG, …), as the copying app offered it.
    Found(Vec<u8>, &'static str),
    /// The clipboard answered but has no image file (maybe raw pixels).
    NoImageFile,
    /// The clipboard did not answer in time: nothing is attached (a second read could see a
    /// different image if the user copied again meanwhile).
    Unavailable,
}

#[derive(Debug, PartialEq)]
pub enum Plan {
    UseFile,
    TooLarge,
    Pixels,
    Nothing,
}

pub fn paste_plan(c: &Clip) -> Plan {
    match c {
        Clip::Found(b, _) if b.len() <= MAX_BYTES => Plan::UseFile,
        Clip::Found(..) => Plan::TooLarge,
        Clip::NoImageFile => Plan::Pixels,
        Clip::Unavailable => Plan::Nothing,
    }
}

/// The clipboard's image as an already-encoded file, if it offers one (GTK, main thread).
#[cfg(target_os = "linux")]
async fn clipboard_file(app: &tauri::AppHandle) -> Clip {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if app.run_on_main_thread(move || {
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
        // A late answer (after the timeout below) goes nowhere: the paste already gave up.
        let _ = tx.send(found);
    })
    .is_err()
    {
        return Clip::Unavailable;
    }
    match tokio::time::timeout(std::time::Duration::from_secs(3), rx).await {
        Ok(Ok(Some((bytes, mime)))) => Clip::Found(bytes, mime),
        Ok(Ok(None)) => Clip::NoImageFile,
        _ => Clip::Unavailable,
    }
}

#[cfg(target_os = "macos")]
async fn clipboard_file(app: &tauri::AppHandle) -> Clip {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if app
        .run_on_main_thread(move || {
            let pb = objc2_app_kit::NSPasteboard::generalPasteboard();
            let png = unsafe { pb.dataForType(objc2_app_kit::NSPasteboardTypePNG) }
                .map(|d| d.to_vec())
                .filter(|b| !b.is_empty());
            let _ = tx.send(png);
        })
        .is_err()
    {
        return Clip::Unavailable;
    }
    match tokio::time::timeout(std::time::Duration::from_secs(3), rx).await {
        Ok(Ok(Some(bytes))) => Clip::Found(bytes, "image/png"),
        Ok(Ok(None)) => Clip::NoImageFile,
        _ => Clip::Unavailable,
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn clipboard_file(_app: &tauri::AppHandle) -> Clip {
    Clip::NoImageFile
}

/// What the dock receives for each dropped file: the saved path and a data URL to show, or why not.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Dropped {
    pub path: Option<String>,
    pub url: Option<String>,
    pub error: Option<String>,
    /// A folder or a file that is not an image: the dock mentions it (`@path`) in the message.
    pub reference: Option<Reference>,
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct Reference {
    pub path: String,
    pub dir: bool,
}

/// Folders and files mentioned by one drop (the rest are left out).
pub const MAX_REFERENCES: usize = 20;

/// Import dropped files until `room` images were taken; returns what happened to each file looked
/// at, and how many were left out for lack of room (nothing beyond the room is written).
pub fn import_paths(data_dir: &Path, paths: &[PathBuf], room: usize) -> (Vec<Dropped>, usize) {
    use base64::Engine;
    let mut out = vec![];
    let mut taken = 0;
    let mut refs = 0;
    let mut overflow = 0;
    for p in paths {
        let meta = std::fs::symlink_metadata(p);
        let image = mime_for_path(p).is_some() && meta.as_ref().is_ok_and(|m| m.file_type().is_file());
        if image {
            // Images fill the room the page has left; the rest are only counted.
            if taken >= room {
                overflow += 1;
                continue;
            }
            out.push(match import_file(data_dir, p) {
                Ok((saved, mime)) => {
                    taken += 1;
                    let url = std::fs::read(&saved).ok().map(|b| format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(b)));
                    Dropped { path: Some(saved.display().to_string()), url, error: None, reference: None }
                }
                Err(e) => Dropped { path: None, url: None, error: Some(e.into()), reference: None },
            });
        } else if meta.is_ok() {
            // A folder or any other file is mentioned, never copied or read.
            if refs < MAX_REFERENCES {
                refs += 1;
                let dir = std::fs::metadata(p).is_ok_and(|m| m.is_dir());
                out.push(Dropped { path: None, url: None, error: None, reference: Some(Reference { path: p.display().to_string(), dir }) });
            }
        } else {
            out.push(Dropped { path: None, url: None, error: Some("unsupported".into()), reference: None });
        }
    }
    (out, overflow)
}

/// Paths the OS dropped on the window, waiting for the page to say how many images still fit.
#[derive(Default)]
pub struct Drops {
    next: std::sync::atomic::AtomicU64,
    waiting: std::sync::Mutex<std::collections::HashMap<u64, Vec<PathBuf>>>,
}

impl Drops {
    /// Keep the dropped paths; the id goes to the page (paths never come back from it).
    pub fn add(&self, paths: Vec<PathBuf>) -> u64 {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut w = self.waiting.lock().unwrap();
        if w.len() > 16 {
            w.clear(); // drops the page never claimed
        }
        w.insert(id, paths);
        id
    }
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct DropResult {
    pub files: Vec<Dropped>,
    pub overflow: usize,
}

/// Import drop `id` (announced as `files-dropping`), at most `room` images.
#[tauri::command]
pub async fn import_drop(app: tauri::AppHandle, drops: tauri::State<'_, Drops>, id: u64, room: usize) -> Result<DropResult, String> {
    use tauri::Manager;
    let paths = drops.waiting.lock().unwrap().remove(&id).unwrap_or_default();
    let dir = app.path().app_data_dir().map_err(|_| "write_failed".to_string())?;
    let room = room.min(MAX_IMAGES);
    tauri::async_runtime::spawn_blocking(move || {
        let (files, overflow) = import_paths(&dir, &paths, room);
        DropResult { files, overflow }
    })
    .await
    .map_err(|_| "write_failed".to_string())
}


/// What a path is to Edgemate's image store.
#[derive(Debug, PartialEq)]
pub enum Owned {
    /// A regular file Edgemate saved (resolved path).
    Mine(PathBuf),
    /// Missing, or not one of Edgemate's files.
    Not,
    /// Could not be checked (permissions, I/O): neither used nor removed now.
    Unknown,
}

fn missing(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::NotFound
}

fn owned_dir_checked(data_dir: &Path) -> Result<Option<PathBuf>, ()> {
    let base = match data_dir.canonicalize() {
        Ok(b) => b,
        Err(e) if missing(&e) => return Ok(None),
        Err(_) => return Err(()),
    };
    let dir = base.join("attachments");
    match std::fs::symlink_metadata(&dir) {
        Ok(m) => Ok(m.file_type().is_dir().then_some(dir)),
        Err(e) if missing(&e) => Ok(None),
        Err(_) => Err(()),
    }
}

/// `<data_dir>/attachments` when it is a real folder (a link could lead anywhere).
pub fn owned_dir(data_dir: &Path) -> Option<PathBuf> {
    owned_dir_checked(data_dir).ok().flatten()
}

/// Whether `p` is a regular file (not a link) Edgemate saved: directly in its own attachments
/// folder, under a name it gives.
pub fn classify(data_dir: &Path, p: &Path) -> Owned {
    let dir = match owned_dir_checked(data_dir) {
        Ok(Some(d)) => d,
        Ok(None) => return Owned::Not,
        Err(()) => return Owned::Unknown,
    };
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_file() => {}
        Ok(_) => return Owned::Not,
        Err(e) if missing(&e) => return Owned::Not,
        Err(_) => return Owned::Unknown,
    }
    match p.canonicalize() {
        Ok(real) if real.parent() == Some(dir.as_path()) && managed_name(&real) => Owned::Mine(real),
        Ok(_) => Owned::Not,
        Err(e) if missing(&e) => Owned::Not,
        Err(_) => Owned::Unknown,
    }
}

/// `p` resolved, when it is a file Edgemate saved (see `classify`).
pub fn owned_file(data_dir: &Path, p: &Path) -> Option<PathBuf> {
    match classify(data_dir, p) {
        Owned::Mine(real) => Some(real),
        _ => None,
    }
}

/// Remove images of a deleted chat (only Edgemate's own files). Returns how many went and the
/// ones still there (could not be removed or checked; given as passed in).
pub fn remove_owned(data_dir: &Path, files: Vec<PathBuf>) -> (usize, Vec<PathBuf>) {
    let mut n = 0;
    let mut failed = vec![];
    for f in files {
        match classify(data_dir, &f) {
            Owned::Not => {}
            Owned::Unknown => failed.push(f),
            Owned::Mine(real) => match std::fs::remove_file(&real) {
                Ok(()) => n += 1,
                Err(e) if missing(&e) => {}
                Err(_) => failed.push(f),
            },
        }
    }
    (n, failed)
}

/// A name Edgemate gives a saved image: `<uuid>.<png|jpg|gif|webp>`.
pub(crate) fn managed_name(p: &Path) -> bool {
    let (Some(stem), Some(ext)) = (p.file_stem().and_then(|s| s.to_str()), p.extension().and_then(|s| s.to_str())) else { return false };
    matches!(ext, "png" | "jpg" | "gif" | "webp") && uuid::Uuid::parse_str(stem).is_ok_and(|u| u.hyphenated().to_string() == stem)
}

/// Remove images Edgemate saved under `<data_dir>/attachments` that no conversation uses and that
/// are older than `older_than` (pasted into a draft and never sent). An attachments folder that
/// is a link is left alone (it could lead anywhere), and so is every file Edgemate did not name.
/// Returns how many were removed.
pub fn sweep(data_dir: &Path, in_use: &std::collections::HashSet<PathBuf>, older_than: std::time::Duration) -> usize {
    let Some(dir) = owned_dir(data_dir) else { return 0 };
    let Ok(rd) = std::fs::read_dir(&dir) else { return 0 };
    // Compared after resolving links: a linked data folder must not hide a file in use.
    let in_use: std::collections::HashSet<PathBuf> = in_use.iter().map(|p| p.canonicalize().unwrap_or_else(|_| p.clone())).collect();
    let mut n = 0;
    for e in rd.flatten() {
        let p = e.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if !meta.file_type().is_file() || !managed_name(&p) || in_use.contains(&p) {
            continue;
        }
        let old = meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age >= older_than);
        if old && std::fs::remove_file(&p).is_ok() {
            n += 1;
        }
    }
    n
}

/// The images of a send, checked at the trust boundary: at most ten regular files (not links)
/// that Edgemate itself saved under `<data_dir>/attachments`, of an image type and size it accepts.
pub fn validate(paths: &[PathBuf], data_dir: &Path) -> Result<Vec<PathBuf>, &'static str> {
    const BAD: &str = "bad_attachment";
    if paths.len() > MAX_IMAGES {
        return Err(BAD);
    }
    paths
        .iter()
        .map(|p| {
            let real = owned_file(data_dir, p).ok_or(BAD)?;
            let meta = std::fs::symlink_metadata(&real).map_err(|_| BAD)?;
            if meta.len() as usize > MAX_BYTES {
                return Err(BAD);
            }
            // The content must be the image type its name says.
            let mut head = [0u8; 64];
            let n = {
                use std::io::Read;
                std::fs::File::open(&real).and_then(|mut f| f.read(&mut head)).map_err(|_| BAD)?
            };
            let ext = sniff(&head[..n]).and_then(ext_for).ok_or(BAD)?;
            if real.extension().and_then(|e| e.to_str()) != Some(ext) {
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

    const U1: &str = "3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png";
    const U2: &str = "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d.jpg";

    /// A data folder with an attachments folder in it.
    fn data() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let att = d.path().join("attachments");
        std::fs::create_dir(&att).unwrap();
        (d, att)
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_written_through_a_linked_attachments_folder() {
        let d = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), d.path().join("attachments")).unwrap();
        assert_eq!(store(d.path(), &png(), "image/png"), Err("write_failed"));
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn nothing_is_written_through_a_linked_attachments_folder_windows() {
        let d = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        if std::os::windows::fs::symlink_dir(elsewhere.path(), d.path().join("attachments")).is_err() {
            return;
        }
        assert_eq!(store(d.path(), &png(), "image/png"), Err("write_failed"));
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_checked_is_not_taken_as_gone() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let att = d.path().join("attachments");
        std::fs::create_dir(&att).unwrap();
        let img = att.join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png");
        std::fs::write(&img, b"x").unwrap();
        std::fs::set_permissions(&att, std::fs::Permissions::from_mode(0o000)).unwrap();
        let (n, failed) = remove_owned(d.path(), vec![img.clone()]);
        std::fs::set_permissions(&att, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((n, failed.len()), (0, 1), "kept for a retry");
        let (n, failed) = remove_owned(d.path(), vec![att.join("6f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png")]);
        assert_eq!((n, failed.len()), (0, 0), "a missing file is simply gone");
    }

    #[test]
    fn sweep_removes_only_old_unused() {
        let (d, att) = data();
        let used = att.join(U1);
        let unused = att.join(U2);
        std::fs::write(&used, b"x").unwrap();
        std::fs::write(&unused, b"x").unwrap();
        let in_use: std::collections::HashSet<PathBuf> = [used.clone()].into();
        assert_eq!(sweep(d.path(), &in_use, std::time::Duration::from_secs(3600)), 0, "recent drafts are kept");
        assert_eq!(sweep(d.path(), &in_use, std::time::Duration::ZERO), 1);
        assert!(used.exists() && !unused.exists());
        assert_eq!(sweep(&d.path().join("missing"), &in_use, std::time::Duration::ZERO), 0);
    }

    #[test]
    fn only_images_edgemate_saved_are_accepted() {
        let (d, att) = data();
        let png = {
            let mut c = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([1, 2, 3]))).write_to(&mut c, image::ImageFormat::Png).unwrap();
            c.into_inner()
        };
        std::fs::write(att.join(U1), &png).unwrap();
        std::fs::write(att.join("photo.png"), &png).unwrap();
        assert!(validate(&[att.join(U1)], d.path()).is_ok());
        assert_eq!(validate(&[att.join("photo.png")], d.path()), Err("bad_attachment"), "not a name Edgemate gives");
        // A linked attachments folder is never trusted.
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            std::fs::write(other.path().join(U1), &png).unwrap();
            let root = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(other.path(), root.path().join("attachments")).unwrap();
            assert_eq!(validate(&[root.path().join("attachments").join(U1)], root.path()), Err("bad_attachment"));
        }
        #[cfg(windows)]
        {
            let other = tempfile::tempdir().unwrap();
            std::fs::write(other.path().join(U1), &png).unwrap();
            let root = tempfile::tempdir().unwrap();
            if std::os::windows::fs::symlink_dir(other.path(), root.path().join("attachments")).is_ok() {
                assert_eq!(validate(&[root.path().join("attachments").join(U1)], root.path()), Err("bad_attachment"));
            }
        }
    }

    #[test]
    fn sweep_keeps_files_edgemate_did_not_save() {
        let (d, att) = data();
        for name in ["notes.txt", "photo.png", "3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.txt", "3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b"] {
            std::fs::write(att.join(name), b"x").unwrap();
        }
        assert_eq!(sweep(d.path(), &Default::default(), std::time::Duration::ZERO), 0);
        assert_eq!(std::fs::read_dir(&att).unwrap().count(), 4);
    }

    #[cfg(unix)]
    #[test]
    fn sweep_never_follows_a_linked_attachments_folder() {
        let d = tempfile::tempdir().unwrap();
        let shared = d.path().join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(shared.join(U1), b"x").unwrap();
        let root = d.path().join("data");
        std::fs::create_dir(&root).unwrap();
        std::os::unix::fs::symlink(&shared, root.join("attachments")).unwrap();
        assert_eq!(sweep(&root, &Default::default(), std::time::Duration::ZERO), 0);
        assert!(shared.join(U1).exists());
    }

    #[cfg(windows)]
    #[test]
    fn sweep_never_follows_a_linked_attachments_folder_windows() {
        let d = tempfile::tempdir().unwrap();
        let shared = d.path().join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(shared.join(U1), b"x").unwrap();
        let root = d.path().join("data");
        std::fs::create_dir(&root).unwrap();
        if std::os::windows::fs::symlink_dir(&shared, root.join("attachments")).is_err() {
            return;
        }
        assert_eq!(sweep(&root, &Default::default(), std::time::Duration::ZERO), 0);
        assert!(shared.join(U1).exists());
    }

    #[cfg(unix)]
    #[test]
    fn sweep_matches_paths_through_a_linked_data_folder() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real");
        std::fs::create_dir_all(real.join("attachments")).unwrap();
        let link = d.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        std::fs::write(real.join("attachments").join(U1), b"x").unwrap();
        std::fs::write(real.join("attachments").join(U2), b"x").unwrap();
        // Stored as the canonical path (send validates and canonicalizes); swept through the link.
        let in_use: std::collections::HashSet<PathBuf> = [real.join("attachments").join(U1).canonicalize().unwrap()].into();
        assert_eq!(sweep(&link, &in_use, std::time::Duration::ZERO), 1);
        assert!(real.join("attachments").join(U1).exists() && !real.join("attachments").join(U2).exists());
    }

    /// A real (tiny) image of the given format.
    fn img(fmt: image::ImageFormat) -> Vec<u8> {
        let mut c = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([200, 10, 10]))).write_to(&mut c, fmt).unwrap();
        c.into_inner()
    }
    fn png() -> Vec<u8> {
        img(image::ImageFormat::Png)
    }

    #[test]
    fn content_that_is_not_an_image_is_refused() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(store(d.path(), b"not an image", "image/png").err(), Some("unsupported"));
        let fake = d.path().join("photo.jpg");
        std::fs::write(&fake, b"#!/bin/sh\necho hi").unwrap();
        assert_eq!(import_file(d.path(), &fake).err(), Some("unsupported"));
    }

    #[cfg(unix)]
    #[test]
    fn a_dropped_symlink_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("real.png");
        std::fs::write(&target, png()).unwrap();
        let link = d.path().join("photo.png");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(import_file(d.path(), &link).err(), Some("unsupported"));
    }

    #[test]
    fn a_forged_file_in_the_attachments_folder_is_refused_at_send() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("attachments");
        std::fs::create_dir_all(&dir).unwrap();
        let forged = dir.join("x.png");
        std::fs::write(&forged, b"secret text").unwrap();
        assert_eq!(validate(&[forged], d.path()).err(), Some("bad_attachment"));
    }

    #[test]
    fn an_outside_path_is_refused_when_the_folder_exists() {
        let d = tempfile::tempdir().unwrap();
        store(d.path(), &png(), "image/png").unwrap();
        let outside = d.path().join("secret.png");
        std::fs::write(&outside, png()).unwrap();
        assert_eq!(validate(&[outside], d.path()).err(), Some("bad_attachment"));
    }

    #[test]
    fn rejects_unsupported_types() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(store(d.path(), &png(), "image/svg+xml").err(), Some("unsupported"));
        assert_eq!(store(d.path(), &png(), "text/plain").err(), Some("unsupported"));
    }

    #[test]
    fn rejects_large_files() {
        let d = tempfile::tempdir().unwrap();
        let mut big = png();
        big.resize(MAX_BYTES + 1, 0);
        assert_eq!(store(d.path(), &big, "image/png").err(), Some("too_large"));
    }

    #[test]
    fn accepts_files_it_saved() {
        let d = tempfile::tempdir().unwrap();
        let p = store(d.path(), &png(), "image/png").unwrap();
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
        let real = store(d.path(), &png(), "image/png").unwrap();
        let link = d.path().join("attachments").join("link.png");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(validate(&[link], d.path()).err(), Some("bad_attachment"));
    }

    #[test]
    fn rejects_more_than_ten() {
        let d = tempfile::tempdir().unwrap();
        let p = store(d.path(), &png(), "image/png").unwrap();
        assert_eq!(validate(&vec![p; 11], d.path()).err(), Some("bad_attachment"));
    }

    #[test]
    fn dropped_image_files_are_copied_in() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("Photo.JPG");
        let jpg = img(image::ImageFormat::Jpeg);
        std::fs::write(&src, &jpg).unwrap();
        let (p, mime) = import_file(d.path(), &src).unwrap();
        assert_eq!(mime, "image/jpeg");
        // `import_file` returns the canonical path (`\\?\` on Windows, `/private/var` on macOS).
        assert!(p.starts_with(d.path().canonicalize().unwrap().join("attachments")), "{p:?}");
        assert_eq!(std::fs::read(p).unwrap(), jpg);
    }

    #[test]
    fn dropped_non_images_and_folders_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let txt = d.path().join("notes.txt");
        std::fs::write(&txt, "x").unwrap();
        assert_eq!(import_file(d.path(), &txt).err(), Some("unsupported"));
        assert_eq!(import_file(d.path(), d.path()).err(), Some("unsupported"));
        let big = d.path().join("big.png");
        let mut b = png();
        b.resize(MAX_BYTES + 1, 0);
        std::fs::write(&big, b).unwrap();
        assert_eq!(import_file(d.path(), &big).err(), Some("too_large"));
    }

    #[test]
    fn dropped_folders_and_other_files_become_references_and_take_no_image_room() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let work = d.path().join("work");
        std::fs::create_dir_all(work.join("src")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let txt = work.join("notes.txt");
        std::fs::write(&txt, "x").unwrap();
        let png_file = work.join("a.png");
        std::fs::write(&png_file, png()).unwrap();
        let (out, overflow) = import_paths(&data, &[work.join("src"), txt.clone(), png_file, work.join("missing")], 1);
        assert_eq!(overflow, 0);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].reference.as_ref().map(|r| (r.path.clone(), r.dir)), Some((work.join("src").display().to_string(), true)));
        assert_eq!(out[1].reference.as_ref().map(|r| (r.path.clone(), r.dir)), Some((txt.display().to_string(), false)));
        assert!(out[0].error.is_none() && out[1].error.is_none());
        assert!(out[2].path.is_some() && out[2].url.is_some() && out[2].reference.is_none(), "the image is still imported");
        assert_eq!(out[3].error.as_deref(), Some("unsupported"), "a path that does not exist is neither");
    }

    #[test]
    fn references_are_capped_and_images_still_overflow_by_room() {
        let d = tempfile::tempdir().unwrap();
        let files: Vec<PathBuf> = (0..MAX_REFERENCES + 5).map(|i| { let p = d.path().join(format!("f{i}.txt")); std::fs::write(&p, "x").unwrap(); p }).collect();
        let (out, _) = import_paths(d.path(), &files, 0);
        assert_eq!(out.iter().filter(|o| o.reference.is_some()).count(), MAX_REFERENCES);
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
    fn a_drop_imports_only_what_fits() {
        let d = tempfile::tempdir().unwrap();
        let srcs: Vec<PathBuf> = (0..5)
            .map(|i| {
                let p = d.path().join(format!("p{i}.png"));
                std::fs::write(&p, png()).unwrap();
                p
            })
            .collect();
        let (files, overflow) = import_paths(d.path(), &srcs, 2);
        assert_eq!((files.iter().filter(|f| f.path.is_some()).count(), overflow), (2, 3));
        assert_eq!(std::fs::read_dir(d.path().join("attachments")).unwrap().count(), 2, "nothing beyond the room is written");
    }

    #[test]
    fn paste_takes_the_clipboard_file_or_says_why_not() {
        assert_eq!(paste_plan(&Clip::Found(vec![0; 10], "image/png")), Plan::UseFile);
        assert_eq!(paste_plan(&Clip::Found(vec![0; MAX_BYTES + 1], "image/jpeg")), Plan::TooLarge);
        assert_eq!(paste_plan(&Clip::NoImageFile), Plan::Pixels);
        assert_eq!(paste_plan(&Clip::Unavailable), Plan::Nothing);
    }

    #[test]
    fn writes_under_attachments_dir() {
        let d = tempfile::tempdir().unwrap();
        let jpg = img(image::ImageFormat::Jpeg);
        let p = store(d.path(), &jpg, "image/jpeg").unwrap();
        assert!(p.starts_with(d.path().canonicalize().unwrap().join("attachments")), "{p:?}");
        assert_eq!(p.extension().unwrap(), "jpg");
        assert_eq!(std::fs::read(&p).unwrap(), jpg);
        let q = store(d.path(), &png(), "image/png").unwrap();
        assert_ne!(p, q, "each image gets its own file");
    }
}
