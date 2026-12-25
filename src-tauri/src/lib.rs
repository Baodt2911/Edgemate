pub mod agent;
pub mod attachments;
pub mod autostart;
pub mod commands;
mod recovery;
pub mod config;
pub mod context;
pub mod files;
pub mod dock;
pub mod glass;
pub mod handoff;
pub mod local_file;
pub mod history;
pub mod notify;
pub mod platform;
pub mod private_dir;
pub mod provider;
pub mod quota;
pub mod recorder;
pub mod shell;
pub mod terminal;
pub mod updater;

use config::AppConfig;
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};

pub struct AppState {
    pub config: Mutex<AppConfig>,
    /// Folders the user picked with the folder dialog (the webview may only name these).
    pub picked: Mutex<std::collections::HashSet<std::path::PathBuf>>,
}

pub(crate) fn config_dir(app: &tauri::AppHandle) -> std::path::PathBuf {
    app.path().app_config_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
}

#[tauri::command]
fn get_config(state: State<AppState>) -> AppConfig {
    state.config.lock().unwrap().clone()
}

#[tauri::command]
fn default_hotkeys() -> config::DefaultHotkeys {
    config::default_hotkeys(platform::Os::current())
}

/// The only code that saves the config and announces it. The change reaches memory only after the
/// save succeeded; a failed save returns `Err` and changes nothing.
pub(crate) fn commit_config(app: &tauri::AppHandle, f: impl FnOnce(&mut AppConfig)) -> Result<AppConfig, String> {
    let state = app.state::<AppState>();
    let new = {
        let mut cur = state.config.lock().unwrap();
        let mut next = cur.clone();
        f(&mut next);
        config::save(&config_dir(app), &next).map_err(|e| e.to_string())?;
        *cur = next.clone();
        next
    };
    let _ = app.emit("config-updated", &new);
    Ok(new)
}

#[tauri::command]
fn set_config(app: tauri::AppHandle, cfg: config::ConfigPatch) -> Result<AppConfig, String> {
    #[cfg(target_os = "macos")]
    let push = cfg.mac_push_windows;
    let new = commit_config(&app, |c| *c = config::apply_patch(c, cfg))?;
    // The switch acts at once on a dock that is showing (windows are put back, or pushed aside).
    #[cfg(target_os = "macos")]
    if let Some(on) = push {
        let h = app.clone();
        let _ = app.run_on_main_thread(move || dock::macos::set_push_enabled(&h, on));
    }
    Ok(new)
}

/// The agent used last (the dock opens with it unless a default agent is set).
#[tauri::command]
fn set_last_agent(app: tauri::AppHandle, agent: config::AgentKind) -> Result<AppConfig, String> {
    commit_config(&app, |c| c.last_agent = agent)
}

/// An agent's permission mode (Settings → Provider). Only a mode its CLI supports is taken; it
/// applies to that agent's sessions started afterwards.
#[tauri::command]
fn set_permission(app: tauri::AppHandle, agent: config::AgentKind, mode: config::PermissionMode) -> Result<AppConfig, String> {
    if !config::modes_for(agent).contains(&mode) {
        return Err("invalid".into());
    }
    let cfg = commit_config(&app, |c| {
        c.permissions.set(agent, mode);
    })?;
    // Live sessions of that agent take it from their next turn (no new chat needed).
    app.state::<commands::Agents>().0.set_permission(agent, mode);
    Ok(cfg)
}

