//! Chat commands: prompts go to the SessionManager, events come back as `agent-event`.
use crate::agent::manager::{Fallback, Reject, SessionManager, Start};
use crate::agent::catalog::{Catalog, CatalogStore};
use crate::agent::launch::default_spec;
use crate::agent::{AgentEvent, Prompt, SkillRef};
use crate::config::AgentKind;
use crate::history::{ConvChoice, ConvSummary, Conversation, History};
use crate::recorder::{plan_send, Recorder};
use crate::AppState;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct Agents(pub Arc<SessionManager>);

/// The conversation history and the recorder that writes agent events into it.
pub struct Hist {
    pub history: Arc<History>,
    pub recorder: Arc<Recorder>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Folders a conversation may run in: picked with the dialog, or used by a saved conversation.
pub fn known_folders(picked: &HashSet<PathBuf>, h: &History) -> HashSet<PathBuf> {
    let mut k = picked.clone();
    k.extend(h.folders().unwrap_or_default());
    k
}

fn remove_files(dir: &Path, files: Vec<PathBuf>) -> usize {
    files.into_iter().filter(|f| f.starts_with(dir) && std::fs::remove_file(f).is_ok()).count()
}

/// Delete a conversation: stop its turn and agents, drop it from the history, remove the images
/// only it used (only files inside `attachments`). Returns how many files were removed.
pub async fn delete_now(mgr: &SessionManager, h: &History, attachments: &Path, id: &str) -> usize {
    mgr.discard(id).await;
    remove_files(attachments, h.delete(id).unwrap_or_default())
}

/// What the webview may see of an event. Tool titles (commands, paths) can hold secrets typed into
/// a command line and the dock only shows counts, so they stay in Rust.
/// What the webview may see of an agent event: tool titles and ids are blanked, tool output and
/// session ids never leave Rust.
pub fn ui_event(ev: AgentEvent) -> Option<AgentEvent> {
    match ev {
        AgentEvent::Tool { conv_id, kind, .. } => Some(AgentEvent::Tool { conv_id, call_id: String::new(), kind, title: String::new() }),
        AgentEvent::ToolDone { .. } | AgentEvent::Session { .. } | AgentEvent::Accepted { .. } => None,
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
    let known = known_folders(&st.picked.lock().unwrap(), &app.state::<Hist>().history);
    resolve_dir(asked, &default, &known)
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
    hist: State<Hist>,
    conv_id: String,
    agent: AgentKind,
    text: String,
    raw: Option<String>,
    cwd: Option<String>,
    images: Option<Vec<String>>,
    skills: Option<Vec<SkillRef>>,
    model: Option<String>,
    effort: Option<String>,
) -> Result<u64, String> {
    let data_dir = app.path().app_data_dir().map_err(|_| "bad_attachment".to_string())?;
    let images: Vec<PathBuf> = images.unwrap_or_default().into_iter().map(PathBuf::from).collect();
    let images = if images.is_empty() { images } else { crate::attachments::validate(&images, &data_dir).map_err(String::from)? };
    let cwd = allowed_dir(&app, cwd.as_deref());
    let mgr = agents.0.clone();
    let (history, recorder) = (hist.history.clone(), hist.recorder.clone());
    // Reserve the turn before returning so Stop can always reach it. A refused send records
    // nothing and is answered to its caller only; the running turn is untouched.
    let turn = mgr.reserve_for(&conv_id, agent).map_err(|r| match r {
        Reject::Busy => "busy".to_string(),
        Reject::Limit => "limit".to_string(),
    })?;
    let choice = ConvChoice { agent, model: model.clone(), effort: effort.clone() };
    let now = now_ms();
    let planned = history
        .ensure_conversation(&conv_id, &cwd.display().to_string(), &choice, now)
        .and_then(|_| history.set_choice(&conv_id, &choice))
        .and_then(|_| plan_send(&history, &conv_id, agent, &text, raw.as_deref().unwrap_or(&text), &images, now));
    let planned = match planned {
        Ok(p) => p,
        Err(_) => {
            mgr.release(&conv_id, turn);
            return Err("history_failed".into());
        }
    };
    let prompt = Prompt { text: planned.text, images, skills: skills.unwrap_or_default(), model, effort };
    let base = prompt.clone();
    let start = Start {
        resume: planned.start.resume,
        fallback: planned.start.fallback.map(|f| Fallback(Arc::new(move || Prompt { text: (f.0)().text, ..base.clone() }))),
    };
    if let Some(s) = recorder.begin_turn(&conv_id, &choice, now) {
        let _ = app.emit("conversation-updated", s);
    }
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let forward = {
            let (app, recorder) = (app.clone(), recorder.clone());
            tauri::async_runtime::spawn(async move {
                // Streamed text is written every half second even while the agent is quiet.
                let mut tick = tokio::time::interval(std::time::Duration::from_millis(500));
                loop {
                    tokio::select! {
                        ev = rx.recv() => {
                            let Some(ev) = ev else { break };
                            if let Some(s) = recorder.on_event(&ev, now_ms()) {
                                let _ = app.emit("conversation-updated", s);
                            }
                            if let Some(ev) = ui_event(ev) {
                                let _ = app.emit("agent-event", ev);
                            }
                        }
                        _ = tick.tick() => recorder.flush_all(),
                    }
                }
            })
        };
        mgr.run_with(&conv_id, agent, cwd, prompt, start, tx).await;
        let _ = forward.await;
    });
    Ok(turn)
}

