//! Dock placement (filled in by the X11 dock task).
use tauri::{AppHandle, WebviewWindow};

pub fn before_show(_app: &AppHandle, _win: &WebviewWindow) {}
pub fn before_hide(_app: &AppHandle, _win: &WebviewWindow) {}
