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

fn gsettings(schema: &str, key: &str) -> Option<String> {
    let out = std::process::Command::new("gsettings").args(["get", schema, key]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Current wallpaper URI and fit mode (Cinnamon, then GNOME).
pub fn current_wallpaper() -> Option<(String, FitMode)> {
    for schema in ["org.cinnamon.desktop.background", "org.gnome.desktop.background"] {
        if let (Some(uri), Some(opt)) = (gsettings(schema, "picture-uri"), gsettings(schema, "picture-options")) {
            let uri = uri.trim_matches('\'').to_string();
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
    blurred.save(&out).ok()?;
    Some(out)
}

/// Data URL of the blurred background for the current dock rect, or None (solid fallback).
/// Runs off the main thread: gsettings + image decode/blur can take hundreds of ms.
#[tauri::command]
pub async fn glass_background(app: tauri::AppHandle) -> Option<String> {
    use base64::Engine;
    use tauri::Manager;
    let dock = (*crate::dock::CURRENT.lock().ok()?)?;
    let m = app.primary_monitor().ok().flatten()?;
    let screen = (m.position().x as u32 + m.size().width, m.position().y as u32 + m.size().height);
    let dir = app.path().app_cache_dir().ok()?;
    tauri::async_runtime::spawn_blocking(move || {
        let (uri, mode) = current_wallpaper()?;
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
}