/// Saved conversations, newest first; `query` matches titles and message text.
#[tauri::command]
pub fn list_conversations(hist: State<Hist>, query: String, offset: u32, limit: u32) -> Vec<ConvSummary> {
    hist.history.list(&query, offset, limit.min(200)).unwrap_or_default()
}

#[tauri::command]
pub fn load_conversation(hist: State<Hist>, id: String) -> Option<Conversation> {
    hist.history.load(&id).ok().flatten()
}

/// The dock shows conversation `id` (None: a new, unsaved one): its replies are seen.
#[tauri::command]
pub fn open_conversation(app: AppHandle, hist: State<Hist>, id: Option<String>) {
    *hist.recorder.open.lock().unwrap() = id.clone();
    if let Some(id) = id {
        let _ = hist.history.set_unread(&id, false);
        if let Ok(Some(s)) = hist.history.summary(&id) {
            let _ = app.emit("conversation-updated", s);
        }
    }
}

/// Switch the conversation to another agent (nothing is sent until the next message).
#[tauri::command]
pub fn switch_agent(agents: State<Agents>, hist: State<Hist>, id: String, choice: ConvChoice) -> Result<(), String> {
    if agents.0.running(&id) {
        return Err("busy".into());
    }
    if hist.history.exists(&id).unwrap_or(false) {
        let _ = hist.history.set_choice(&id, &choice);
        let code = format!("switched:{}", serde_json::to_value(choice.agent).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default());
        let _ = hist.history.add_notice(&id, &code, Some(choice.agent), now_ms(), None);
    }
    Ok(())
}

/// Model or thinking level changed within the same agent.
#[tauri::command]
pub fn set_choice(hist: State<Hist>, id: String, choice: ConvChoice) {
    if hist.history.exists(&id).unwrap_or(false) {
        let _ = hist.history.set_choice(&id, &choice);
    }
}

#[tauri::command]
pub async fn delete_conversation(app: AppHandle, id: String) -> Result<(), String> {
    let mgr = app.state::<Agents>().0.clone();
    let history = app.state::<Hist>().history.clone();
    let dir = app.path().app_data_dir().map_err(|_| "delete_failed".to_string())?.join("attachments");
    delete_now(&mgr, &history, &dir, &id).await;
    let _ = app.emit("conversation-deleted", id);
    Ok(())
}

#[tauri::command]
pub async fn delete_all_conversations(app: AppHandle) -> Result<(), String> {
    let mgr = app.state::<Agents>().0.clone();
    let history = app.state::<Hist>().history.clone();
    let dir = app.path().app_data_dir().map_err(|_| "delete_failed".to_string())?.join("attachments");
    for s in history.list("", 0, u32::MAX).unwrap_or_default() {
        mgr.discard(&s.id).await;
    }
    remove_files(&dir, history.delete_all().unwrap_or_default());
    let _ = app.emit("conversation-deleted", "*");
    Ok(())
}

/// A saved image of a conversation, as a data URL (only files Edgemate saved itself).
#[tauri::command]
pub fn image_data(app: AppHandle, path: String) -> Result<String, String> {
    use base64::Engine;
    let data_dir = app.path().app_data_dir().map_err(|_| "bad_attachment".to_string())?;
    let p = crate::attachments::validate(&[PathBuf::from(path)], &data_dir).map_err(String::from)?;
    let bytes = std::fs::read(&p[0]).map_err(|_| "bad_attachment".to_string())?;
    let mime = crate::attachments::sniff(&bytes).ok_or_else(|| "bad_attachment".to_string())?;
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)))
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
        app.state::<Hist>().recorder.flush_all();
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
    fn conversation_folders_are_allowed() {
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        h.ensure_conversation("c", "/home/u/old-proj", &c, 1).unwrap();
        let default = PathBuf::from("/home/u/.edgemate/work");
        let known = known_folders(&HashSet::new(), &h);
        assert_eq!(resolve_dir(Some("/home/u/old-proj"), &default, &known), PathBuf::from("/home/u/old-proj"));
        assert_eq!(resolve_dir(Some("/home/u/other"), &default, &known), default);
    }

    #[tokio::test]
    async fn delete_running_conversation_stops_it() {
        use crate::agent::manager::SessionManager;
        let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp-agent.mjs").display().to_string();
        let mgr = std::sync::Arc::new(
            SessionManager::new(move |_| crate::agent::launch::LaunchSpec { kind: crate::config::AgentKind::Agy, program: "node".into(), args: vec![fake.clone()], envs: vec![("FAKE_HANG_PROMPT".into(), "1".into())] })
                .with_cancel_grace(std::time::Duration::from_millis(300)),
        );
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        h.ensure_conversation("c", "/w", &c, 1).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("a.png");
        std::fs::write(&img, b"x").unwrap();
        h.add_user("c", "q", std::slice::from_ref(&img), 2).unwrap();
        mgr.reserve_for("c", crate::config::AgentKind::Agy).unwrap();
        let m2 = mgr.clone();
        let run = tokio::spawn(async move {
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            m2.run_reserved("c", crate::config::AgentKind::Agy, std::env::temp_dir(), crate::agent::Prompt::text("q"), tx).await;
        });
        for _ in 0..100 {
            if mgr.live().await == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(delete_now(&mgr, &h, dir.path(), "c").await, 1);
        run.await.unwrap();
        assert_eq!(mgr.live().await, 0);
        assert!(!img.exists());
        assert!(h.load("c").unwrap().is_none());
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