/// The model and thinking level chosen for an agent.
#[tauri::command]
fn set_agent_choice(app: tauri::AppHandle, agent: config::AgentKind, model: String, effort: Option<String>) -> Result<AppConfig, String> {
    if !config::choice_is_sane(&model, effort.as_deref()) {
        return Err("invalid".into());
    }
    commit_config(&app, |c| {
        c.choices.insert(agent, config::Choice { model, effort });
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    agent::process::init();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| shell::on_second_instance(app, &args)))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(shell::nav_guard())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // Rust-only: no webview permission is granted for it.
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        // Rust-only as well: the page reaches updates through `updater::*` commands.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let cfg = config::load(&config_dir(app.handle()));
            let _ = std::fs::create_dir_all(&cfg.default_cwd);
            if let Some(w) = app.get_webview_window(shell::DOCK) {
                dock::prepare(app.handle(), &w);
            }
            #[cfg(target_os = "linux")]
            glass::watch_wallpaper(app.handle());
            app.manage(recovery::Shared::default());
            app.manage(shell::HotkeyStatus::default());
            app.manage(notify::Notifier::default());
            shell::setup_tray(app.handle(), &cfg)?;
            let _ = shell::register_hotkey(app.handle(), &cfg.hotkey_toggle);
            app.manage(attachments::Drops::default());
            // The history: a store that cannot open is replaced in memory (degraded: nothing on disk
            // is cleaned up then).
            // Edgemate's folders hold the history and caches: private to the user (0700 on Unix).
            let data_dir = app.path().app_data_dir().ok().filter(|d| private_dir::make_private(d).is_ok());
            // Only the real config folder (never the '.' fallback of `config_dir`).
            if let Ok(d) = app.path().app_config_dir() {
                let _ = private_dir::make_private(&d);
            }
            if let Some(d) = &data_dir {
                terminal::set_login_dir(d.join("login"));
                private_dir::set_neutral_dir(d.join("run"));
            }
            agent::login_path::start();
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
            app.manage(AppState { config: Mutex::new(cfg.clone()), picked: Mutex::new(Default::default()) });
            // The OS may have been changed behind our back: the setting follows it. The tray follows the language.
            let mut synced = cfg.clone();
            if commands::sync_autostart(&mut synced, autostart::is_enabled(app.handle())) {
                let _ = commit_config(app.handle(), |c| c.autostart = synced.autostart);
            }
            shell::follow_language(app.handle(), &cfg);
            // Catalog probes share the chats' process slots (and wait for one when every slot answers).
            // A Codex catalog probe also reads the account and limits (one process for all three).
            let quotas = std::sync::Arc::new(quota::QuotaStore::new(config_dir(app.handle())));
            let providers = provider::ProviderManager::new(std::sync::Arc::new(provider::default_oneshot));
            let catalogs = std::sync::Arc::new(
                agent::catalog::CatalogStore::new(config_dir(app.handle()), agent::catalog::now_secs)
                    .with_extras(commands::codex_extras_sink(app.handle().clone(), quotas.clone(), providers.clone())),
            );
            let windows = std::sync::Arc::new(context::ContextWindows::new(config_dir(app.handle())));
            // The probe hub needs the manager's slots and the manager needs to kick the hub: it is
            // filled in once the gate exists.
            let hub_cell: std::sync::Arc<std::sync::OnceLock<std::sync::Arc<agent::probe::ProbeHub>>> = Default::default();
            let (kick_catalogs, kick_hub) = (catalogs.clone(), hub_cell.clone());
            let mgr = std::sync::Arc::new(
                agent::manager::SessionManager::new({
                    // Each session starts with its agent's permission mode as set now; a live
                    // session keeps the one it started with.
                    let h = app.handle().clone();
                    move |k| agent::launch::spec_for(k, h.state::<AppState>().config.lock().unwrap().permissions.of(k))
                })
                    .with_telemetry(commands::telemetry_sink(app.handle().clone(), recorder.clone(), windows, quotas.clone()))
                    .with_observer(commands::observer(app.handle().clone(), recorder))
                    // Whenever room may have appeared, waiting probes get their turn.
                    .with_on_free(std::sync::Arc::new(move || match kick_hub.get() {
                        Some(h) => h.kick(),
                        None => kick_catalogs.kick(),
                    })),
            );
            let gate: agent::catalog::Gate = {
                let m = mgr.clone();
                std::sync::Arc::new(move || m.probe_permit().map(|p| Box::new(p) as Box<dyn std::any::Any + Send>))
            };
            catalogs.set_gate(gate.clone());
            let hub = agent::probe::ProbeHub::new(gate, catalogs.clone());
            let _ = hub_cell.set(hub.clone());
            commands::start_reaper(mgr.clone());
            commands::start_cleanup(app.handle().clone());
            commands::quit_on_signal(app.handle());
            app.manage(commands::Agents(mgr));
            app.manage(commands::Catalogs(catalogs.clone()));
            app.manage(commands::Quotas(quotas));
            app.manage(updater::Updates::default());
            updater::start(app.handle().clone());
            app.manage(commands::Probes(hub));
            {
                let (emit_app, plan_catalogs, probe_app, changed_app) = (app.handle().clone(), catalogs.clone(), app.handle().clone(), app.handle().clone());
                providers.set_hooks(provider::Hooks {
                    emit: Some(std::sync::Arc::new(move |s| {
                        let _ = emit_app.emit("provider-updated", s);
                        commands::on_provider_status(&emit_app, s);
                    })),
                    plan_of: Some(std::sync::Arc::new(move |a| plan_catalogs.plan_of(a))),
                    probe_codex: Some(std::sync::Arc::new(move || commands::request_codex_probe(&probe_app))),
                    changed: Some(std::sync::Arc::new(move |a| commands::agent_changed(&changed_app, a))),
                });
            }
            // Sign-in URLs are opened from here only, and only after the provider checked them.
            let (open_app, clear_app) = (app.handle().clone(), app.handle().clone());
            let providers = providers.with_opener(std::sync::Arc::new(move |url: &str| {
                use tauri_plugin_opener::OpenerExt;
                let _ = open_app.opener().open_url(url, None::<&str>);
            }));
            providers.set_control(std::sync::Arc::new(provider::AgentControl {
                mgr: app.state::<commands::Agents>().0.clone(),
                hub: app.state::<commands::Probes>().0.clone(),
                catalogs: catalogs.clone(),
                quotas: app.state::<commands::Quotas>().0.clone(),
                stop_wait: None,
                on_cleared: std::sync::Arc::new(move |a| {
                    let q = clear_app.state::<commands::Quotas>().0.get(a, 0);
                    let _ = clear_app.emit("quota-updated", q);
                }),
            }));
            app.manage(commands::Providers(providers));
            commands::start_quota_timer(app.handle().clone());
            commands::refresh_all_catalogs(app.handle());
            if shell::wants_toggle(&std::env::args().collect::<Vec<_>>()) {
                shell::show(app.handle());
            }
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
        .invoke_handler(tauri::generate_handler![recovery::recovery_ready, recovery::begin_recovery, recovery::save_recovery, get_config, default_hotkeys, set_config, set_last_agent, set_agent_choice, set_permission, shell::hide_dock, shell::focus_dock, shell::dock_visible, shell::hotkey_error, glass::glass_background, glass::glass_mode, commands::send_prompt, commands::steer_prompt, commands::cancel_prompt, commands::list_conversations, commands::load_conversation, commands::open_conversation, commands::switch_agent, commands::set_choice, commands::rename_conversation, commands::delete_conversation, commands::delete_all_conversations, commands::image_data, commands::agent_catalog, commands::refresh_catalog, commands::pick_folder, attachments::save_attachment, attachments::paste_image, attachments::import_drop, commands::search_files, commands::open_local_file, commands::context_of, commands::quota_state, commands::quota_states, commands::refresh_quota, commands::provider_status, commands::refresh_provider, commands::login, commands::cancel_login, commands::logout, commands::open_cli_terminal, commands::answer_approval, commands::pending_approvals, commands::set_hotkey, commands::set_autostart, commands::choose_default_folder, commands::quit_app, commands::install_hint, commands::mac_push_status, commands::open_accessibility_settings, dock::dock_bounds, dock::set_dock_width, dock::set_dock_collapsed, dock::dock_collapsed, updater::update_state, updater::check_update, updater::install_update])
        .build(shell::release_context(tauri::generate_context!()))
        .expect("error while building tauri application")
        .run(|app, ev| {
            if let tauri::RunEvent::ExitRequested { code, api, .. } = ev {
                if commands::exit_action(code) == commands::ExitAction::Quit {
                    api.prevent_exit();
                    commands::quit(app, false);
                }
            }
        });
}
