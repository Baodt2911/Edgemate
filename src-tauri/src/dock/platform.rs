//! Per-OS dock platform interface and glass mode contract.
use super::geometry::Rect;
use serde::Serialize;
use tauri::{AppHandle, WebviewWindow};

/// What kind of glass backdrop is active for the dock window.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GlassMode {
    /// Blurred wallpaper image cropped behind the dock (Linux without a compositor blur).
    Image,
    /// Native OS vibrancy / Acrylic over a transparent window (Windows 11 22H2+, macOS), or a
    /// Linux compositor blurring the transparent window (KWin, Blur Cinnamon; see `dock::blur`).
    Native,
    /// Solid dark background (fallback when native glass is unavailable).
    Solid,
}

pub trait DockPlatform: Send + Sync {
    fn prepare(&self, app: &AppHandle, win: &WebviewWindow);
    /// Shows, places, reserves (if supported), and focuses the dock.
    fn show(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32) -> Option<Rect>;
    /// Releases any edge reservation and hides the dock.
    fn hide(&self, app: &AppHandle, win: &WebviewWindow);
    fn focus(&self, win: &WebviewWindow);
    fn resize(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32, final_commit: bool) -> Option<Rect>;
    /// Synchronous cleanup before exiting (releases edge reservation).
    fn quit(&self, app: &AppHandle, win: &WebviewWindow);
    /// `(work_area, monitor, scale)` of the primary monitor, in physical pixels, top-left origin.
    fn work_area(&self, app: &AppHandle) -> Option<(Rect, Rect, f64)>;
    /// Apply native glass (when applicable) and report the active mode.
    fn glass(&self, win: &WebviewWindow) -> GlassMode;
    fn dialog_begin(&self, win: &WebviewWindow);
    fn dialog_end(&self, win: &WebviewWindow);
}
