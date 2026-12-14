pub mod agent;
pub mod attachments;
pub mod commands;
pub mod config;
pub mod files;
pub mod dock;
pub mod glass;
pub mod handoff;
pub mod history;
pub mod shell;

use config::AppConfig;
use std::sync::Mutex;
use tauri::{Manager, State};

pub struct AppState {
    pub config: Mutex<AppConfig>,
    /// Folders the user picked with the folder dialog (the webview may only name these).
    pub picked: Mutex<std::collections::HashSet<std::path::PathBuf>>,
}

fn config_dir(app: &tauri::AppHandle) -> std::path::PathBuf {
    app.path().app_config_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
}

fn primary_monitor_width(app: &tauri::AppHandle) -> u32 {
    app.primary_monitor().ok().flatten().map(|m| m.size().width).unwrap_or(1920)
}

#[tauri::command]
fn get_config(state: State<AppState>) -> AppConfig {
    state.config.lock().unwrap().clone()
}

#[tauri::command]
fn set_config(app: tauri::AppHandle, state: State<AppState>, cfg: AppConfig) -> Result<AppConfig, String> {
    let mut cfg = config::from_page(&state.config.lock().unwrap(), cfg);
    cfg.dock_width = config::clamp_width(cfg.dock_width, primary_monitor_width(&app));
    config::save(&config_dir(&app), &cfg).map_err(|e| e.to_string())?;
    *state.config.lock().unwrap() = cfg.clone();
    Ok(cfg)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| shell::on_second_instance(app, &args)))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(shell::nav_guard())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let cfg = config::load(&config_dir(app.handle()));
            let _ = std::fs::create_dir_all(&cfg.default_cwd);
            if let Some(w) = app.get_webview_window(shell::DOCK) {
                dock::prepare(&w);
            }
            #[cfg(target_os = "linux")]
            glass::watch_wallpaper(app.handle());
            app.manage(shell::HotkeyStatus::default());
            shell::setup_tray(app.handle(), &cfg)?;
            let _ = shell::register_hotkey(app.handle(), &cfg.hotkey_toggle);
            app.manage(attachments::Drops::default());
            app.manage(AppState { config: Mutex::new(cfg), picked: Mutex::new(Default::default()) });
            let mgr = std::sync::Arc::new(agent::manager::SessionManager::new(agent::launch::default_spec));
            commands::start_reaper(mgr.clone());
            commands::quit_on_signal(app.handle());
            app.manage(commands::Agents(mgr));
            app.manage(commands::Catalogs(std::sync::Arc::new(agent::catalog::CatalogStore::new(config_dir(app.handle()), agent::catalog::now_secs))));
            commands::refresh_all_catalogs(app.handle());
            Ok(())
        })
        .on_window_event(|win, ev| match ev {
            // Closing the dock window only hides it; Quit is the one exit path (it stops agents first).
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                shell::hide(win.app_handle());
            }
            // Native drag and drop: the OS hands over real file paths (HTML5 drops carry no files
            // on WebKitGTK). Images are copied in and sent to the page.
            tauri::WindowEvent::DragDrop(d) => {
                use tauri::Emitter;
                match d {
                    tauri::DragDropEvent::Enter { .. } | tauri::DragDropEvent::Over { .. } => {
                        let _ = win.emit("drag-state", true);
                    }
                    tauri::DragDropEvent::Leave => {
                        let _ = win.emit("drag-state", false);
                    }
                    // The page is told at once (it reserves the spot and blocks Send), then asks
                    // for the import with how many images still fit.
                    tauri::DragDropEvent::Drop { paths, .. } => {
                        let _ = win.emit("drag-state", false);
                        let count = paths.len();
                        let id = win.app_handle().state::<attachments::Drops>().add(paths.clone());
                        let _ = win.emit("files-dropping", serde_json::json!({ "id": id, "count": count }));
                    }
                    _ => {}
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![get_config, set_config, shell::hide_dock, shell::focus_dock, shell::dock_visible, shell::hotkey_error, glass::glass_background, commands::send_prompt, commands::cancel_prompt, commands::close_conversation, commands::agent_catalog, commands::refresh_catalog, commands::pick_folder, attachments::save_attachment, attachments::paste_image, attachments::import_drop, commands::search_files, commands::quit_app])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
