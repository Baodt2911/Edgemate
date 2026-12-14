pub mod agent;
pub mod attachments;
pub mod commands;
pub mod config;
pub mod files;
pub mod dock;
pub mod glass;
pub mod handoff;
pub mod history;
pub mod recorder;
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
            // The history: a store that cannot open is replaced in memory (degraded: nothing on disk
            // is cleaned up then).
            let data_dir = app.path().app_data_dir().ok().filter(|d| std::fs::create_dir_all(d).is_ok());
            let opened = data_dir.as_ref().and_then(|d| history::History::open(&d.join("history.sqlite")).ok());
            let degraded = opened.is_none();
            let history = std::sync::Arc::new(match opened {
                Some(h) => h,
                None => history::History::open_in_memory().expect("in-memory history"),
            });
            commands::startup_sweep(data_dir.as_deref(), &history, degraded, std::time::Duration::from_secs(24 * 3600));
            let recorder = std::sync::Arc::new(recorder::Recorder::new(history.clone(), Default::default()));
            commands::start_flusher(app.handle().clone(), recorder.clone());
            app.manage(commands::Hist { history, recorder: recorder.clone(), degraded, files: Default::default(), requests: Default::default() });
            app.manage(AppState { config: Mutex::new(cfg), picked: Mutex::new(Default::default()) });
            // Catalog probes share the chats' process slots (and wait for one when every slot answers).
            let catalogs = std::sync::Arc::new(agent::catalog::CatalogStore::new(config_dir(app.handle()), agent::catalog::now_secs));
            let kick = catalogs.clone();
            let mgr = std::sync::Arc::new(
                agent::manager::SessionManager::new(agent::launch::default_spec)
                    .with_observer(commands::observer(app.handle().clone(), recorder))
                    // Whenever room may have appeared, waiting probes get their turn.
                    .with_on_free(std::sync::Arc::new(move || kick.kick())),
            );
            {
                let m = mgr.clone();
                catalogs.set_gate(std::sync::Arc::new(move || m.probe_permit().map(|p| Box::new(p) as Box<dyn std::any::Any + Send>)));
            }
            commands::start_reaper(mgr.clone());
            commands::start_cleanup(app.handle().clone());
            commands::quit_on_signal(app.handle());
            app.manage(commands::Agents(mgr));
            app.manage(commands::Catalogs(catalogs));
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
        .invoke_handler(tauri::generate_handler![get_config, set_config, shell::hide_dock, shell::focus_dock, shell::dock_visible, shell::hotkey_error, glass::glass_background, commands::send_prompt, commands::cancel_prompt, commands::list_conversations, commands::load_conversation, commands::open_conversation, commands::switch_agent, commands::set_choice, commands::delete_conversation, commands::delete_all_conversations, commands::image_data, commands::agent_catalog, commands::refresh_catalog, commands::pick_folder, attachments::save_attachment, attachments::paste_image, attachments::import_drop, commands::search_files, commands::quit_app])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
