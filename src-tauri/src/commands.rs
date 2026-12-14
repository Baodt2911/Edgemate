//! Chat commands: prompts go to the SessionManager, events come back as `agent-event`.
use crate::agent::manager::SessionManager;
use crate::agent::catalog::{self, Catalog, CatalogStore};
use crate::agent::launch::default_spec;
use crate::agent::{Prompt, SkillRef};
use crate::config::AgentKind;
use crate::AppState;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct Agents(pub Arc<SessionManager>);
pub struct Catalogs(pub Arc<CatalogStore>);

/// Probe `agent`'s CLI in the background (one probe per agent at a time); emits `catalog-updated`.
fn refresh(app: &AppHandle, agent: AgentKind) {
    let store = app.state::<Catalogs>().0.clone();
    if !store.begin(agent) {
        return;
    }
    let cwd = app.state::<AppState>().config.lock().unwrap().default_cwd.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let c = catalog::fetch(&default_spec(agent), &cwd, std::time::Duration::from_secs(20)).await;
        store.put(c);
        store.end(agent);
        let _ = app.emit("catalog-updated", agent);
    });
}

pub fn refresh_all_catalogs(app: &AppHandle) {
    for a in [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude] {
        refresh(app, a);
    }
}

/// The cached catalog (Loading at first); a stale or failed one is refreshed in the background.
#[tauri::command]
pub fn agent_catalog(app: AppHandle, catalogs: State<Catalogs>, agent: AgentKind) -> Catalog {
    let (c, due) = catalogs.0.get(agent);
    if due {
        refresh(&app, agent);
    }
    c
}

#[tauri::command]
pub fn refresh_catalog(app: AppHandle, agent: AgentKind) {
    refresh(&app, agent);
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn send_prompt(
    app: AppHandle,
    agents: State<Agents>,
    state: State<AppState>,
    conv_id: String,
    agent: AgentKind,
    text: String,
    cwd: Option<String>,
    images: Option<Vec<String>>,
    skills: Option<Vec<SkillRef>>,
    model: Option<String>,
    effort: Option<String>,
) -> Result<u64, String> {
    let prompt = Prompt {
        text,
        images: images.unwrap_or_default().into_iter().map(PathBuf::from).collect(),
        skills: skills.unwrap_or_default(),
        model,
        effort,
    };
    let cwd = cwd.map(PathBuf::from).unwrap_or_else(|| state.config.lock().unwrap().default_cwd.clone());
    let mgr = agents.0.clone();
    // Reserve the turn before returning so Stop can always reach it.
    // A rejected send is answered to its caller only; the running turn is untouched.
    let Ok(turn) = mgr.reserve(&conv_id) else {
        return Err("busy".into());
    };
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let forward = {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                while let Some(ev) = rx.recv().await {
                    let _ = app.emit("agent-event", ev);
                }
            })
        };
        mgr.run_reserved(&conv_id, agent, cwd, prompt, tx).await;
        let _ = forward.await;
    });
    Ok(turn)
}

#[tauri::command]
pub async fn cancel_prompt(agents: State<'_, Agents>, conv_id: String, turn_id: Option<u64>) -> Result<(), String> {
    match turn_id {
        Some(t) => {
            agents.0.cancel_turn(&conv_id, t).await;
        }
        None => agents.0.cancel(&conv_id).await,
    }
    Ok(())
}

/// The user started a new chat: the old one can never be reached again, so stop its agent.
#[tauri::command]
pub async fn close_conversation(agents: State<'_, Agents>, conv_id: String) -> Result<(), String> {
    agents.0.forget(&conv_id).await;
    Ok(())
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    app.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())
}

static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Stop every agent and wait until their processes are gone, then exit.
/// Used by the in-app menu and the tray; repeated calls are ignored.
pub fn quit(app: &AppHandle) {
    if QUITTING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let mgr = app.state::<Agents>().0.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        mgr.shutdown_all().await;
        app.exit(0);
    });
}

/// SIGTERM, SIGINT (Ctrl+C in the terminal) and SIGHUP take the same clean path as Quit.
/// (Agents also carry a kernel death signal, so even SIGKILL leaves none behind.)
pub fn quit_on_signal(app: &AppHandle) {
    #[cfg(unix)]
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            use tokio::signal::unix::{signal, SignalKind};
            let (Ok(mut term), Ok(mut int), Ok(mut hup)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt()), signal(SignalKind::hangup())) else {
                return;
            };
            tokio::select! {
                _ = term.recv() => {}
                _ = int.recv() => {}
                _ = hup.recv() => {}
            }
            quit(&app);
        });
    }
    #[cfg(not(unix))]
    let _ = app;
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    quit(&app);
}

/// Background reaper: agents idle for 10 minutes after their last turn are stopped.
pub fn start_reaper(mgr: Arc<SessionManager>) {
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            tick.tick().await;
            mgr.reap_idle(std::time::Duration::from_secs(600)).await;
        }
    });
}
