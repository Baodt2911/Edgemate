//! Start Edgemate at login. The one place that talks to the OS about it, so phase 5 only has to
//! look here. The webview has no permission for this: only Rust (the checked command) changes it.
use tauri::AppHandle;

/// Turn "start at login" on or off.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn apply(app: &AppHandle, enabled: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let l = app.autolaunch();
    if enabled { l.enable() } else { l.disable() }.map_err(|e| e.to_string())
}

/// Whether the OS will start Edgemate at login (None when it cannot say).
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn is_enabled(app: &AppHandle) -> Option<bool> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().ok()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn apply(_app: &AppHandle, _enabled: bool) -> Result<(), String> {
    Err("unsupported".into())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn is_enabled(_app: &AppHandle) -> Option<bool> {
    None
}
