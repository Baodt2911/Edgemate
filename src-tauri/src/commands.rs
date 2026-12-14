//! Chat commands: prompts go to the SessionManager, events come back as `agent-event`.
use crate::agent::manager::SessionManager;
use crate::agent::catalog::{Catalog, CatalogStore};
use crate::agent::launch::default_spec;
use crate::agent::{AgentEvent, Prompt, SkillRef};
use crate::config::AgentKind;
use crate::AppState;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct Agents(pub Arc<SessionManager>);

/// What the webview may see of an event. Tool titles (commands, paths) can hold secrets typed into
/// a command line and the dock only shows counts, so they stay in Rust.
/// What the webview may see of an agent event: tool titles and ids are blanked, tool output and
/// session ids never leave Rust.
pub fn ui_event(ev: AgentEvent) -> Option<AgentEvent> {
    match ev {
        AgentEvent::Tool { conv_id, kind, .. } => Some(AgentEvent::Tool { conv_id, call_id: String::new(), kind, title: String::new() }),
        AgentEvent::ToolDone { .. } | AgentEvent::Session { .. } => None,
        other => Some(other),
    }
}
pub struct Catalogs(pub Arc<CatalogStore>);

/// A folder the webview may name: the default working folder or one the user picked with the
/// folder dialog. Anything else falls back to the default.
pub fn resolve_dir(asked: Option<&str>, default: &Path, picked: &HashSet<PathBuf>) -> PathBuf {
    match asked.map(PathBuf::from) {
        Some(p) if p == default || picked.contains(&p) => p,
        _ => default.to_path_buf(),
    }
}

fn allowed_dir(app: &AppHandle, asked: Option<&str>) -> PathBuf {
    let st = app.state::<AppState>();
    let default = st.config.lock().unwrap().default_cwd.clone();
    let picked = st.picked.lock().unwrap();
    resolve_dir(asked, &default, &picked)
}

/// Probe `agent`'s CLI in `cwd` in the background (one probe per agent at a time); the stored
/// result is sent as `catalog-updated`.
fn refresh(app: &AppHandle, agent: AgentKind, cwd: PathBuf) {
    let store = app.state::<Catalogs>().0.clone();
    let app2 = app.clone();
    store.refresh(default_spec(agent), cwd, std::time::Duration::from_secs(20), move |c| {
        let _ = app2.emit("catalog-updated", c);
    });
}

pub fn refresh_all_catalogs(app: &AppHandle) {
    let cwd = allowed_dir(app, None);
    for a in [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude] {
        refresh(app, a, cwd.clone());
    }
}

/// The cached catalog (Loading at first); a stale one, one for another folder, or a failed one
/// (after a back-off) is refreshed in the background.
#[tauri::command]
pub fn agent_catalog(app: AppHandle, catalogs: State<Catalogs>, agent: AgentKind, cwd: Option<String>) -> Catalog {
    let dir = allowed_dir(&app, cwd.as_deref());
    let (c, due) = catalogs.0.get(agent, &dir.display().to_string());
    if due {
        refresh(&app, agent, dir);
    }
    c
}

#[tauri::command]
pub fn refresh_catalog(app: AppHandle, agent: AgentKind, cwd: Option<String>) {
    let dir = allowed_dir(&app, cwd.as_deref());
    refresh(&app, agent, dir);
}

/// `@` suggestions, only inside the conversation's allowed folder.
#[tauri::command]
pub async fn search_files(app: AppHandle, cwd: String, query: String) -> Vec<crate::files::FileHit> {
    let root = allowed_dir(&app, Some(&cwd));
    tauri::async_runtime::spawn_blocking(move || crate::files::search(&root, &query, 20)).await.unwrap_or_default()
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
    let data_dir = app.path().app_data_dir().map_err(|_| "bad_attachment".to_string())?;
    let images: Vec<PathBuf> = images.unwrap_or_default().into_iter().map(PathBuf::from).collect();
    let images = if images.is_empty() { images } else { crate::attachments::validate(&images, &data_dir).map_err(String::from)? };
    let prompt = Prompt {
        text,
        images,
        skills: skills.unwrap_or_default(),
        model,
        effort,
    };
    let cwd = allowed_dir(&app, cwd.as_deref());
    let _ = &state;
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
                    if let Some(ev) = ui_event(ev) {
                        let _ = app.emit("agent-event", ev);
                    }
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
    let p = app.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok())?;
    app.state::<AppState>().picked.lock().unwrap().insert(p.clone());
    Some(p.display().to_string())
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
    let catalogs = app.state::<Catalogs>().0.clone();
    tauri::async_runtime::spawn(async move {
        mgr.shutdown_all().await;
        catalogs.shutdown().await;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::ToolKind;

    #[test]
    fn tool_details_never_reach_the_webview() {
        let ev = AgentEvent::Tool { conv_id: "c".into(), call_id: "SECRET-ID".into(), kind: ToolKind::Command, title: "curl -H 'Authorization: Bearer SECRET'".into() };
        let out = serde_json::to_string(&ui_event(ev)).unwrap();
        assert!(!out.contains("SECRET"), "{out}");
        let done = AgentEvent::ToolDone { conv_id: "c".into(), call_id: "x".into(), output: "SECRET".into(), exit_code: Some(0), ok: true };
        assert_eq!(ui_event(done), None);
        let s = AgentEvent::Session { conv_id: "c".into(), agent: crate::config::AgentKind::Codex, native_id: "th-1".into() };
        assert_eq!(ui_event(s), None);
        let t = AgentEvent::TextDelta { conv_id: "c".into(), text: "hi".into() };
        assert_eq!(ui_event(t.clone()), Some(t));
    }

    #[test]
    fn only_known_folders_are_used() {
        let default = PathBuf::from("/home/u/.edgemate/work");
        let picked: HashSet<PathBuf> = [PathBuf::from("/home/u/proj")].into();
        assert_eq!(resolve_dir(Some("/home/u/proj"), &default, &picked), PathBuf::from("/home/u/proj"));
        assert_eq!(resolve_dir(Some("/home/u/.ssh"), &default, &picked), default);
        assert_eq!(resolve_dir(None, &default, &picked), default);
    }
}
