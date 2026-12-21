//! Linux glass: blur the part of the desktop wallpaper that sits behind the dock.
use crate::dock::geometry::Rect;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FitMode {
    Zoom,
    Scaled,
    Centered,
    Stretched,
    Spanned,
    Wallpaper,
}

/// Parse a gsettings `picture-options` value such as `'zoom'`.
pub fn parse_options(s: &str) -> Option<FitMode> {
    match s.trim().trim_matches('\'').trim_matches('"') {
        "zoom" => Some(FitMode::Zoom),
        "scaled" => Some(FitMode::Scaled),
        "centered" => Some(FitMode::Centered),
        "stretched" => Some(FitMode::Stretched),
        "spanned" => Some(FitMode::Spanned),
        "wallpaper" => Some(FitMode::Wallpaper),
        _ => None,
    }
}

/// Rectangle of the image (in image pixels) shown behind `dock` (screen pixels).
pub fn crop_rect(img_w: u32, img_h: u32, screen_w: u32, screen_h: u32, mode: FitMode, dock: Rect) -> Option<Rect> {
    let (iw, ih, sw, sh) = (img_w as f64, img_h as f64, screen_w as f64, screen_h as f64);
    if iw <= 0.0 || ih <= 0.0 {
        return None;
    }
    let (sx, sy) = match mode {
        FitMode::Zoom | FitMode::Spanned => {
            let s = (sw / iw).max(sh / ih);
            (s, s)
        }
        FitMode::Scaled => {
            let s = (sw / iw).min(sh / ih);
            (s, s)
        }
        FitMode::Centered => (1.0, 1.0),
        FitMode::Stretched => (sw / iw, sh / ih),
        FitMode::Wallpaper => return None,
    };
    let (ox, oy) = ((sw - iw * sx) / 2.0, (sh - ih * sy) / 2.0);
    // If the image does not cover the whole dock (letterbox margins), fall back to solid glass.
    let covers = ox <= dock.x as f64 + 0.5
        && oy <= dock.y as f64 + 0.5
        && ox + iw * sx >= (dock.x as f64 + dock.w as f64) - 0.5
        && oy + ih * sy >= (dock.y as f64 + dock.h as f64) - 0.5;
    if !covers {
        return None;
    }
    let x0 = ((dock.x as f64 - ox) / sx).max(0.0);
    let y0 = ((dock.y as f64 - oy) / sy).max(0.0);
    let x1 = ((dock.x as f64 + dock.w as f64 - ox) / sx).min(iw);
    let y1 = ((dock.y as f64 + dock.h as f64 - oy) / sy).min(ih);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (x, y) = (x0.round(), y0.round());
    Some(Rect { x: x as i32, y: y as i32, w: ((x1 - x0).round() as u32).max(1), h: ((y1 - y0).round() as u32).max(1) })
}

/// Local path of a `file://` URI, percent-decoded (spaces, non-ASCII names).
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() + 0 && i + 2 <= bytes.len() - 1 {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

/// Screen size and dock rect to crop against: monitor-local for per-monitor fits,
/// root coordinates for a spanned wallpaper.
pub fn glass_source(monitor: Rect, root: (u32, u32), mode: FitMode, dock: Rect) -> ((u32, u32), Rect) {
    if mode == FitMode::Spanned {
        (root, dock)
    } else {
        ((monitor.w, monitor.h), Rect { x: dock.x - monitor.x, y: dock.y - monitor.y, w: dock.w, h: dock.h })
    }
}

/// True when the current work area ends at or before the dock's left edge.
fn strut_honoured(p: &crate::dock::Placement) -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::dock::x11::workarea().is_some_and(|wa| wa.x + wa.w as i32 <= p.rect.x + 1)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = p;
        false
    }
}

pub(crate) fn gsettings(schema: &str, key: &str) -> Option<String> {
    let out = std::process::Command::new("gsettings").args(["get", schema, key]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

const BACKGROUND_SCHEMAS: [&str; 2] = ["org.cinnamon.desktop.background", "org.gnome.desktop.background"];

/// The background schemas to watch: only those installed (creating GSettings for a missing schema aborts).
pub fn watch_schemas(installed: impl Fn(&str) -> bool) -> Vec<&'static str> {
    BACKGROUND_SCHEMAS.into_iter().filter(|s| installed(s)).collect()
}

/// Keys whose change means the glass must be rebuilt.
pub fn is_wallpaper_key(key: &str) -> bool {
    key.starts_with("picture-uri") || key == "picture-options"
}

/// Emit `wallpaper-changed` as soon as the desktop wallpaper changes (no polling).
/// Must run on the main thread (GLib main loop); the watchers live as long as the app.
#[cfg(target_os = "linux")]
pub fn watch_wallpaper(app: &tauri::AppHandle) {
    use gtk::gio::{self, prelude::*};
    use tauri::Emitter;
    let Some(src) = gio::SettingsSchemaSource::default() else { return };
    for name in watch_schemas(|s| src.lookup(s, true).is_some()) {
        let Some(schema) = src.lookup(name, true) else { continue };
        let settings = gio::Settings::new(name);
        let app = app.clone();
        settings.connect_changed(None, move |_, key| {
            if is_wallpaper_key(key) {
                let _ = app.emit("wallpaper-changed", ());
            }
        });
        // GSettings only reports changes of keys that were read once after connecting.
        for key in ["picture-uri", "picture-uri-dark", "picture-options"] {
            if schema.has_key(key) {
                let _ = settings.value(key);
            }
        }
        std::mem::forget(settings);
    }
    // GNOME shows picture-uri-dark when the dark style is on: switching style changes the wallpaper.
    if let Some(schema) = src.lookup("org.gnome.desktop.interface", true).filter(|s| s.has_key("color-scheme")) {
        let settings = gio::Settings::new("org.gnome.desktop.interface");
        let app = app.clone();
        settings.connect_changed(Some("color-scheme"), move |_, _| {
            let _ = app.emit("wallpaper-changed", ());
        });
        let _ = settings.value("color-scheme");
        drop(schema);
        std::mem::forget(settings);
    }
}

/// The wallpaper shown: the dark variant when the desktop prefers a dark style and one is set.
pub fn pick_uri<'a>(light: &'a str, dark: Option<&'a str>, prefer_dark: bool) -> &'a str {
    match dark {
        Some(d) if prefer_dark && !d.is_empty() => d,
        _ => light,
    }
}

/// Current wallpaper URI and fit mode (Cinnamon, then GNOME).
pub fn current_wallpaper() -> Option<(String, FitMode)> {
    for schema in BACKGROUND_SCHEMAS {
        if let (Some(uri), Some(opt)) = (gsettings(schema, "picture-uri"), gsettings(schema, "picture-options")) {
            let dark = gsettings(schema, "picture-uri-dark").map(|d| d.trim_matches('\'').to_string());
            let prefer_dark = gsettings("org.gnome.desktop.interface", "color-scheme").is_some_and(|v| v.contains("prefer-dark"));
            let uri = pick_uri(uri.trim_matches('\''), dark.as_deref(), prefer_dark).to_string();
            if !uri.is_empty() {
                return Some((uri, parse_options(&opt)?));
            }
        }
    }
    None
}

/// Crop, resize to the dock size, blur, and cache as JPEG. Any failure → None.
pub fn build_from(uri: &str, mode: FitMode, dock: Rect, screen: (u32, u32), out_dir: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let path = uri_to_path(uri)?;
    let mtime = std::fs::metadata(&path).ok()?.modified().ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (uri, mtime, mode, dock.x, dock.y, dock.w, dock.h, screen).hash(&mut h);
    let out = out_dir.join(format!("glass-{:016x}.jpg", h.finish()));
    if out.exists() {
        return Some(out);
    }
    let img = image::open(&path).ok()?;
    let c = crop_rect(img.width(), img.height(), screen.0, screen.1, mode, dock)?;
    let part = img.crop_imm(c.x as u32, c.y as u32, c.w, c.h);
    let small = part.resize_exact((dock.w / 2).max(1), (dock.h / 2).max(1), image::imageops::FilterType::Triangle);
    let blurred = image::imageops::blur(&small.to_rgb8(), 12.0);
    std::fs::create_dir_all(out_dir).ok()?;
    // Write under a unique name and rename: a reader never sees a half-written file, and an
    // interrupted write never becomes a cache hit.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = out_dir.join(format!(".glass-{:016x}-{}-{n}.tmp", h.finish(), std::process::id()));
    if blurred.save_with_format(&tmp, image::ImageFormat::Jpeg).is_err() || std::fs::rename(&tmp, &out).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    Some(out)
}

/// Apply (or query) the dock's glass mode on the main thread.
#[tauri::command]
pub async fn glass_mode(app: tauri::AppHandle) -> crate::dock::platform::GlassMode {
    use crate::dock::platform::GlassMode;
    use tauri::Manager;
    #[cfg(target_os = "linux")]
    let _ = tokio::task::spawn_blocking(crate::dock::blur::probe_cinnamon).await;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let h = app.clone();
    if app
        .run_on_main_thread(move || {
            let mode = h
                .get_webview_window(crate::shell::DOCK)
                .map(|w| crate::dock::platform().glass(&w))
                .unwrap_or(GlassMode::Solid);
            let _ = tx.send(mode);
        })
        .is_err()
    {
        return GlassMode::Solid;
    }
    rx.await.unwrap_or(GlassMode::Solid)
}

/// Data URL of the blurred background for the current dock rect, or None (solid fallback).
/// Runs off the main thread: gsettings + image decode/blur can take hundreds of ms.
#[tauri::command]
pub async fn glass_background(app: tauri::AppHandle) -> Option<String> {
    use base64::Engine;
    use tauri::Manager;
    let p = (*crate::dock::CURRENT.lock().ok()?)?;
    // Only when the WM honours the strut is nothing but wallpaper behind the dock. The WM may
    // update the work area a moment after the strut is set: retry briefly while still shown.
    if !p.reserved {
        return None;
    }
    let mut honoured = strut_honoured(&p);
    for _ in 0..10 {
        if honoured {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let still = crate::dock::CURRENT.lock().ok().and_then(|c| *c).is_some_and(|c| c.rect == p.rect && c.reserved);
        if !still {
            return None;
        }
        honoured = strut_honoured(&p);
    }
    if !honoured {
        return None;
    }
    let dir = app.path().app_cache_dir().ok()?;
    tauri::async_runtime::spawn_blocking(move || {
        let (uri, mode) = current_wallpaper()?;
        let (screen, dock) = glass_source(p.monitor, p.screen, mode, p.rect);
        let file = build_from(&uri, mode, dock, screen, &dir)?;
        let bytes = std::fs::read(file).ok()?;
        Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::geometry::Rect;

    #[test]
    fn zoom_crop() {
        let d = Rect { x: 1500, y: 0, w: 420, h: 1044 };
        assert_eq!(crop_rect(3840, 2160, 1920, 1080, FitMode::Zoom, d), Some(Rect { x: 3000, y: 0, w: 840, h: 2088 }));
    }

    #[test]
    fn zoom_crop_tall_image_centers_vertically() {
        let d = Rect { x: 1500, y: 0, w: 420, h: 1044 };
        assert_eq!(crop_rect(1080, 1920, 1920, 1080, FitMode::Zoom, d), Some(Rect { x: 844, y: 656, w: 236, h: 587 }));
    }

    #[test]
    fn stretched_crop() {
        let d = Rect { x: 1500, y: 0, w: 420, h: 1080 };
        assert_eq!(crop_rect(1000, 500, 1920, 1080, FitMode::Stretched, d), Some(Rect { x: 781, y: 0, w: 219, h: 500 }));
    }

    #[test]
    fn unknown_options_is_none() {
        assert_eq!(parse_options("'mosaic'"), None);
        assert_eq!(parse_options("'zoom'"), Some(FitMode::Zoom));
        assert_eq!(crop_rect(100, 100, 1920, 1080, FitMode::Wallpaper, Rect { x: 0, y: 0, w: 10, h: 10 }), None);
    }

    #[test]
    fn letterboxed_wallpaper_falls_back() {
        // A scaled 1000x1000 image on 1920x1080 leaves side margins where the dock sits.
        let d = Rect { x: 1500, y: 0, w: 420, h: 1044 };
        assert_eq!(crop_rect(1000, 1000, 1920, 1080, FitMode::Scaled, d), None);
    }

    #[test]
    fn source_rect_is_monitor_local_for_offset_monitors() {
        let monitor = Rect { x: 1920, y: 0, w: 1920, h: 1080 };
        let dock = Rect { x: 3420, y: 0, w: 420, h: 1080 };
        assert_eq!(glass_source(monitor, (3840, 1080), FitMode::Zoom, dock), ((1920, 1080), Rect { x: 1500, y: 0, w: 420, h: 1080 }));
        assert_eq!(glass_source(monitor, (3840, 1080), FitMode::Spanned, dock), ((3840, 1080), dock));
    }

    #[test]
    fn file_uri_is_percent_decoded() {
        assert_eq!(uri_to_path("file:///home/a/My%20Wall%C3%A9.png"), Some(std::path::PathBuf::from("/home/a/My Wallé.png")));
        assert_eq!(uri_to_path("https://x/y.png"), None);
    }

    #[test]
    fn build_without_wallpaper_is_none() {
        let out = tempfile::tempdir().unwrap();
        let r = build_from("file:///definitely/missing.png", FitMode::Zoom, Rect { x: 1500, y: 0, w: 420, h: 1040 }, (1920, 1080), out.path());
        assert!(r.is_none());
    }

    #[test]
    fn watches_only_installed_background_schemas() {
        let only_gnome = |s: &str| s == "org.gnome.desktop.background";
        assert_eq!(watch_schemas(only_gnome), vec!["org.gnome.desktop.background"]);
        assert_eq!(watch_schemas(|_| true).len(), 2);
        assert!(watch_schemas(|_| false).is_empty());
    }

    #[test]
    fn only_wallpaper_keys_trigger_a_refresh() {
        assert!(is_wallpaper_key("picture-uri"));
        assert!(is_wallpaper_key("picture-uri-dark"));
        assert!(is_wallpaper_key("picture-options"));
        assert!(!is_wallpaper_key("primary-color"));
        assert!(!is_wallpaper_key("slideshow-delay"));
    }

    #[test]
    fn dark_wallpaper_only_when_dark_style_is_preferred() {
        assert_eq!(pick_uri("file:///l.jpg", Some("file:///d.jpg"), true), "file:///d.jpg");
        assert_eq!(pick_uri("file:///l.jpg", Some("file:///d.jpg"), false), "file:///l.jpg");
        assert_eq!(pick_uri("file:///l.jpg", Some(""), true), "file:///l.jpg");
        assert_eq!(pick_uri("file:///l.jpg", None, true), "file:///l.jpg");
    }

    #[test]
    fn concurrent_builds_never_publish_a_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("wall.png");
        image::RgbImage::from_fn(1600, 1000, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 90])).save(&src).unwrap();
        let uri = format!("file://{}", src.display());
        let out = dir.path().join("cache");
        let dock = Rect { x: 1180, y: 0, w: 420, h: 1000 };
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let (uri, out) = (uri.clone(), out.clone());
                std::thread::spawn(move || build_from(&uri, FitMode::Zoom, dock, (1600, 1000), &out))
            })
            .collect();
        for h in handles {
            let f = h.join().unwrap().expect("built");
            assert!(image::open(&f).is_ok(), "a caller got an unreadable image");
        }
        let names: Vec<String> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), 1, "temporary files left behind: {names:?}");
    }
}
