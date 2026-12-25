//! Chat commands: prompts go to the SessionManager, events come back as `agent-event`.
use crate::agent::manager::{Fallback, Reject, SessionManager, Start};
use crate::agent::catalog::{Catalog, CatalogStore};
use crate::agent::launch::default_spec;
use crate::agent::{AgentEvent, Prompt, SkillRef};
use crate::config::{AgentKind, AppConfig};
use crate::shell::HotkeyError;
use crate::history::{ConvChoice, ConvSummary, Conversation, History};
use crate::recorder::{plan_send, Recorder};
use crate::AppState;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct Agents(pub Arc<SessionManager>);

/// Sends by the dock's request id, from before they are registered until their turn ends: a Stop
/// quoting the id always reaches that send (also before the dock learns its turn id).
#[derive(Default)]
pub struct Requests(std::sync::Mutex<std::collections::HashMap<u64, Req>>);

struct Req {
    conv: String,
    turn: Option<u64>,
    stopped: bool,
    /// A Stop that came before its send (forgotten after a while if the send never comes).
    early: Option<std::time::Instant>,
}

impl Requests {
    fn open(&self, req: u64, conv: &str) {
        let mut g = self.0.lock().unwrap();
        g.retain(|_, r| r.early.is_none_or(|t| t.elapsed() < std::time::Duration::from_secs(60)));
        let stopped = g.get(&req).is_some_and(|r| r.conv == conv && r.stopped);
        g.insert(req, Req { conv: conv.to_string(), turn: None, stopped, early: None });
    }
    /// Stop request `req` of chat `conv`: its turn id when known (to stop it); else it is marked
    /// stopped (also when the send has not arrived yet).
    pub fn stop(&self, req: u64, conv: &str) -> Option<u64> {
        let mut g = self.0.lock().unwrap();
        match g.get_mut(&req) {
            Some(r) if r.conv == conv => {
                r.stopped = true;
                r.turn
            }
            Some(_) => None,
            None => {
                g.insert(req, Req { conv: conv.to_string(), turn: None, stopped: true, early: Some(std::time::Instant::now()) });
                None
            }
        }
    }
    pub fn stopped(&self, req: u64) -> bool {
        self.0.lock().unwrap().get(&req).is_some_and(|e| e.stopped)
    }
    /// The send reserved turn `turn`; true when it was stopped meanwhile.
    pub fn attach(&self, req: u64, turn: u64) -> bool {
        self.0.lock().unwrap().get_mut(&req).is_some_and(|e| {
            e.turn = Some(turn);
            e.stopped
        })
    }
    fn close(&self, req: u64) {
        self.0.lock().unwrap().remove(&req);
    }
}

/// A send's registration: closed when the send fails, or (handed over) when its turn ends.
pub struct RequestGuard(Arc<Requests>, Option<u64>);

impl RequestGuard {
    pub fn open(r: Arc<Requests>, req: Option<u64>, conv: &str) -> Self {
        if let Some(q) = req {
            r.open(q, conv);
        }
        Self(r, req)
    }
    /// The turn runs on: the registration lasts as long as the returned guard.
    pub fn hand_over(mut self) -> RequestGuard {
        RequestGuard(self.0.clone(), self.1.take())
    }
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        if let Some(r) = self.1 {
            self.0.close(r);
        }
    }
}

/// Held from checking a send's images until they are recorded, and from counting a deleted chat's
/// images until they are removed: an image is never removed while a send adopts it.
pub type Files = tokio::sync::Mutex<()>;

pub struct Hist {
    pub history: Arc<History>,
    pub recorder: Arc<Recorder>,
    /// The history file could not be opened (an in-memory store stands in): nothing on disk is
    /// cleaned up, and new chats last only until the app quits.
    pub degraded: bool,
    pub files: Arc<Files>,
    pub requests: Arc<Requests>,
}

impl Hist {
    /// Sends and deletes need the history file: with only the stand-in in memory, a chat would be
    /// lost on quit and a delete could remove images the file still uses.
    pub fn durable(&self) -> Result<(), String> {
        if self.degraded {
            Err("storage_unavailable".into())
        } else {
            Ok(())
        }
    }
}

/// Conversation ids come from the dock (UUIDs): anything else is refused.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// What the agent gets for a draft: image tokens without their marker; the rest as typed.
pub fn plain_text(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(i) = rest.find("[Image #") {
        let tail = &rest[i + 8..];
        let digits = tail.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && tail[digits..].starts_with("​]") {
            out.push_str(&rest[..i + 8 + digits]);
            out.push(']');
            rest = &tail[digits + "​]".len()..];
        } else {
            out.push_str(&rest[..i + 1]);
            rest = &rest[i + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// At startup: drop pasted images no saved chat uses (older than `older_than`). Only with a real
/// data folder and a history that opened normally: a degraded start deletes nothing.
pub fn startup_sweep(data_dir: Option<&Path>, h: &History, degraded: bool, older_than: std::time::Duration) -> usize {
    let Some(dir) = data_dir else { return 0 };
    if degraded {
        return 0;
    }
    let _ = cleanup_leftovers(h, dir);
    let Ok(in_use) = h.images_in_use() else { return 0 };
    crate::attachments::sweep(dir, &in_use, older_than)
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

/// Remove the image files deleted chats left (the history file lists them), only inside
/// `data_dir`'s attachments folder and only once it is known that no chat uses them (paths
/// compared after resolving links). Run with the files lock held. Err: some are still there
/// (could not be removed or checked, or what is in use could not be read); they are tried again
/// at the next delete, every few minutes and at startup.
pub fn cleanup_leftovers(h: &History, data_dir: &Path) -> Result<(), Vec<PathBuf>> {
    let Ok(left) = h.leftovers() else { return Err(vec![]) };
    if left.is_empty() {
        return Ok(());
    }
    // Not knowing what is in use, nothing is removed.
    let Ok(in_use) = h.images_in_use() else { return Err(left) };
    let real = |p: &PathBuf| p.canonicalize().unwrap_or_else(|_| p.clone());
    let in_use: HashSet<PathBuf> = in_use.iter().map(real).collect();
    let (used, free): (Vec<PathBuf>, Vec<PathBuf>) = left.into_iter().partition(|p| in_use.contains(&real(p)) || in_use.contains(p));
    let (_, failed) = crate::attachments::remove_owned(data_dir, free.clone());
    let done: Vec<PathBuf> = used.into_iter().chain(free.into_iter().filter(|p| !failed.contains(p))).collect();
    let _ = h.drop_leftovers(&done);
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed)
    }
}

/// Delete a conversation: no new turn may start there meanwhile; its turn and agents stop first
/// (nothing is deleted if they do not), then it leaves the history, `gone` runs (the recorder
/// forgets it, the dock is told) while it is still blocked, and its own images go.
/// `data_dir` holds the attachments folder. Err("cleanup_partial"): the chat is gone, some of its
/// images could not be removed yet.
pub async fn delete_now(mgr: &SessionManager, h: &History, files: &Files, data_dir: &Path, id: &str, gone: impl FnOnce(&str)) -> Result<usize, String> {
    mgr.block(id);
    let r = async {
        if !mgr.discard(id).await {
            return Err("busy".to_string());
        }
        // No send is between checking its images and recording them: what is still in use is known.
        let _f = files.lock().await;
        let mine = h.delete(id).map_err(|_| "delete_failed".to_string())?.ok_or_else(|| "not_found".to_string())?;
        gone(id);
        match cleanup_leftovers(h, data_dir) {
            Err(left) if left.is_empty() || mine.iter().any(|p| left.contains(p)) => Err("cleanup_partial".to_string()),
            _ => Ok(mine.len()),
        }
    }
    .await;
    mgr.unblock(id);
    r
}

/// Delete exactly the conversations in `ids` (the list confirmed by the user); no turn may start
/// anywhere meanwhile, and `gone` runs for each deleted one before that ends. Returns the ids
/// deleted, those that could not be (a turn that would not stop, a failed write), and whether some
/// of their images are still there (tried again later).
pub async fn delete_many(mgr: &SessionManager, h: &History, files: &Files, data_dir: &Path, ids: &[String], gone: impl Fn(&str)) -> (Vec<String>, Vec<String>, bool) {
    mgr.block_all(true);
    let (mut done, mut failed) = (vec![], vec![]);
    for id in ids {
        if !mgr.discard(id).await {
            failed.push(id.clone());
            continue;
        }
        let _f = files.lock().await;
        match h.delete(id) {
            Ok(Some(_)) => {
                gone(id);
                done.push(id.clone());
            }
            Ok(None) => {} // deleted meanwhile by another delete: no second event
            Err(_) => failed.push(id.clone()),
        }
    }
    let partial = !done.is_empty() && {
        let _f = files.lock().await;
        cleanup_leftovers(h, data_dir).is_err()
    };
    mgr.block_all(false);
    (done, failed, partial)
}

/// Every few minutes: images deleted chats left are tried again.
pub fn start_cleanup(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(600));
        loop {
            tick.tick().await;
            let (Ok(dir), hist) = (app.path().app_data_dir(), app.state::<Hist>()) else { continue };
            if hist.degraded {
                return;
            }
            let _f = hist.files.lock().await;
            let _ = cleanup_leftovers(&hist.history, &dir);
        }
    });
}

/// What the webview may see of an agent event: tool calls with their title and the end of their
/// output (bounded; the dock shows them only when the user opens a turn's details), but never the
/// agent's session ids.
pub fn ui_event(ev: AgentEvent) -> Option<AgentEvent> {
    match ev {
        AgentEvent::Tool { conv_id, call_id, kind, title } => Some(AgentEvent::Tool { conv_id, call_id, kind, title: crate::history::bound_title(&title) }),
        AgentEvent::ToolDone { conv_id, call_id, output, exit_code, ok } => Some(AgentEvent::ToolDone { conv_id, call_id, output: crate::history::bound_output(&output).0, exit_code, ok }),
        AgentEvent::Task { conv_id, id, kind, title, background, state, detail } => Some(AgentEvent::Task { conv_id, id, kind, title: crate::history::bound_title(&title), background, state, detail: detail.map(|d| crate::history::bound_title(&d)) }),
        AgentEvent::Approval { conv_id, id, kind, title, always, once } => Some(AgentEvent::Approval { conv_id, id, kind, title: crate::history::bound_title(&title), always, once }),
        AgentEvent::Session { .. } | AgentEvent::Accepted { .. } => None,
        // Notices reach the dock once, from the recorder (which decides what the user is told).
        AgentEvent::Notice { .. } => None,
        other => Some(other),
    }
}
pub struct Catalogs(pub Arc<CatalogStore>);
pub struct Quotas(pub Arc<crate::quota::QuotaStore>);
pub struct Probes(pub Arc<crate::agent::probe::ProbeHub>);
pub struct Providers(pub Arc<crate::provider::ProviderManager>);

/// The quota of one agent as of now (windows past their reset time are marked expired).
#[tauri::command]
pub fn quota_state(quotas: State<Quotas>, agent: AgentKind) -> crate::quota::QuotaState {
    quotas.0.get(agent, now_secs_i64())
}

/// The quota of all three agents (agy, codex, claude), as of now.
#[tauri::command]
pub fn quota_states(quotas: State<Quotas>) -> Vec<crate::quota::QuotaState> {
    quotas.0.all(now_secs_i64())
}

fn now_secs_i64() -> i64 {
    crate::agent::catalog::now_secs() as i64
}

/// What one turn sends the dock: `ui_event`, and each tool call once (a later event of the same
/// call is sent only when it relabels the call, so the dock updates its title).
#[derive(Default)]
pub struct UiFilter {
    tools: std::collections::HashMap<String, String>,
    /// A Thinking event was sent and nothing else since (the dock needs it once).
    thinking: bool,
    /// The last status sent (a repeat is not sent again).
    status: Option<crate::agent::StatusCode>,
}

impl UiFilter {
    pub fn pass(&mut self, ev: AgentEvent) -> Option<AgentEvent> {
        let was_thinking = std::mem::replace(&mut self.thinking, matches!(ev, AgentEvent::Thinking { .. }));
        if was_thinking && self.thinking {
            return None;
        }
        if let AgentEvent::Status { code, attempt, .. } = &ev {
            // Retries are sent each time (the attempt counts); other states once.
            if self.status == Some(*code) && attempt.is_none() {
                return None;
            }
            if self.status.is_none() && *code == crate::agent::StatusCode::Clear {
                self.status = Some(*code);
                return None; // nothing to clear yet
            }
            self.status = Some(*code);
        }
        if let AgentEvent::Tool { call_id, title, .. } = &ev {
            if self.tools.get(call_id) == Some(title) {
                return None;
            }
            self.tools.insert(call_id.clone(), title.clone());
        }
        ui_event(ev)
    }
}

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
    store.refresh(crate::agent::launch::probe_spec(agent), cwd, std::time::Duration::from_secs(20), move |c| {
        if c.agent == AgentKind::Agy && c.status == crate::agent::catalog::CatalogStatus::Ready {
            app2.state::<Providers>().0.on_agy_plan(c.plan.clone());
        }
        let _ = app2.emit("catalog-updated", c);
    });
}

/// At start-up: each CLI's catalog and its status (installed, signed in). Without the status read
/// a missing CLI would stay "loading" until Settings opens, and the dock could not say it is missing.
pub fn refresh_all_catalogs(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = crate::agent::login_path::wait(std::time::Duration::from_secs(3)).await;
        let cwd = allowed_dir(&app, None);
        let providers = app.state::<Providers>().0.clone();
        for a in [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude] {
            refresh(&app, a, cwd.clone());
            providers.refresh(a);
            if a == AgentKind::Agy {
                request_quota_read(&app, a, false);
            }
        }
    });
}

/// The cached catalog (Loading at first); a stale one, one for another folder, or a failed one
/// (after a back-off) is refreshed in the background.
#[tauri::command]
pub fn agent_catalog(app: AppHandle, catalogs: State<Catalogs>, agent: AgentKind, cwd: Option<String>, cache_only: Option<bool>) -> Catalog {
    let dir = allowed_dir(&app, cwd.as_deref());
    let (c, due) = catalogs.0.get(agent, &dir.display().to_string());
    // Opening a saved chat only reads the cache; a probe takes a process slot (or waits for one).
    if due && !cache_only.unwrap_or(false) {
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

/// "Send now": the message joins the turn the chat runs now (the agent reads it inside that
/// turn) and is recorded with the place in the answer where it came in. Errors: `no_turn` (nothing runs: send
/// it as a new message), `unsupported`, `failed`, `unconfirmed` (no reply in time: it may have arrived), `bad_request`, `bad_attachment`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn steer_prompt(app: AppHandle, conv_id: String, text: String, raw: Option<String>, images: Option<Vec<String>>, at: Option<(i64, i64)>, id: Option<String>, agent: Option<AgentKind>, turn: Option<u64>) -> Result<(), String> {
    if !valid_id(&conv_id) {
        return Err("bad_request".into());
    }
    if id.as_deref().is_some_and(|id| !valid_id(id)) {
        return Err("bad_request".into());
    }
    let recorder = app.state::<Hist>().recorder.clone();
    let mgr = app.state::<Agents>().0.clone();
    // Only the turn that runs now (or the one the dock shows) may get it, however long this waits.
    let Some(turn) = turn.or_else(|| mgr.turn_of(&conv_id)) else { return Err("no_turn".into()) };
    // The place in the answer the user saw when they sent it: what was not on screen yet, or comes
    // while the message waits here, goes below it.
    let sent_at = recorder.place(&conv_id).map(|(turn, p)| (turn, p.seen(at)));
    let data_dir = app.path().app_data_dir().map_err(|_| "bad_attachment".to_string())?;
    let images: Vec<PathBuf> = images.unwrap_or_default().into_iter().map(PathBuf::from).collect();
    let files = app.state::<Hist>().files.clone();
    // One limit for the whole send.
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    // Held until the images are recorded: a cleanup must not take them meanwhile.
    let _adopting = tokio::time::timeout_at(until, files.lock_owned()).await.map_err(|_| "failed".to_string())?;
    // Another turn began while it waited: the message was not meant for that one.
    if sent_at.is_some_and(|(turn, _)| recorder.place(&conv_id).is_some_and(|(now, _)| now != turn)) {
        return Err("no_turn".into());
    }
    let images = if images.is_empty() { images } else { crate::attachments::validate(&images, &data_dir).map_err(String::from)? };
    let raw = raw.unwrap_or(text);
    let prompt = Prompt { text: plain_text(&raw), images: images.clone(), send_id: id.clone(), ..Prompt::default() };
    // Never waits long (the images lock is held meanwhile): an agent that does not answer failed.
    let r = tokio::time::timeout_at(until, mgr.steer_turn(&conv_id, Some(turn), agent, prompt)).await;
    // No reply in time: the agent may have it all the same, so it must not be sent again by itself.
    let Ok(r) = r else { return Err("unconfirmed".into()) };
    r.map_err(|e| match e {
        crate::agent::manager::SteerError::NoTurn => "no_turn".to_string(),
        crate::agent::manager::SteerError::Unsupported => "unsupported".to_string(),
        crate::agent::manager::SteerError::Failed => "failed".to_string(),
    })?;
    // Sent before the recorder had the turn: the place is looked up now.
    let sent_at = sent_at.or_else(|| recorder.place(&conv_id).map(|(turn, p)| (turn, p.seen(at))));
    recorder.steer(&conv_id, &raw, &images, sent_at, id.as_deref(), now_ms());
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn send_prompt(
    app: AppHandle,
    conv_id: String,
    agent: AgentKind,
    text: String,
    raw: Option<String>,
    cwd: Option<String>,
    images: Option<Vec<String>>,
    skills: Option<Vec<SkillRef>>,
    model: Option<String>,
    effort: Option<String>,
    fresh: Option<bool>,
    req: Option<u64>,
) -> Result<u64, String> {
    // The dock says whether this is a new chat or a continuation of a saved one.
    let fresh = fresh.unwrap_or(false);
    let requests = app.state::<Hist>().requests.clone();
    // Known until the turn ends: a Stop quoting the request id reaches it.
    let open = RequestGuard::open(requests.clone(), req, &conv_id);
    let stopped = || req.is_some_and(|r| requests.stopped(r));
    if !valid_id(&conv_id) {
        return Err("bad_request".into());
    }
    let data_dir = app.path().app_data_dir().map_err(|_| "bad_attachment".to_string())?;
    let images: Vec<PathBuf> = images.unwrap_or_default().into_iter().map(PathBuf::from).collect();
    let files = app.state::<Hist>().files.clone();
    let adopting = files.lock_owned().await;
    let images = if images.is_empty() { images } else { crate::attachments::validate(&images, &data_dir).map_err(String::from)? };
    let mgr = app.state::<Agents>().0.clone();
    let (history, recorder) = {
        let h = app.state::<Hist>();
        h.durable()?;
        (h.history.clone(), h.recorder.clone())
    };
    // The agent gets the plain text of the draft as recorded (one source for both).
    let raw = raw.unwrap_or(text);
    let text = plain_text(&raw);
    // Reserve the turn before returning so Stop can always reach it. A refused send records
    // nothing and is answered to its caller only; the running turn is untouched.
    let turn = mgr.reserve_for(&conv_id, agent).map_err(|r| match r {
        Reject::Busy => "busy".to_string(),
        Reject::Limit => "limit".to_string(),
        Reject::Wait => "slot_soon".to_string(),
    })?;
    // Stopped before anything was recorded: nothing happens.
    if req.is_some_and(|r| requests.attach(r, turn)) || stopped() {
        mgr.release(&conv_id, turn);
        return Err("stopped".into());
    }
    // Checked with the turn held (a switch blocks the chat, so the two never overlap): a saved
    // chat keeps its agent and folder; a new one runs in an allowed folder.
    // The last answer of this chat must be saved before a follow-up is planned from it.
    // An earlier end saved by this is told now, whatever becomes of the send.
    let settled = recorder.settle(&conv_id, |s| {
        tell_entry(&app, s);
        refresh_running(&app);
    });
    if !settled {
        mgr.release(&conv_id, turn);
        return Err("history_failed".into());
    }
    let cwd = match send_target(&history, &conv_id, agent, fresh) {
        Ok(Some(f)) => f,
        Ok(None) => allowed_dir(&app, cwd.as_deref()),
        Err(e) => {
            mgr.release(&conv_id, turn);
            return Err(e);
        }
    };
    let skills = match skills.unwrap_or_default() {
        s if s.is_empty() => s,
        s => {
            let dir = cwd.display().to_string();
            let (cat, _) = app.state::<Catalogs>().0.get(agent, &dir);
            match allowed_skills(s, &cat, &dir) {
                Ok(s) => s,
                Err(e) => {
                    mgr.release(&conv_id, turn);
                    if e == "catalog_unknown" || e == "skill_unknown" {
                        refresh(&app, agent, cwd.clone()); // the dock asks again once it is known
                    }
                    return Err(e);
                }
            }
        }
    };
    let choice = ConvChoice { agent, model: model.clone(), effort: effort.clone() };
    let planned = {
        let (h, conv, folder, choice, images) = (history.clone(), conv_id.clone(), cwd.display().to_string(), choice.clone(), images.clone());
        let (text, raw) = (text.clone(), raw.clone());
        tauri::async_runtime::spawn_blocking(move || plan_send(&h, &conv, &folder, &choice, &text, &raw, &images, now_ms())).await
    };
    drop(adopting); // the images are recorded (or the send failed)
    let planned = match planned {
        Ok(Ok(p)) => p,
        _ => {
            mgr.release(&conv_id, turn);
            return Err("history_failed".into());
        }
    };
    recorder.begin_turn(&conv_id, planned.answer, agent, planned.slash, planned.start.resume.clone());
    // Stopped while it was being recorded: the turn ends cancelled without reaching the agent.
    if stopped() {
        mgr.cancel_turn(&conv_id, turn).await;
    }
    // The dock said which chat is on screen before sending (a later navigation comes after it);
    // here the list only learns of the new or moved chat.
    if let Ok(Some(s)) = history.summary(&conv_id) {
        tell_entry(&app, s);
    }
    refresh_running(&app);
    let prompt = Prompt { text: planned.text, images, skills, model, effort, send_id: None };
    let base = prompt.clone();
    let start = Start {
        resume: planned.start.resume,
        fallback: planned.start.fallback.map(|f| Fallback(Arc::new(move || (f.0)().map(|p| Prompt { text: p.text, ..base.clone() })))),
    };
    let running = open.hand_over();
    tauri::async_runtime::spawn(async move {
        let _running = running;
        // The manager's observer records every event (in order, the end before the slot frees);
        // here they only go to the webview.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let forward = {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let mut filter = UiFilter::default();
                while let Some(ev) = rx.recv().await {
                    if let Some(ev) = filter.pass(ev) {
                        emit_agent(&app, ev);
                    }
                }
            })
        };
        mgr.run_with(&conv_id, agent, cwd, prompt, start, tx).await;
        let _ = forward.await;
        // Whichever chat is on screen: the turn used some of the account's quota.
        if reads_quota_after_turn(agent) {
            request_quota_read(&app, agent, false);
        }
    });
    Ok(turn)
}

/// An event for the dock; a result says which call it is about, as the dock may know that call only
/// from the history, without its id.
fn emit_agent(app: &AppHandle, ev: AgentEvent) {
    let call = match &ev {
        AgentEvent::ToolDone { conv_id, call_id, .. } => app.try_state::<Hist>().and_then(|h| h.recorder.call_place(conv_id, call_id)),
        _ => None,
    };
    let Ok(mut v) = serde_json::to_value(&ev) else { return };
    if let Some(call) = call {
        v["call"] = serde_json::json!(call);
    }
    let _ = app.emit("agent-event", v);
}

/// The dock's lists hear of a chat's new entry.
fn tell_entry(app: &AppHandle, s: ConvSummary) {
    let _ = app.emit("conversation-updated", s);
}

/// The tray says how many chats answer now (read from the history after a turn starts or ends).
pub fn refresh_running(app: &AppHandle) {
    let Some(h) = app.try_state::<Hist>() else { return };
    let Ok(n) = h.history.running_count() else { return };
    let cfg = app.state::<crate::AppState>().config.lock().unwrap().clone();
    crate::shell::set_running(app, n, &cfg);
}

/// Records every agent event and tells the dock when a chat's list entry changed (and which
/// notices to show).
pub fn observer(app: AppHandle, recorder: Arc<Recorder>) -> crate::agent::manager::Observer {
    Arc::new(move |ev: &AgentEvent| {
        crate::notify::on_event(&app, &recorder, ev);
        if let Some(s) = recorder.on_event(ev, now_ms()) {
            tell_entry(&app, s);
        }
        if let AgentEvent::TurnEnd { conv_id, .. } | AgentEvent::Error { conv_id, .. } = ev {
            // A request still waiting when its turn ended (the CLI crashed, the session died) is
            // answered Stop, so nothing waits on a card that can no longer matter.
            crate::agent::approval::BROKER.deny_all(conv_id);
            refresh_running(&app);
        }
        for n in recorder.take_live() {
            let _ = app.emit("agent-event", n);
        }
        emit_context(&app, &recorder);
    })
}

/// Context states the recorder changed on its own (a reset, a cleared compaction mark).
fn emit_context(app: &AppHandle, recorder: &Recorder) {
    for st in recorder.take_context() {
        let _ = app.emit("context-updated", st);
    }
}

/// Record a turn the agent started by itself and tell the lists, as a send does. False: it could
/// not be opened (nobody is told).
async fn open_auto_turn(mgr: &SessionManager, recorder: &Recorder, conv: &str, agent: AgentKind, tell: impl FnOnce(ConvSummary)) -> bool {
    // The previous turn's end may still be on its way to the history: wait for it (bounded).
    for _ in 0..40 {
        if !recorder.has_turn(conv) && mgr.begin_auto(conv, agent) {
            if recorder.begin_auto_turn(conv, agent, now_ms()).is_none() {
                mgr.end_auto(conv);
                return false;
            }
            // Before any event of the answer.
            if let Some(s) = recorder.summary(conv) {
                tell(s);
            }
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

/// One event that came while no turn of the manager's ran (see `telemetry_sink`).
async fn on_idle(app: &AppHandle, recorder: &Arc<Recorder>, dropped: &mut HashSet<String>, agent: AgentKind, ev: AgentEvent) {
    let conv = match &ev {
        AgentEvent::AutoTurn { conv_id, .. } | AgentEvent::TurnEnd { conv_id, .. } | AgentEvent::Error { conv_id, .. } | AgentEvent::TextDelta { conv_id, .. } => conv_id.clone(),
        _ => String::new(),
    };
    if let AgentEvent::AutoTurn { conv_id, .. } = &ev {
        let mgr = app.state::<Agents>().0.clone();
        if !open_auto_turn(&mgr, recorder, conv_id, agent, |s| tell_entry(app, s)).await {
            dropped.insert(conv_id.clone());
            return;
        }
    } else if !conv.is_empty() && dropped.contains(&conv) {
        // A turn that could not be opened: nothing of it may land in another answer.
        if matches!(ev, AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. }) {
            dropped.remove(&conv);
        }
        return;
    } else {
        crate::notify::on_event(app, recorder, &ev);
        if let Some(s) = recorder.on_event(&ev, now_ms()) {
            tell_entry(app, s);
        }
    }
    // A turn the agent started by itself ended (or its CLI died): what still waits is answered.
    if matches!(ev, AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. }) && !conv.is_empty() {
        crate::agent::approval::BROKER.deny_all(&conv);
    }
    let ends = matches!(ev, AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. });
    let changes_running = ends || matches!(ev, AgentEvent::AutoTurn { .. });
    if let Some(e) = ui_event(ev) {
        emit_agent(app, e);
    }
    // The notice goes after the event that opened the answer (the dock puts it before it).
    for n in recorder.take_live() {
        let _ = app.emit("agent-event", n);
    }
    emit_context(app, recorder);
    if ends {
        app.state::<Agents>().0.end_auto(&conv);
    }
    if changes_running {
        refresh_running(app);
    }
}

/// Where an agent's telemetry goes. Context goes to the recorder (a sample without a window gets
/// the last one known for its model; a known window is remembered) and on to the dock as
/// `context-updated`. Telemetry never passes through `ui_event`.
pub fn telemetry_sink(app: AppHandle, recorder: Arc<Recorder>, windows: Arc<crate::context::ContextWindows>, quotas: Arc<crate::quota::QuotaStore>) -> crate::agent::telemetry::TelemetrySink {
    use crate::agent::telemetry::Telemetry;
    // Work that goes on after the answer is handled in order, one event at a time, off the agent's
    // reader: a turn the agent starts by itself waits for the previous one to be closed.
    let (idle_tx, mut idle_rx) = tokio::sync::mpsc::unbounded_channel::<(AgentKind, AgentEvent)>();
    {
        let (app, recorder) = (app.clone(), recorder.clone());
        tauri::async_runtime::spawn(async move {
            // Chats whose self-started turn could not be opened: its events are dropped to its end.
            let mut dropped: HashSet<String> = HashSet::new();
            while let Some((agent, ev)) = idle_rx.recv().await {
                on_idle(&app, &recorder, &mut dropped, agent, ev).await;
            }
        });
    }
    Arc::new(move |mut m| {
        if let Telemetry::Idle(ev) = m.item {
            let _ = idle_tx.send((m.agent, ev));
            return;
        }
        if let Telemetry::RateLimit(src) = &m.item {
            match route_rate(&quotas, m.agent, src, now_secs_i64()) {
                RateRoute::Updated(q) => {
                    let _ = app.emit("quota-updated", q.effective(now_secs_i64()));
                }
                RateRoute::Reread => request_quota_read(&app, m.agent, true),
                RateRoute::Nothing => {}
            }
            return;
        }
        if let Telemetry::Context(s) = &mut m.item {
            if let Some(model) = s.model.as_deref() {
                match s.window {
                    Some(w) => windows.learn(model, w),
                    None => s.window = windows.get(model),
                }
            }
        }
        if let Some(st) = recorder.on_telemetry(&m, now_ms()) {
            let _ = app.emit("context-updated", st);
        }
        emit_context(&app, &recorder);
    })
}

/// The quota of `agent` after an attempt to refresh it (and whether the store changed). Only Codex
/// can be read: through a live Codex chat if there is one (no process), else `ask` starts a probe
/// that reports later. Reads are limited to one per 60 s unless `force`. Claude's numbers come with
/// its turns and agy has none: those only return what is stored.
pub async fn refresh_quota_with(store: &crate::quota::QuotaStore, mgr: &SessionManager, agent: AgentKind, force: bool, now: i64, ask: impl FnOnce()) -> (crate::quota::QuotaState, bool) {
    if agent != AgentKind::Codex || !store.due(agent, now, force) {
        return (store.get(agent, now), false);
    }
    store.note_read(agent, now);
    let generation = store.generation(agent);
    if let Some(v) = mgr.live_rate_limits().await {
        let mut q = crate::quota::from_codex(&v, now);
        // The snapshot may not name a plan; keep the one known.
        if q.plan.is_none() {
            q.plan = store.raw(agent).and_then(|o| o.plan);
        }
        // A sign-in or sign-out during the read: the numbers belong to the previous account.
        if !store.put_if_current(generation, q) {
            return (store.get(agent, now), false);
        }
        return (store.get(agent, now), true);
    }
    ask();
    (store.get(agent, now), false)
}

/// The oldest agy that has `agy usage` (an older one would take `/usage` for a prompt).
pub const AGY_USAGE_SINCE: &str = "1.5.22";

/// Whether dotted version `v` is `min` or newer (`1.5.31` >= `1.5.22`).
pub fn version_at_least(v: &str, min: &str) -> bool {
    let parts = |s: &str| s.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (a, b) = (parts(v), parts(min));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    true
}

/// `agy usage --output-format json`: one short command, no session, no model turn.
pub fn agy_usage_spec() -> crate::agent::launch::LaunchSpec {
    crate::agent::launch::LaunchSpec {
        permission: Default::default(),
        kind: AgentKind::Agy,
        program: "agy".into(),
        args: ["usage", "--output-format", "json"].iter().map(|s| s.to_string()).collect(),
        envs: vec![("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "true".into())],
    }
}

/// The version `agy --version` printed: the first token of its first line, numbers only
/// (`1.5.32`, `v1.5.32`). Anything else (an update notice, a banner) is not trusted: no read.
pub fn strict_version(out: &str) -> Option<String> {
    let first = out.lines().map(str::trim).find(|l| !l.is_empty())?;
    let token = first.split_whitespace().next()?.trim_start_matches(['v', 'V']);
    let parts: Vec<&str> = token.split('.').collect();
    (parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))).then(|| token.to_string())
}

/// How long automatic reads wait after an answer that may have cost a model turn (unreadable
/// output, no answer in time); opening the popover still reads.
const AGY_PAUSE_SECS: i64 = 30 * 60;

/// agy's quota after an attempt to read it (and whether what the dock shows changed). Right
/// before `agy usage`, `version` runs `agy --version` (the same executable, now): an agy older than
/// `usage`, or one whose version cannot be read for sure, is never asked (an old one would take
/// `usage` for a prompt). One read at a time; an answer that is a model turn stops all reads until
/// the next start; one that may have been (unreadable, timed out) pauses automatic reads.
pub async fn refresh_agy_quota_with<FV, FutV, FR, FutR>(store: &crate::quota::QuotaStore, force: bool, now: i64, version: FV, run: FR) -> (crate::quota::QuotaState, bool)
where
    FV: FnOnce() -> FutV,
    FutV: std::future::Future<Output = crate::provider::OneShotResult>,
    FR: FnOnce() -> FutR,
    FutR: std::future::Future<Output = crate::provider::OneShotResult>,
{
    use crate::provider::OneShotResult;
    use crate::quota::{from_agy, parse_agy_usage, AgyUsage};
    let agent = AgentKind::Agy;
    if store.agy_turned() {
        return (store.get(agent, now), false);
    }
    let Some(ticket) = store.begin_read(agent, now, force) else { return (store.get(agent, now), false) };
    let v = match version().await {
        OneShotResult::Stdout(out) => strict_version(&out),
        _ => None,
    };
    let Some(v) = v else { return (store.get(agent, now), false) };
    if !version_at_least(&v, AGY_USAGE_SINCE) {
        let changed = store.set_unsupported(agent, true);
        return (store.get(agent, now), changed);
    }
    let mut changed = store.set_unsupported(agent, false);
    match run().await {
        OneShotResult::Stdout(out) => match parse_agy_usage(&out) {
            AgyUsage::Windows(w) => changed |= store.put_if_current(ticket.generation, from_agy(w, now)),
            AgyUsage::ModelTurn => {
                store.mark_agy_turned();
                changed |= store.set_unsupported(agent, true);
            }
            AgyUsage::SignedOut => changed |= store.forget_signed_out(agent, now).is_some(),
            AgyUsage::Unreadable => store.pause(agent, now + AGY_PAUSE_SECS),
        },
        OneShotResult::TimedOut => store.pause(agent, now + AGY_PAUSE_SECS),
        _ => {}
    }
    drop(ticket);
    (store.get(agent, now), changed)
}

/// After a turn of `agent` ends (on screen or not), whether its quota is read: agy's comes from a
/// command; Claude's arrives with its turns and Codex pushes its own.
pub fn reads_quota_after_turn(agent: AgentKind) -> bool {
    agent == AgentKind::Agy
}

/// A CLI reports itself signed out (also when Edgemate did not sign it out): its numbers belong to
/// no account now.
pub fn on_provider_status(app: &AppHandle, s: &crate::provider::ProviderStatus) {
    if s.auth_status != crate::provider::AuthStatus::SignedOut {
        return;
    }
    if let Some(q) = app.try_state::<Quotas>().and_then(|q| q.0.forget_signed_out(s.agent, now_secs_i64())) {
        let _ = app.emit("quota-updated", q);
    }
}

async fn refresh_quota_app(app: &AppHandle, agent: AgentKind, force: bool) -> crate::quota::QuotaState {
    let store = app.state::<Quotas>().0.clone();
    if agent == AgentKind::Agy {
        let now = now_secs_i64();
        let version = || async { crate::provider::run_oneshot(&crate::provider::default_oneshot(AgentKind::Agy, crate::provider::OneShot::Version), std::time::Duration::from_secs(5), true).await };
        let usage = || async { crate::provider::run_oneshot(&agy_usage_spec(), std::time::Duration::from_secs(30), true).await };
        let (q, changed) = refresh_agy_quota_with(&store, force, now, version, usage).await;
        if changed {
            let _ = app.emit("quota-updated", &q);
        }
        return q;
    }
    let mgr = app.state::<Agents>().0.clone();
    let hub = app.state::<Probes>().0.clone();
    let cwd = allowed_dir(app, None);
    let now = now_secs_i64();
    let (q, updated) = refresh_quota_with(&store, &mgr, agent, force, now, || hub.request_codex(default_spec(AgentKind::Codex), cwd)).await;
    if updated {
        let _ = app.emit("quota-updated", &q);
    }
    q
}

/// Ask for a fresh quota read of `agent` in the background (`force` skips the 60 s rule); the
/// result arrives as `quota-updated`.
pub fn request_quota_read(app: &AppHandle, agent: AgentKind, force: bool) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        refresh_quota_app(&app, agent, force).await;
    });
}

/// The dock asks for the numbers now (opening the quota popover, the retry button).
#[tauri::command]
pub async fn refresh_quota(app: AppHandle, agent: AgentKind, force: bool) -> crate::quota::QuotaState {
    refresh_quota_app(&app, agent, force).await
}

/// A Codex probe read the account and the limits: the limits go to the store and the dock.
pub fn codex_extras_sink(app: AppHandle, quotas: Arc<crate::quota::QuotaStore>, providers: Arc<crate::provider::ProviderManager>) -> crate::agent::catalog::ExtrasSink {
    Arc::new(move |x| {
        let now = now_secs_i64();
        if let Some(a) = &x.account {
            providers.on_codex_account(a);
        }
        if let Some(q) = fold_codex_extras(&quotas, x, now) {
            let _ = app.emit("quota-updated", q);
        }
    })
}

/// What a Codex probe read goes into the store. Returns the state to announce, or None when
/// nothing changed. A signed-out account has no quota: the old numbers are erased (the CLI may
/// have signed out outside the app) and the empty state is announced.
pub fn fold_codex_extras(quotas: &crate::quota::QuotaStore, x: crate::agent::catalog::CodexExtras, now: i64) -> Option<crate::quota::QuotaState> {
    if x.account.as_ref().is_some_and(|a| !a.signed_in) {
        quotas.clear(AgentKind::Codex);
        return Some(quotas.get(AgentKind::Codex, now));
    }
    let limits = x.rate_limits?;
    let mut q = crate::quota::from_codex(&limits, now);
    if q.plan.is_none() {
        q.plan = x.account.and_then(|a| a.plan_type).or_else(|| quotas.raw(AgentKind::Codex).and_then(|o| o.plan));
    }
    quotas.put(q);
    quotas.note_read(AgentKind::Codex, now);
    Some(quotas.get(AgentKind::Codex, now))
}

/// Ask for a Codex account probe (no catalog probe covers it at the moment).
pub fn request_codex_probe(app: &AppHandle) {
    let cwd = allowed_dir(app, None);
    app.state::<Probes>().0.request_codex(default_spec(AgentKind::Codex), cwd);
}

/// Where each CLI stands: version, sign-in state, account kind (as last read).
#[tauri::command]
pub fn provider_status(providers: State<Providers>) -> Vec<crate::provider::ProviderStatus> {
    providers.0.all()
}

/// Read one CLI's status again (opening the Provider tab, the refresh button, after a sign-in).
#[tauri::command]
pub async fn refresh_provider(providers: State<'_, Providers>, agent: AgentKind) -> Result<crate::provider::ProviderStatus, String> {
    // macOS: a CLI installed since start-up may be in a folder only the shell profile adds.
    crate::agent::login_path::reload().await;
    Ok(providers.0.refresh_now(agent).await)
}

/// Start signing in to a CLI (its browser or terminal opens; progress arrives as `provider-updated`).
/// Errors: `busy`, `not_found`, `already_waiting`.
#[tauri::command]
pub fn login(providers: State<Providers>, agent: AgentKind) -> Result<(), String> {
    providers.0.login(agent)
}

/// Stop waiting for a sign-in (a terminal the user opened stays theirs to close).
#[tauri::command]
pub async fn cancel_login(providers: State<'_, Providers>, agent: AgentKind) -> Result<(), String> {
    providers.0.cancel_login(agent).await
}

/// Sign out. The dock asks the user first. Errors: `busy` (chats did not stop), `failed`.
#[tauri::command]
pub async fn logout(providers: State<'_, Providers>, agent: AgentKind) -> Result<(), String> {
    providers.0.logout(agent).await
}

/// A sign-in or sign-out finished: the catalog (models, commands) and Codex's quota are read again.
pub fn agent_changed(app: &AppHandle, agent: AgentKind) {
    // The account may be another one now: what was read or is still running under the previous
    // one goes first (its chats, probes, catalogs and quota), then everything is read again.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        app.state::<Agents>().0.discard_agent(agent).await;
        app.state::<Catalogs>().0.forget_agent(agent).await;
        let quotas = app.state::<Quotas>().0.clone();
        quotas.clear(agent);
        let _ = app.emit("quota-updated", quotas.get(agent, 0));
        refresh(&app, agent, allowed_dir(&app, None));
        if agent == AgentKind::Codex {
            request_quota_read(&app, agent, true);
        }
    });
}

/// Background quota read: every 10 minutes while the dock is visible, and when the dock is shown
/// with an expired window (Codex, agy). Claude's numbers cannot be read without a turn.
pub fn start_quota_timer(app: AppHandle) {
    use tauri::Listener;
    let a = app.clone();
    app.listen("dock-shown", move |_| {
        for agent in [AgentKind::Codex, AgentKind::Agy] {
            let expired = a.state::<Quotas>().0.get(agent, now_secs_i64()).windows.iter().any(|w| w.expired);
            if expired {
                request_quota_read(&a, agent, false);
            }
        }
    });
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(600));
        tick.tick().await; // the startup catalog probe already reads them
        loop {
            tick.tick().await;
            if crate::dock::CURRENT.lock().unwrap().is_some() {
                request_quota_read(&app, AgentKind::Codex, false);
                request_quota_read(&app, AgentKind::Agy, false);
            }
        }
    });
}

/// What a rate-limit item did to the store.
pub enum RateRoute {
    /// The store changed: this is the new raw state (announce its `effective` form).
    Updated(crate::quota::QuotaState),
    /// Codex's numbers must be read again.
    Reread,
    Nothing,
}

/// Fold one rate-limit item of `agent` into the store.
pub fn route_rate(store: &crate::quota::QuotaStore, agent: AgentKind, src: &crate::agent::telemetry::RateSource, now: i64) -> RateRoute {
    use crate::agent::telemetry::RateSource;
    use crate::quota::{apply_claude, merge_codex_push};
    let new = match (agent, src) {
        (AgentKind::Claude, RateSource::ClaudeEvent(info)) => apply_claude(store.raw(AgentKind::Claude), info, now),
        (AgentKind::Codex, RateSource::CodexPush(p)) => match store.raw(AgentKind::Codex).and_then(|prev| merge_codex_push(&prev, p, now)) {
            Some(q) => q,
            None => return RateRoute::Reread,
        },
        (AgentKind::Codex, RateSource::CodexReread) => return RateRoute::Reread,
        _ => return RateRoute::Nothing,
    };
    store.put(new.clone());
    RateRoute::Updated(new)
}

/// The saved context reading of a chat's agent session (None: nothing measured yet).
#[tauri::command]
pub fn context_of(hist: State<Hist>, conv_id: String, agent: AgentKind) -> Option<crate::context::ContextState> {
    if !valid_id(&conv_id) {
        return None;
    }
    hist.history.context(&conv_id, agent).ok().flatten()
}

/// Streamed text reaches the history at least every half second, even while an agent is quiet.
pub fn start_flusher(app: AppHandle, recorder: Arc<Recorder>) {
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(500));
        loop {
            tick.tick().await;
            let ended = recorder.flush_all();
            // A turn's end written only now (a retried write): the tray count changes with it.
            if !ended.is_empty() {
                refresh_running(&app);
            }
            for s in ended {
                tell_entry(&app, s);
            }
            for n in recorder.take_live() {
                let _ = app.emit("agent-event", n);
            }
            emit_context(&app, &recorder);
        }
    });
}

/// Saved conversations, newest first; `query` matches titles and message text.
#[tauri::command]
pub fn list_conversations(hist: State<Hist>, query: String, offset: u32, limit: u32) -> Vec<ConvSummary> {
    hist.history.list(&query, offset, limit.min(200)).unwrap_or_default()
}

/// A saved chat with what is buffered for it so far (a running reply continues from there).
#[tauri::command]
pub fn load_conversation(agents: State<Agents>, hist: State<Hist>, id: String) -> Option<Conversation> {
    // The turn is read first: a snapshot that shows it running names it (or one already ended).
    let turn = agents.0.turn_of(&id);
    hist.recorder.load(&id).map(|c| Conversation { turn: if c.running { turn } else { None }, ..c })
}

/// The dock shows conversation `id` (None: a new, unsaved one): its replies are seen.
#[tauri::command]
pub fn open_conversation(app: AppHandle, hist: State<Hist>, id: Option<String>) {
    let id = id.filter(|i| valid_id(i));
    if let Some(s) = hist.recorder.open_conv(id) {
        tell_entry(&app, s);
    }
    crate::notify::seen(&app);
}

/// The skills of a send, checked at the trust boundary: each must be one the agent's catalog
/// lists for the conversation's folder (a path is handed to the agent as a skill file).
pub fn allowed_skills(given: Vec<SkillRef>, cat: &crate::agent::catalog::Catalog, cwd: &str) -> Result<Vec<SkillRef>, String> {
    if given.is_empty() {
        return Ok(given);
    }
    if cat.status != crate::agent::catalog::CatalogStatus::Ready || cat.cwd != cwd {
        return Err("catalog_unknown".into());
    }
    if given.iter().all(|s| cat.skills.iter().any(|k| k.name == s.name && k.path == s.path)) {
        Ok(given)
    } else {
        // Not (or no longer) listed: the dock reads the catalog again and the draft comes back.
        Err("skill_unknown".into())
    }
}

/// Where a send to `agent` goes: a saved chat only to the agent it is set to (another one goes
/// through switch_agent first) and in its own folder; None for a new chat.
pub fn send_target(h: &History, conv: &str, agent: AgentKind, fresh: bool) -> Result<Option<PathBuf>, String> {
    let choice = h.choice(conv).map_err(|_| "history_failed".to_string())?;
    match choice {
        // A continuation of a chat that is gone (deleted meanwhile) never recreates it.
        None if !fresh => Err("not_found".into()),
        None => Ok(None),
        Some(_) if fresh => Err("bad_request".into()),
        Some(c) if c.agent != agent => Err("use_switch".into()),
        Some(_) => h.folder(conv).map_err(|_| "history_failed".to_string())?.map(|f| Some(PathBuf::from(f))).ok_or_else(|| "history_failed".into()),
    }
}

/// Switch a saved conversation to another agent: no turn may start meanwhile and none may be
/// running. Only the choice is written; the switch line comes with the next question.
pub fn switch_now(mgr: &SessionManager, h: &History, id: &str, choice: &ConvChoice) -> Result<(), String> {
    mgr.block(id);
    let r = (|| {
        if mgr.running(id) {
            return Err("busy".to_string());
        }
        match h.switch_choice(id, choice) {
            Ok(true) => Ok(()),
            Ok(false) => Err("not_found".into()),
            Err(_) => Err("history_failed".into()),
        }
    })();
    mgr.unblock(id);
    r
}

/// Switch the conversation to another agent (nothing is sent until the next message).
#[tauri::command]
pub fn switch_agent(agents: State<Agents>, hist: State<Hist>, id: String, choice: ConvChoice) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("bad_request".into());
    }
    hist.durable()?;
    switch_now(&agents.0, &hist.history, &id, &choice)
}

/// Model or thinking level changed within the same agent (another agent goes through
/// switch_agent): only a saved chat, only if it is still set to that agent (one conditional write).
pub fn choice_now(mgr: &SessionManager, h: &History, id: &str, choice: &ConvChoice) -> Result<(), String> {
    // Blocked meanwhile, like a switch: a send never sees half a change.
    mgr.block(id);
    let r = (|| {
        if mgr.running(id) {
            return Err("busy".to_string());
        }
        match h.set_choice_if_agent(id, choice).map_err(|_| "history_failed".to_string())? {
            1 => Ok(()),
            _ => match h.choice(id).map_err(|_| "history_failed".to_string())? {
                None => Err("not_found".into()),
                Some(_) => Err("use_switch".into()),
            },
        }
    })();
    mgr.unblock(id);
    r
}

#[tauri::command]
pub fn set_choice(agents: State<Agents>, hist: State<Hist>, id: String, choice: ConvChoice) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("bad_request".into());
    }
    hist.durable()?;
    choice_now(&agents.0, &hist.history, &id, &choice)
}

/// The user's name for a saved chat (empty: the automatic title again); allowed while it replies.
#[tauri::command]
pub fn rename_conversation(app: AppHandle, hist: State<Hist>, id: String, title: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("bad_request".into());
    }
    hist.durable()?;
    let s = hist.history.rename(&id, &title).map_err(|_| "history_failed".to_string())?.ok_or("not_found")?;
    tell_entry(&app, s);
    Ok(())
}

#[tauri::command]
pub async fn delete_conversation(app: AppHandle, id: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("bad_request".into());
    }
    app.state::<Hist>().durable()?;
    let mgr = app.state::<Agents>().0.clone();
    let history = app.state::<Hist>().history.clone();
    if !history.exists(&id).unwrap_or(false) {
        return Err("not_found".into());
    }
    let dir = app.path().app_data_dir().map_err(|_| "delete_failed".to_string())?;
    let files = app.state::<Hist>().files.clone();
    let recorder = app.state::<Hist>().recorder.clone();
    let gone = history.clone();
    // Forgotten and announced while the chat is still blocked (a send reusing the id comes after).
    let r = delete_now(&mgr, &history, &files, &dir, &id, |id| {
        recorder.forget(id);
        crate::notify::withdraw(&app, id);
        if let Ok(mut r) = app.state::<crate::recovery::Shared>().lock() { r.forget(id); }
        let _ = app.emit("conversation-deleted", serde_json::json!({ "id": id, "rev": gone.stamp() }));
    })
    .await;
    r.map(|_| ())
}

/// Delete the chats listed now; a chat started meanwhile is kept.
#[tauri::command]
pub async fn delete_all_conversations(app: AppHandle) -> Result<(), String> {
    app.state::<Hist>().durable()?;
    let mgr = app.state::<Agents>().0.clone();
    let history = app.state::<Hist>().history.clone();
    let dir = app.path().app_data_dir().map_err(|_| "delete_failed".to_string())?;
    let ids: Vec<String> = history.list("", 0, u32::MAX).map_err(|_| "delete_failed".to_string())?.into_iter().map(|s| s.id).collect();
    let files = app.state::<Hist>().files.clone();
    let recorder = app.state::<Hist>().recorder.clone();
    let gone = history.clone();
    let (_, failed, partial) = delete_many(&mgr, &history, &files, &dir, &ids, |id| {
        recorder.forget(id);
        crate::notify::withdraw(&app, id);
        if let Ok(mut r) = app.state::<crate::recovery::Shared>().lock() { r.forget(id); }
        let _ = app.emit("conversation-deleted", serde_json::json!({ "id": id, "rev": gone.stamp() }));
    })
    .await;
    if !failed.is_empty() {
        Err("delete_partial".into())
    } else if partial {
        Err("cleanup_partial".into())
    } else {
        Ok(())
    }
}

/// A transcript copy larger than this is re-encoded (whatever its size in pixels).
pub const THUMB_BYTES: usize = 192 * 1024;

/// A saved image as a data URL (only files Edgemate saved itself); with `max`, a copy at most
/// `max` pixels wide and high (what the transcript shows; the original is read for the lightbox).
/// Errors: "not_found" (the file is gone), "read_failed" (could not be read now: try again
/// later), "bad_attachment" (not an image Edgemate saved).
pub fn image_url(data_dir: &Path, path: &Path, max: Option<u32>) -> Result<String, String> {
    use crate::attachments::{classify, sniff, Owned};
    use base64::Engine;
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    // Only a name Edgemate gives, directly in its own folder, is looked at: every other path gets
    // the same answer whatever exists there (the page learns nothing about the user's files).
    let ours = crate::attachments::managed_name(path) && path.parent().and_then(|p| p.canonicalize().ok()).is_some_and(|p| Some(p) == crate::attachments::owned_dir(data_dir));
    if !ours {
        return Err("bad_attachment".into());
    }
    let real = match classify(data_dir, path) {
        Owned::Mine(r) => r,
        Owned::Unknown => return Err("read_failed".into()),
        Owned::Not => return Err(if std::fs::symlink_metadata(path).is_err_and(|e| gone(&e)) { "not_found" } else { "bad_attachment" }.into()),
    };
    let bytes = std::fs::read(&real).map_err(|e| if gone(&e) { "not_found" } else { "read_failed" }.to_string())?;
    let bad = || "bad_attachment".to_string();
    if bytes.len() > crate::attachments::MAX_BYTES {
        return Err(bad());
    }
    let mime = sniff(&bytes).ok_or_else(bad)?;
    let enc = |mime: &str, b: &[u8]| format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(b));
    let Some(max) = max else { return Ok(enc(mime, &bytes)) };
    let img = image::load_from_memory(&bytes).map_err(|_| bad())?;
    // Small and light enough: the file itself. Otherwise a re-encoded copy (one frame of a GIF),
    // so a transcript never holds originals.
    if img.width() <= max && img.height() <= max && bytes.len() <= THUMB_BYTES {
        return Ok(enc(mime, &bytes));
    }
    let mut small = if img.width() <= max && img.height() <= max { img } else { img.thumbnail(max, max) };
    // JPEG unless some pixel is see-through; a see-through PNG is halved until it is light.
    let clear = small.color().has_alpha() && small.to_rgba8().pixels().any(|p| p.0[3] < 255);
    loop {
        let mut out = std::io::Cursor::new(Vec::new());
        if !clear {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80).encode_image(&small.to_rgb8()).map_err(|_| bad())?;
            return Ok(enc("image/jpeg", out.get_ref()));
        }
        small.write_to(&mut out, image::ImageFormat::Png).map_err(|_| bad())?;
        if out.get_ref().len() <= THUMB_BYTES || small.width().max(small.height()) <= 64 {
            return Ok(enc("image/png", out.get_ref()));
        }
        small = small.thumbnail(small.width() / 2, small.height() / 2);
    }
}

/// A saved image of a conversation (see `image_url`), read off the main thread.
#[tauri::command]
pub async fn image_data(app: AppHandle, path: String, max: Option<u32>) -> Result<String, String> {
    let data_dir = app.path().app_data_dir().map_err(|_| "read_failed".to_string())?;
    let max = max.map(|m| m.clamp(32, 2048));
    tauri::async_runtime::spawn_blocking(move || image_url(&data_dir, Path::new(&path), max)).await.map_err(|_| "read_failed".to_string())?
}

#[tauri::command]
pub async fn cancel_prompt(agents: State<'_, Agents>, hist: State<'_, Hist>, conv_id: String, turn_id: Option<u64>, req: Option<u64>) -> Result<(), String> {
    match (turn_id, req) {
        (Some(t), _) => {
            agents.0.cancel_turn(&conv_id, t).await;
        }
        // A send not acknowledged yet: stopped by its request (its turn, if reserved already).
        (None, Some(r)) => {
            if let Some(t) = hist.requests.stop(r, &conv_id) {
                agents.0.cancel_turn(&conv_id, t).await;
            }
        }
        (None, None) => agents.0.cancel(&conv_id).await,
    }
    Ok(())
}

async fn dialog_hook(app: &AppHandle, begin: bool) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let h = app.clone();
    if app
        .run_on_main_thread(move || {
            if let Some(win) = h.get_webview_window(crate::shell::DOCK) {
                if begin {
                    crate::dock::platform().dialog_begin(&win);
                } else {
                    crate::dock::platform().dialog_end(&win);
                }
            }
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), rx).await;
    }
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    dialog_hook(&app, true).await;
    let p = app.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok());
    dialog_hook(&app, false).await;
    let p = p?;
    app.state::<AppState>().picked.lock().unwrap().insert(p.clone());
    Some(p.display().to_string())
}

// ---- settings: hotkeys, autostart, default folder ----

fn hotkey_of<'a>(cfg: &'a AppConfig, action: &str) -> Option<&'a str> {
    match action {
        "toggle" => Some(&cfg.hotkey_toggle),
        "new_chat" => Some(&cfg.hotkey_new_chat),
        "model" => Some(&cfg.hotkey_model),
        _ => None,
    }
}

/// `cur` with the hotkey of `action` set to `spec`, if that is allowed: a valid hotkey that no
/// other action has (compared as keys, not as text). The toggle hotkey is a system one: `replace`
/// swaps it (old, new) and may refuse it; it is called only for a change that passed every check.
pub fn apply_hotkey(cur: &AppConfig, action: &str, spec: &str, replace: &mut dyn FnMut(&str, &str) -> Result<(), HotkeyError>) -> Result<AppConfig, HotkeyError> {
    let own = hotkey_of(cur, action).ok_or(HotkeyError::Invalid)?;
    let spec = spec.trim();
    let sc = crate::shell::validate_hotkey(spec)?;
    for other in ["toggle", "new_chat", "model"].into_iter().filter(|a| *a != action) {
        if hotkey_of(cur, other).and_then(|o| crate::shell::parse_hotkey(o).ok()) == Some(sc) {
            return Err(HotkeyError::Duplicate);
        }
    }
    if action == "toggle" {
        replace(own, spec)?;
    }
    let mut n = cur.clone();
    put_hotkey(&mut n, action, spec);
    Ok(n)
}

/// Set the hotkey of `action` in `c` and nothing else (the live config may have changed since the
/// snapshot a change was checked against).
fn put_hotkey(c: &mut AppConfig, action: &str, spec: &str) {
    let slot = match action {
        "toggle" => &mut c.hotkey_toggle,
        "new_chat" => &mut c.hotkey_new_chat,
        _ => &mut c.hotkey_model,
    };
    *slot = spec.to_string();
}

/// Set one hotkey ("toggle", "new_chat" or "model"). A refused one changes nothing.
#[tauri::command]
pub fn set_hotkey(app: AppHandle, action: String, spec: String) -> Result<AppConfig, HotkeyError> {
    let cur = app.state::<AppState>().config.lock().unwrap().clone();
    let new = apply_hotkey(&cur, &action, &spec, &mut |o, n| crate::shell::replace_global_hotkey(&app, o, n))?;
    let value = hotkey_of(&new, &action).unwrap_or_default().to_string();
    crate::commit_config(&app, |c| put_hotkey(c, &action, &value))
    .map_err(|_| {
        // Not saved: the system hotkey goes back to what the file still says.
        if action == "toggle" {
            let _ = crate::shell::replace_global_hotkey(&app, &new.hotkey_toggle, &cur.hotkey_toggle);
        }
        HotkeyError::Save
    })
}

/// `cur` with autostart set to `enabled` once the OS did it; an OS failure is returned as it is.
pub fn apply_autostart(cur: &AppConfig, enabled: bool, os: impl FnOnce(bool) -> Result<(), String>) -> Result<AppConfig, String> {
    os(enabled)?;
    Ok(AppConfig { autostart: enabled, ..cur.clone() })
}

/// Make the config say what the OS says (the user may have changed it elsewhere). True when the
/// config changed. `None`: the OS could not say, nothing changes.
pub fn sync_autostart(cfg: &mut AppConfig, os: Option<bool>) -> bool {
    match os {
        Some(v) if v != cfg.autostart => {
            cfg.autostart = v;
            true
        }
        _ => false,
    }
}

/// Set autostart in the OS, then save it; when saving fails the OS goes back to what the file says.
pub fn set_autostart_with(cur: &AppConfig, enabled: bool, mut os: impl FnMut(bool) -> Result<(), String>, save: impl FnOnce() -> Result<AppConfig, String>) -> Result<AppConfig, String> {
    apply_autostart(cur, enabled, &mut os)?;
    save().inspect_err(|_| {
        let _ = os(cur.autostart);
    })
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<AppConfig, String> {
    let cur = app.state::<AppState>().config.lock().unwrap().clone();
    set_autostart_with(&cur, enabled, |e| crate::autostart::apply(&app, e), || crate::commit_config(&app, |c| c.autostart = enabled))
}

/// What the folder dialog gave: nothing (cancelled), or an absolute folder that now exists.
pub async fn choose_folder_with(pick: impl std::future::Future<Output = Option<PathBuf>>) -> Result<Option<PathBuf>, String> {
    let Some(p) = pick.await else { return Ok(None) };
    if !p.is_absolute() {
        return Err("not an absolute path".into());
    }
    std::fs::create_dir_all(&p).map_err(|e| e.to_string())?;
    Ok(Some(p))
}

/// Pick the folder new chats start in. The dialog does not block the app; cancelling gives None.
#[tauri::command]
pub async fn choose_default_folder(app: AppHandle) -> Result<Option<AppConfig>, String> {
    use tauri_plugin_dialog::DialogExt;
    dialog_hook(&app, true).await;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |p| {
        let _ = tx.send(p.and_then(|f| f.into_path().ok()));
    });
    let picked = rx.await.ok().flatten();
    dialog_hook(&app, false).await;
    let Some(dir) = choose_folder_with(async { picked }).await? else { return Ok(None) };
    let cfg = crate::commit_config(&app, |c| c.default_cwd = dir.clone())?;
    app.state::<AppState>().picked.lock().unwrap().insert(dir);
    // Models, commands and skills depend on the folder.
    refresh_all_catalogs(&app);
    Ok(Some(cfg))
}

static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Try the unsaved history writes again a few times (`saved` gets the list entry of each chat
/// whose end was written meanwhile); returns how many are still unsaved.
pub async fn drain_unsaved(rec: &Recorder, tries: u32, pause: std::time::Duration, mut saved: impl FnMut(ConvSummary)) -> usize {
    for i in 0..tries {
        for s in rec.flush_all() {
            saved(s);
        }
        if rec.unsaved() == 0 || i + 1 == tries {
            break;
        }
        tokio::time::sleep(pause).await;
    }
    rec.unsaved()
}

/// Who asked to quit: the user (menu, tray) is asked about unsaved answers; a signal (logout,
/// Ctrl+C in a terminal, `kill`) is not answered by anyone, so it always quits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QuitFrom {
    User,
    Signal,
}

/// What to do with a `RunEvent::ExitRequested`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExitAction {
    /// Triggered by our own `app.exit(code)`: let the runtime finish exiting.
    PassThrough,
    /// Triggered by the OS (e.g. macOS Cmd+Q): route through `commands::quit`.
    Quit,
}

pub fn exit_action(code: Option<i32>) -> ExitAction {
    match code {
        Some(_) => ExitAction::PassThrough,
        None => ExitAction::Quit,
    }
}

pub fn quit_is_forced(from: QuitFrom) -> bool {
    from == QuitFrom::Signal
}

/// Stop every agent and wait until their processes are gone, then exit. Writes the history could
/// not take yet are tried again; if some still fail, the app stays open and the dock asks the user
/// (try again, stay, or quit without them) unless `force`. Repeated calls are ignored.
pub fn quit(app: &AppHandle, force: bool) {
    if QUITTING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let mgr = app.state::<Agents>().0.clone();
    let app = app.clone();
    let catalogs = app.state::<Catalogs>().0.clone();
    let probes = app.state::<Probes>().0.clone();
    let providers = app.state::<Providers>().0.clone();
    tauri::async_runtime::spawn(async move {
        if !mgr.shutdown_all().await {
            // Some turn or process did not stop in time: its running answer is marked interrupted
            // when the history opens next.
            eprintln!("edgemate: quit did not wait for every agent turn to end");
        }
        let rec = app.state::<Hist>().recorder.clone();
        let left = drain_unsaved(&rec, 5, std::time::Duration::from_millis(400), |s| {
            tell_entry(&app, s);
        })
        .await;
        for n in rec.take_live() {
            let _ = app.emit("agent-event", n);
        }
        if left > 0 && !force {
            // An answer the user saw would be lost: ask first (agents start again on the next send).
            mgr.reopen();
            crate::updater::quit_blocked(&app);
            QUITTING.store(false, std::sync::atomic::Ordering::SeqCst);
            crate::shell::show(&app);
            let _ = app.emit("quit-blocked", left);
            return;
        }
        if left > 0 {
            eprintln!("edgemate: quit without {left} unsaved history write(s), as asked");
        }
        providers.shutdown().await;
        probes.shutdown().await;
        catalogs.shutdown().await;
        crate::terminal::cleanup_command_files();
        crate::agent::process::guard_quit();
        // Release the dock reservation synchronously on the main thread before exiting.
        let (tx, rx) = tokio::sync::oneshot::channel();
        let dock_app = app.clone();
        if app
            .run_on_main_thread(move || {
                if let Some(win) = dock_app.get_webview_window(crate::shell::DOCK) {
                    crate::dock::platform().quit(&dock_app, &win);
                }
                let _ = tx.send(());
            })
            .is_ok()
        {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), rx).await;
        }
        // Update clicked: install now that every agent is stopped, then start the new version.
        if crate::updater::install_on_quit(&app) {
            app.restart();
        }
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
            quit(&app, quit_is_forced(QuitFrom::Signal));
        });
    }
    #[cfg(not(unix))]
    let _ = app;
}

/// Quit; `force`: also when some history writes could not be saved (the user chose to).
/// `again`: an answer (Retry, Quit anyway) of the unsaved-answers question.
#[tauri::command]
pub fn quit_app(app: AppHandle, force: Option<bool>, again: Option<bool>) -> Result<(), String> {
    if !crate::updater::quit_requested(&app, again.unwrap_or(false)) {
        return Err("busy".into()); // an update never cuts off a running answer
    }
    quit(&app, force.unwrap_or(false));
    Ok(())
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

/// What Settings shows about moving other windows aside: "unsupported" (not macOS), "off" (switch
/// off), "needs_permission" (no Accessibility), "on". `trusted` is only asked when it matters.
pub(crate) fn push_status(supported: bool, enabled: bool, trusted: impl FnOnce() -> bool) -> &'static str {
    if !supported {
        "unsupported"
    } else if !enabled {
        "off"
    } else if !trusted() {
        "needs_permission"
    } else {
        "on"
    }
}

#[tauri::command]
pub fn mac_push_status(app: tauri::AppHandle) -> &'static str {
    let enabled = app.state::<crate::AppState>().config.lock().unwrap().mac_push_windows;
    #[cfg(target_os = "macos")]
    let trusted = || crate::dock::macos_ax::trusted(false);
    #[cfg(not(target_os = "macos"))]
    let trusted = || false;
    let status = push_status(cfg!(target_os = "macos"), enabled, trusted);
    // Settings asks again when the user returns from System Settings: the dock that is showing
    // follows the permission that was just granted or taken away.
    #[cfg(target_os = "macos")]
    crate::dock::macos::refresh_reserved(&app);
    status
}

/// Open System Settings at Privacy > Accessibility (macOS), so the user can allow Edgemate.
#[tauri::command]
pub fn open_accessibility_settings(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility", None::<&str>)
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("unsupported".into())
    }
}

/// Open a file an answer's link names, with the system handler (never in the dock webview).
/// The page names only the chat; whether it exists comes from Rust's own state.
/// Only an existing file of an approved type on a local drive (anywhere on it); the chat must
/// exist with its saved folder. A refusal is a code the page shows (`unknown_chat`, `not_found`,
/// `unsupported_type`, `invalid_path`, `open_failed`).
#[tauri::command]
pub async fn open_local_file(app: AppHandle, conv: String, path: String) -> Result<(), String> {
    let h = app.state::<Hist>().history.clone();
    let real = tauri::async_runtime::spawn_blocking(move || {
        let root = crate::local_file::chat_folder(&h, &conv)?;
        crate::local_file::resolve_for_open(&root, &path)
    })
    .await
    .map_err(|_| "open_failed".to_string())??;
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_path(crate::local_file::for_shell(&real), None::<&str>).map_err(|_| "open_failed".to_string())
}

#[tauri::command]
pub fn install_hint(agent: AgentKind) -> crate::agent::InstallHint {
    crate::agent::install_hint(agent)
}

/// The user's answer to a permission request shown on a card. A request no longer waiting
/// (answered, or denied by Stop) gives `not_found`, which the page ignores.
#[tauri::command]
pub fn answer_approval(conv: String, id: String, answer: crate::agent::approval::ApprovalAnswer) -> Result<(), String> {
    if !valid_id(&conv) {
        return Err("bad_request".into());
    }
    if crate::agent::approval::BROKER.answer(&conv, &id, answer) { Ok(()) } else { Err("not_found".into()) }
}

/// The permission requests of a chat still waiting for the user (a chat opened again, a followed
/// chat or a reloaded page shows their cards from this; titles bounded like tool titles).
#[tauri::command]
pub fn pending_approvals(conv: String) -> Vec<crate::agent::approval::Pending> {
    if !valid_id(&conv) {
        return vec![];
    }
    crate::agent::approval::BROKER.pending(&conv).into_iter().map(|mut p| { p.title = crate::history::bound_title(&p.title); p }).collect()
}

/// The agent's own interactive CLI, bare: no session to resume, no prompt, no permission flags
/// (a terminal opened for a TUI-only `/` command never touches the chat's live session).
pub fn cli_terminal_parts(agent: AgentKind) -> (String, Vec<String>) {
    let program = match agent {
        AgentKind::Claude => "claude",
        AgentKind::Codex => "codex",
        AgentKind::Agy => "agy",
    };
    (program.to_string(), vec![])
}

/// The folder a CLI terminal starts in: a saved chat's own folder (kept in the history, so a
/// changed default never moves it), else the folder the page names if it is the default or a known
/// one (`resolve_dir`), else the default. It must exist.
pub fn terminal_folder(saved: Option<String>, asked: Option<&str>, default: &Path, known: &HashSet<PathBuf>) -> Result<PathBuf, String> {
    let dir = match saved {
        Some(f) => PathBuf::from(f),
        None => resolve_dir(asked, default, known),
    };
    if dir.is_dir() { Ok(dir) } else { Err("bad_folder".into()) }
}

/// Open the agent's own CLI in a system terminal in the chat's folder, for `/` commands that only
/// exist in its TUI. Nothing of the chat is passed to it.
#[tauri::command]
pub async fn open_cli_terminal(app: AppHandle, agent: AgentKind, conv: Option<String>, folder: Option<String>) -> Result<(), String> {
    let saved = conv.filter(|c| valid_id(c)).and_then(|c| app.state::<Hist>().history.folder(&c).ok().flatten());
    let st = app.state::<AppState>();
    let default = st.config.lock().unwrap().default_cwd.clone();
    let known = known_folders(&st.picked.lock().unwrap(), &app.state::<Hist>().history);
    let dir = terminal_folder(saved, folder.as_deref(), &default, &known)?;
    let (program, args) = cli_terminal_parts(agent);
    let bin = crate::agent::launch::find_program(&program).ok_or("not_found")?;
    // Off the main thread: a launcher that fails is waited for a moment before the next is tried.
    let opened = tauri::async_runtime::spawn_blocking(move || crate::terminal::launch_in(&bin, &args, Some(&dir))).await.unwrap_or(false);
    if opened { Ok(()) } else { Err("terminal_failed".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cli_terminal_is_the_bare_cli() {
        use crate::config::AgentKind;
        assert_eq!(cli_terminal_parts(AgentKind::Claude), ("claude".to_string(), Vec::<String>::new()));
        assert_eq!(cli_terminal_parts(AgentKind::Codex), ("codex".to_string(), Vec::<String>::new()));
        assert_eq!(cli_terminal_parts(AgentKind::Agy), ("agy".to_string(), Vec::<String>::new()));
    }

    #[test]
    fn a_cli_terminal_starts_in_the_chats_own_folder() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let known: HashSet<PathBuf> = [a.clone()].into();
        // A saved chat keeps its folder even when the default changed since (the dock then says null).
        assert_eq!(terminal_folder(Some(a.display().to_string()), None, &b, &known), Ok(a.clone()));
        // A new chat: the folder the page names only if it is the default or a known one.
        assert_eq!(terminal_folder(None, Some(&a.display().to_string()), &b, &known), Ok(a.clone()));
        assert_eq!(terminal_folder(None, Some("/somewhere/else"), &b, &known), Ok(b.clone()));
        assert_eq!(terminal_folder(None, None, &b, &known), Ok(b.clone()));
        assert_eq!(terminal_folder(Some(d.path().join("gone").display().to_string()), None, &b, &known), Err("bad_folder".to_string()));
    }

    use crate::agent::ToolKind;
    use crate::agent::telemetry::RateSource;
    use crate::quota::{QuotaState, QuotaStore, WindowKind};
    use serde_json::json;

    fn store() -> QuotaStore {
        QuotaStore::new(tempfile::tempdir().unwrap().keep())
    }

    #[test]
    fn sink_merges_claude_events_into_the_store() {
        let s = store();
        let ev = |ty: &str, u: f64| RateSource::ClaudeEvent(json!({"status":"allowed","rateLimitType":ty,"utilization":u,"resetsAt":4102444800i64}));
        let a = route_rate(&s, AgentKind::Claude, &ev("five_hour", 0.3), 10);
        assert!(matches!(a, RateRoute::Updated(ref q) if q.windows.len() == 1));
        let b = route_rate(&s, AgentKind::Claude, &ev("seven_day", 0.5), 11);
        let RateRoute::Updated(q) = b else { panic!() };
        assert_eq!(q.windows.len(), 2);
        assert_eq!(s.raw(AgentKind::Claude).unwrap().windows.len(), 2, "stored");
        assert_eq!(q.windows[0].kind, WindowKind::FiveHour);
        // A Claude event for another agent's slot is not mixed in.
        assert!(s.raw(AgentKind::Codex).is_none());
    }

    #[test]
    fn sink_sparse_codex_push_keeps_other_buckets() {
        let s = store();
        let w = |id: &str, name: &str, p: u32| json!({"limitId": id, "limitName": name, "primary": {"usedPercent": p, "windowDurationMins": 300, "resetsAt": 4102444800i64}, "planType": "pro"});
        let full = json!({"rateLimits": w("codex", "Codex", 10), "rateLimitsByLimitId": {"codex": w("codex", "Codex", 10), "other": w("other", "Other", 20)}, "ordinaryUsageAllowed": true});
        s.put(crate::quota::from_codex(&full, 1));
        let r = route_rate(&s, AgentKind::Codex, &RateSource::CodexPush(json!({"rateLimits": w("codex", "Codex", 77)})), 5);
        let RateRoute::Updated(q) = r else { panic!() };
        let pct = |id: &str| q.windows.iter().find(|x| x.id == id).unwrap().used_percent;
        assert_eq!((pct("codex.primary"), pct("other.primary")), (Some(77), Some(20)));
        assert_eq!(s.raw(AgentKind::Codex).unwrap().windows.len(), 2);
        // An unknown bucket (or no state yet) asks for a fresh read and stores nothing new.
        let r = route_rate(&s, AgentKind::Codex, &RateSource::CodexPush(json!({"rateLimits": w("new", "N", 1)})), 6);
        assert!(matches!(r, RateRoute::Reread));
        let empty = store();
        assert!(matches!(route_rate(&empty, AgentKind::Codex, &RateSource::CodexPush(json!({"rateLimits": w("codex", "C", 1)})), 6), RateRoute::Reread));
        assert!(empty.raw(AgentKind::Codex).is_none());
        assert!(matches!(route_rate(&empty, AgentKind::Codex, &RateSource::CodexReread, 6), RateRoute::Reread));
        // agy's quota is read by `agy usage`, never taken from another agent's events.
        assert!(matches!(route_rate(&empty, AgentKind::Agy, &RateSource::CodexReread, 6), RateRoute::Nothing));
    }

    #[test]
    fn codex_extras_fold_into_the_quota_store() {
        use crate::agent::catalog::{AccountInfo, CodexExtras};
        let s = store();
        let limits = json!({"rateLimits": {"limitId": "codex", "primary": {"usedPercent": 30, "windowDurationMins": 300, "resetsAt": 4102444800i64}, "planType": "pro"}, "ordinaryUsageAllowed": true});
        let acct = |signed_in| Some(AccountInfo { signed_in, kind: None, plan_type: None });
        // Signed in with numbers: stored, to be announced.
        let q = fold_codex_extras(&s, CodexExtras { account: acct(true), rate_limits: Some(limits.clone()) }, 10).expect("announce");
        assert_eq!(q.windows[0].used_percent, Some(30));
        assert!(s.raw(AgentKind::Codex).is_some());
        // Signed in, no numbers this time: nothing changes.
        assert!(fold_codex_extras(&s, CodexExtras { account: acct(true), rate_limits: None }, 11).is_none());
        assert!(s.raw(AgentKind::Codex).is_some());
        // Signed out outside the app (the CLI): the old account's numbers go and the dock is told.
        let q = fold_codex_extras(&s, CodexExtras { account: acct(false), rate_limits: None }, 12).expect("announce the empty state");
        assert!(q.windows.is_empty() && q.plan.is_none());
        assert!(s.raw(AgentKind::Codex).is_none(), "stale numbers of the old account stay");
        // Nothing known about the account and no numbers: nothing to say.
        assert!(fold_codex_extras(&s, CodexExtras { account: None, rate_limits: None }, 13).is_none());
        // Numbers read for a signed-out account are not stored either.
        assert!(fold_codex_extras(&s, CodexExtras { account: acct(false), rate_limits: Some(limits) }, 14).is_some_and(|q| q.windows.is_empty()));
        assert!(s.raw(AgentKind::Codex).is_none());
    }

    #[test]
    fn an_approval_title_is_bounded_like_a_tool_title() {
        let long = "x".repeat(5000);
        let e = ui_event(AgentEvent::Approval { conv_id: "c".into(), id: "a".into(), kind: crate::agent::ToolKind::Command, title: long, always: false, once: true }).unwrap();
        let AgentEvent::Approval { title, .. } = e else { panic!() };
        assert!(title.chars().count() <= 300, "{}", title.len());
    }

    #[test]
    fn ui_event_never_carries_telemetry() {
        // The quota error reaches the dock as a code only; quota and context numbers have no
        // AgentEvent form at all, and notices stay with the recorder.
        let e = AgentEvent::Error { conv_id: "c".into(), code: crate::agent::ErrorCode::QuotaExceeded, hint: None };
        let j = serde_json::to_value(ui_event(e).unwrap()).unwrap();
        assert_eq!(j, json!({"type":"error","conv_id":"c","code":"quota_exceeded","hint":null}));
        assert!(ui_event(AgentEvent::Notice { conv_id: "c".into(), code: "x".into() }).is_none());
        let _: Option<QuotaState> = None;
    }

    fn codex_chat() -> crate::history::History {
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Codex, model: None, effort: None };
        h.ensure_conversation("c", "/w", &c, 1).unwrap();
        h
    }

    #[test]
    fn a_saved_chat_is_sent_only_to_its_agent_and_folder() {
        use crate::config::AgentKind;
        let h = codex_chat();
        assert_eq!(send_target(&h, "c", AgentKind::Claude, false), Err("use_switch".to_string()));
        assert_eq!(send_target(&h, "c", AgentKind::Codex, false), Ok(Some(PathBuf::from("/w"))));
        assert_eq!(send_target(&h, "new", AgentKind::Claude, true), Ok(None));
        // A continuation of a chat that is gone never recreates it; a new chat never reuses an id.
        assert_eq!(send_target(&h, "gone", AgentKind::Codex, false), Err("not_found".to_string()));
        assert_eq!(send_target(&h, "c", AgentKind::Codex, true), Err("bad_request".to_string()));
    }

    #[tokio::test]
    async fn a_model_change_needs_the_saved_chat_and_its_agent() {
        use crate::agent::manager::SessionManager;
        use crate::config::AgentKind;
        let mgr = SessionManager::new(|_| crate::agent::launch::LaunchSpec { permission: Default::default(), kind: AgentKind::Agy, program: "false".into(), args: vec![], envs: vec![] });
        let h = codex_chat();
        let codex = |m: &str| crate::history::ConvChoice { agent: AgentKind::Codex, model: Some(m.into()), effort: None };
        assert_eq!(choice_now(&mgr, &h, "missing", &codex("m")), Err("not_found".to_string()));
        assert_eq!(choice_now(&mgr, &h, "c", &crate::history::ConvChoice { agent: AgentKind::Claude, model: None, effort: None }), Err("use_switch".to_string()));
        assert_eq!(choice_now(&mgr, &h, "c", &codex("gpt-b")), Ok(()));
        assert_eq!(h.choice("c").unwrap().unwrap().model.as_deref(), Some("gpt-b"));
    }

    #[tokio::test]
    async fn a_switch_changes_the_choice_or_is_refused() {
        use crate::agent::manager::SessionManager;
        use crate::config::AgentKind;
        let mgr = SessionManager::new(|_| crate::agent::launch::LaunchSpec { permission: Default::default(), kind: AgentKind::Agy, program: "false".into(), args: vec![], envs: vec![] });
        let h = codex_chat();
        let claude = crate::history::ConvChoice { agent: AgentKind::Claude, model: Some("m".into()), effort: None };
        assert_eq!(switch_now(&mgr, &h, "missing", &claude), Err("not_found".to_string()));
        let t = mgr.reserve_for("c", AgentKind::Codex).unwrap();
        assert_eq!(switch_now(&mgr, &h, "c", &claude), Err("busy".to_string()));
        mgr.release("c", t);
        assert_eq!(switch_now(&mgr, &h, "c", &claude), Ok(()));
        assert_eq!(h.choice("c").unwrap().unwrap().agent, AgentKind::Claude);
        // No line yet: it comes with the next question (`insert_send`).
        assert!(!h.load("c").unwrap().unwrap().messages.iter().any(|m| m.text.starts_with("switched:")));
        assert!(mgr.reserve_for("c", AgentKind::Claude).is_ok(), "the chat is not left blocked");
    }

    #[test]
    fn only_skills_the_catalog_lists_are_sent() {
        use crate::agent::catalog::{Catalog, CatalogStatus, SkillInfo};
        let mut cat = Catalog::empty(crate::config::AgentKind::Codex, CatalogStatus::Ready);
        cat.cwd = "/w".into();
        cat.skills = vec![SkillInfo { name: "review".into(), description: String::new(), path: "/w/.codex/skills/review/SKILL.md".into() }];
        let ok = SkillRef { name: "review".into(), path: "/w/.codex/skills/review/SKILL.md".into() };
        assert_eq!(allowed_skills(vec![ok.clone()], &cat, "/w"), Ok(vec![ok.clone()]));
        let forged = SkillRef { name: "review".into(), path: "/home/u/.ssh/id_ed25519".into() };
        assert_eq!(allowed_skills(vec![forged], &cat, "/w"), Err("skill_unknown".to_string()));
        // Another folder's catalog, or one still loading, cannot vouch for a skill here.
        assert_eq!(allowed_skills(vec![ok.clone()], &cat, "/other"), Err("catalog_unknown".to_string()));
        cat.status = CatalogStatus::Loading;
        assert_eq!(allowed_skills(vec![ok], &cat, "/w"), Err("catalog_unknown".to_string()));
    }

    #[test]
    fn a_stop_before_the_turn_is_known_still_reaches_it() {
        let r = Requests::default();
        r.open(7, "c");
        assert_eq!(r.stop(7, "c"), None, "no turn yet: the send is marked stopped");
        assert!(r.stopped(7));
        assert!(r.attach(7, 41), "the turn reserved afterwards is stopped at once");
        r.open(8, "c");
        assert!(!r.attach(8, 42));
        assert_eq!(r.stop(8, "c"), Some(42), "a known turn is stopped by its id");
        r.close(8);
        assert_eq!(r.stop(8, "c"), None, "a finished send has nothing to stop");
    }

    #[tokio::test]
    async fn quit_waits_for_unsaved_answers_and_says_how_many() {
        let h = Arc::new(crate::history::History::open_in_memory().unwrap());
        let rec = Recorder::new(h.clone(), Default::default());
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Codex, model: None, effort: None };
        let p = plan_send(&h, "c", "/w", &c, "q", "q", &[], 1).unwrap();
        rec.begin_turn("c", p.answer, c.agent, false, None);
        rec.on_event(&AgentEvent::TextDelta { conv_id: "c".into(), text: "SEEN-ANSWER".into() }, 2);
        h.fail_writes(true);
        rec.on_event(&AgentEvent::TurnEnd { conv_id: "c".into(), stop_reason: "end_turn".into() }, 3);
        let mut saved = vec![];
        assert_eq!(drain_unsaved(&rec, 3, std::time::Duration::ZERO, |s| saved.push(s.id)).await, 1, "still unsaved: quit asks first");
        h.fail_writes(false);
        assert_eq!(drain_unsaved(&rec, 3, std::time::Duration::ZERO, |s| saved.push(s.id)).await, 0);
        assert_eq!(saved, vec!["c".to_string()], "the list learns of the chat saved meanwhile");
        assert!(quit_is_forced(QuitFrom::Signal) && !quit_is_forced(QuitFrom::User), "a signal never waits for the user");
        assert_eq!(h.load("c").unwrap().unwrap().messages[1].text, "SEEN-ANSWER");
    }

    #[test]
    fn a_tool_reaches_the_dock_once_and_again_only_when_relabelled() {
        let tool = |title: &str| AgentEvent::Tool { conv_id: "c".into(), call_id: "f1".into(), kind: ToolKind::FileEdit, title: title.into() };
        let mut f = UiFilter::default();
        assert!(f.pass(tool("/a")).is_some());
        assert_eq!(f.pass(tool("/a")), None, "the same call, repeated");
        assert!(f.pass(tool("/a\n/b")).is_some(), "the same call, relabelled: the dock updates its title");
        assert!(f.pass(AgentEvent::Tool { conv_id: "c".into(), call_id: "f2".into(), kind: ToolKind::Command, title: "ls".into() }).is_some());
    }

    #[test]
    fn thinking_reaches_the_dock_once_until_something_else_happens() {
        let think = || AgentEvent::Thinking { conv_id: "c".into() };
        let mut f = UiFilter::default();
        assert_eq!(f.pass(think()), Some(think()));
        assert_eq!(f.pass(think()), None);
        assert_eq!(f.pass(think()), None);
        assert!(f.pass(AgentEvent::TextDelta { conv_id: "c".into(), text: "x".into() }).is_some());
        assert_eq!(f.pass(think()), Some(think()), "thinking again after text");
    }

    #[test]
    fn a_status_reaches_the_dock_when_it_changes() {
        use crate::agent::StatusCode;
        let st = |code, attempt| AgentEvent::Status { conv_id: "c".into(), code, attempt, max: None, delay_ms: None };
        let mut f = UiFilter::default();
        assert_eq!(f.pass(st(StatusCode::Clear, None)), None, "nothing to clear");
        assert!(f.pass(st(StatusCode::Compacting, None)).is_some());
        assert_eq!(f.pass(st(StatusCode::Compacting, None)), None);
        assert!(f.pass(st(StatusCode::Clear, None)).is_some());
        assert!(f.pass(st(StatusCode::Retrying, Some(1))).is_some());
        assert!(f.pass(st(StatusCode::Retrying, Some(2))).is_some(), "each attempt");
    }

    #[test]
    fn the_raw_session_lost_notice_stays_in_rust() {
        // The recorder tells the dock what really happened once the fresh start is known.
        let n = AgentEvent::Notice { conv_id: "c".into(), code: "context_moved".into() };
        assert_eq!(ui_event(n), None);
        // Every notice reaches the dock once, from the recorder (never also from the stream).
        let other = AgentEvent::Notice { conv_id: "c".into(), code: "effort_next_chat".into() };
        assert_eq!(ui_event(other), None);
    }

    #[test]
    fn tool_details_reach_the_webview_bounded_and_session_ids_never_do() {
        let ev = AgentEvent::Tool { conv_id: "c".into(), call_id: "id-1".into(), kind: ToolKind::Command, title: "ls -la".into() };
        assert_eq!(ui_event(ev.clone()), Some(ev));
        let long = AgentEvent::Tool { conv_id: "c".into(), call_id: "id-2".into(), kind: ToolKind::Command, title: "t".repeat(crate::history::UI_TITLE_MAX + 40) };
        let Some(AgentEvent::Tool { title, .. }) = ui_event(long) else { panic!("tool event expected") };
        assert_eq!(title.chars().count(), crate::history::UI_TITLE_MAX);
        let done = AgentEvent::ToolDone { conv_id: "c".into(), call_id: "id-1".into(), output: "a\nb".into(), exit_code: Some(0), ok: true };
        assert_eq!(ui_event(done.clone()), Some(done));
        let big = AgentEvent::ToolDone { conv_id: "c".into(), call_id: "id-3".into(), output: format!("HEAD{}TAIL", "y".repeat(crate::history::UI_OUTPUT_MAX)), exit_code: None, ok: false };
        let Some(AgentEvent::ToolDone { output, .. }) = ui_event(big) else { panic!("tool_done expected") };
        assert!(output.ends_with("TAIL") && !output.contains("HEAD") && output.len() <= crate::history::UI_OUTPUT_MAX);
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
    async fn the_lists_are_told_when_the_agent_starts_a_turn_by_itself() {
        use crate::agent::manager::SessionManager;
        let agy = crate::config::AgentKind::Agy;
        let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp-agent.mjs").display().to_string();
        let mgr = SessionManager::new(move |_| crate::agent::launch::LaunchSpec { permission: Default::default(), kind: agy, program: "node".into(), args: vec![fake.clone()], envs: vec![] });
        let h = Arc::new(crate::history::History::open_in_memory().unwrap());
        h.ensure_conversation("c", "/w", &crate::history::ConvChoice { agent: agy, model: None, effort: None }, 1).unwrap();
        let rec = Recorder::new(h.clone(), Arc::new(std::sync::Mutex::new(None)));
        // The live session a finished turn leaves behind.
        mgr.reserve_for("c", agy).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        mgr.run_reserved("c", agy, std::env::temp_dir(), crate::agent::Prompt::text("q"), tx).await;
        let mut told = vec![];
        assert!(open_auto_turn(&mgr, &rec, "c", agy, |s| told.push((s.id, s.running))).await);
        assert_eq!(told, vec![("c".to_string(), true)]);
        // One that cannot be opened (the chat is not in the history) tells nobody.
        mgr.end_auto("c");
        rec.forget("c");
        h.delete("c").unwrap();
        assert!(!open_auto_turn(&mgr, &rec, "c", agy, |s| panic!("told of {s:?}")).await);
    }

    #[tokio::test]
    async fn delete_running_conversation_stops_it() {
        use crate::agent::manager::SessionManager;
        let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp-agent.mjs").display().to_string();
        let mgr = std::sync::Arc::new(
            SessionManager::new(move |_| crate::agent::launch::LaunchSpec { permission: Default::default(), kind: crate::config::AgentKind::Agy, program: "node".into(), args: vec![fake.clone()], envs: vec![("FAKE_HANG_PROMPT".into(), "1".into())] })
                .with_cancel_grace(std::time::Duration::from_millis(300)),
        );
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        h.ensure_conversation("c", "/w", &c, 1).unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("attachments")).unwrap();
        let img = dir.path().join("attachments").join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png");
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
        assert_eq!(delete_now(&mgr, &h, &Files::default(), dir.path(), "c", |_| {}).await, Ok(1));
        run.await.unwrap();
        assert_eq!(mgr.live().await, 0);
        assert!(!img.exists());
        assert!(h.load("c").unwrap().is_none());
    }

    #[tokio::test]
    async fn delete_all_keeps_a_chat_started_meanwhile() {
        use crate::agent::manager::SessionManager;
        let mgr = SessionManager::new(crate::agent::launch::default_spec);
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        h.begin_send("old", "/w", &c, "old", &[], 1).unwrap();
        let snapshot: Vec<String> = h.list("", 0, u32::MAX).unwrap().into_iter().map(|s| s.id).collect();
        h.begin_send("new", "/w", &c, "new", &[], 2).unwrap(); // sent while the delete was confirmed
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(delete_many(&mgr, &h, &Files::default(), dir.path(), &snapshot, |_| {}).await, (vec!["old".to_string()], vec![], false));
        assert!(h.load("new").unwrap().is_some());
        assert!(mgr.reserve_for("x", crate::config::AgentKind::Agy).is_ok(), "sending works again afterwards");
    }

    #[tokio::test]
    async fn delete_all_reports_the_chats_it_could_not_delete() {
        use crate::agent::manager::SessionManager;
        let mgr = SessionManager::new(crate::agent::launch::default_spec);
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        h.begin_send("a", "/w", &c, "a", &[], 1).unwrap();
        h.fail_writes(true);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(delete_many(&mgr, &h, &Files::default(), dir.path(), &["a".to_string()], |_| {}).await, (vec![], vec!["a".to_string()], false));
        h.fail_writes(false);
        assert!(h.load("a").unwrap().is_some());
    }

    #[tokio::test]
    async fn delete_waits_for_an_image_being_adopted() {
        use crate::agent::manager::SessionManager;
        let mgr = Arc::new(SessionManager::new(crate::agent::launch::default_spec));
        let h = Arc::new(crate::history::History::open_in_memory().unwrap());
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("attachments")).unwrap();
        let img = dir.path().join("attachments").join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png");
        std::fs::write(&img, b"x").unwrap();
        h.begin_send("a", "/w", &c, "q", std::slice::from_ref(&img), 1).unwrap();
        let files = Arc::new(Files::default());
        // A send to B has checked the image and is about to record it.
        let held = files.clone().lock_owned().await;
        let del = {
            let (mgr, h, files, d) = (mgr.clone(), h.clone(), files.clone(), dir.path().to_path_buf());
            tokio::spawn(async move { delete_now(&mgr, &h, &files, &d, "a", |_| {}).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(h.load("a").unwrap().is_some(), "the delete waits for the send");
        h.begin_send("b", "/w", &c, "q", std::slice::from_ref(&img), 2).unwrap();
        drop(held);
        assert_eq!(del.await.unwrap(), Ok(0));
        assert!(img.exists(), "B still uses the image");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_that_cannot_be_removed_is_reported() {
        use crate::agent::manager::SessionManager;
        use std::os::unix::fs::PermissionsExt;
        let mgr = SessionManager::new(crate::agent::launch::default_spec);
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        let dir = tempfile::tempdir().unwrap();
        let att = dir.path().join("attachments");
        std::fs::create_dir(&att).unwrap();
        let img = att.join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png");
        std::fs::write(&img, b"x").unwrap();
        h.begin_send("a", "/w", &c, "q", std::slice::from_ref(&img), 1).unwrap();
        std::fs::set_permissions(&att, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = delete_now(&mgr, &h, &Files::default(), dir.path(), "a", |_| {}).await;
        std::fs::set_permissions(&att, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(r, Err("cleanup_partial".to_string()), "the chat is gone, its image is not");
        assert!(h.load("a").unwrap().is_none());
        assert_eq!(delete_now(&mgr, &h, &Files::default(), dir.path(), "a", |_| {}).await, Err("not_found".to_string()));
    }

    #[tokio::test]
    async fn a_deleted_chat_is_forgotten_before_a_send_can_reach_it_again() {
        use crate::agent::manager::SessionManager;
        let mgr = SessionManager::new(crate::agent::launch::default_spec);
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        h.begin_send("a", "/w", &c, "q", &[], 1).unwrap();
        h.begin_send("b", "/w", &c, "q", &[], 1).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let seen = std::sync::Mutex::new(vec![]);
        let check = |id: &str| {
            assert!(mgr.reserve_for(id, crate::config::AgentKind::Agy).is_err(), "{id} is still blocked while it is forgotten");
            seen.lock().unwrap().push(id.to_string());
        };
        assert_eq!(delete_now(&mgr, &h, &Files::default(), dir.path(), "a", check).await, Ok(0));
        let (done, failed, partial) = delete_many(&mgr, &h, &Files::default(), dir.path(), &["b".to_string()], check).await;
        assert_eq!((done, failed, partial), (vec!["b".to_string()], vec![], false));
        assert_eq!(*seen.lock().unwrap(), vec!["a".to_string(), "b".to_string()]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn images_left_after_a_delete_are_kept_on_disk_and_removed_later() {
        use crate::agent::manager::SessionManager;
        use std::os::unix::fs::PermissionsExt;
        let mgr = SessionManager::new(crate::agent::launch::default_spec);
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        let dir = tempfile::tempdir().unwrap();
        let att = dir.path().join("attachments");
        std::fs::create_dir(&att).unwrap();
        let img = att.join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png");
        std::fs::write(&img, b"x").unwrap();
        h.begin_send("a", "/w", &c, "q", std::slice::from_ref(&img), 1).unwrap();
        std::fs::set_permissions(&att, std::fs::Permissions::from_mode(0o555)).unwrap();
        let (done, _, partial) = delete_many(&mgr, &h, &Files::default(), dir.path(), &["a".to_string()], |_| {}).await;
        std::fs::set_permissions(&att, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((done.len(), partial), (1, true), "Delete all says some images are left");
        assert_eq!(h.leftovers().unwrap(), vec![img.clone()], "remembered in the history file");
        assert_eq!(cleanup_leftovers(&h, dir.path()), Ok(()));
        assert!(!img.exists());
        assert!(h.leftovers().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_left_over_image_another_chat_took_is_never_removed() {
        use crate::agent::manager::SessionManager;
        use std::os::unix::fs::PermissionsExt;
        let mgr = SessionManager::new(crate::agent::launch::default_spec);
        let h = crate::history::History::open_in_memory().unwrap();
        let c = crate::history::ConvChoice { agent: crate::config::AgentKind::Agy, model: None, effort: None };
        let dir = tempfile::tempdir().unwrap();
        let att = dir.path().join("attachments");
        std::fs::create_dir(&att).unwrap();
        let img = att.join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png");
        std::fs::write(&img, b"x").unwrap();
        h.begin_send("a", "/w", &c, "q", std::slice::from_ref(&img), 1).unwrap();
        std::fs::set_permissions(&att, std::fs::Permissions::from_mode(0o555)).unwrap();
        let _ = delete_now(&mgr, &h, &Files::default(), dir.path(), "a", |_| {}).await;
        std::fs::set_permissions(&att, std::fs::Permissions::from_mode(0o755)).unwrap();
        h.begin_send("b", "/w", &c, "q", std::slice::from_ref(&img), 2).unwrap(); // B adopts it
        h.fail_only(Some("in_use"));
        assert!(cleanup_leftovers(&h, dir.path()).is_err(), "what is in use is not known");
        h.fail_only(None);
        assert!(img.exists());
        assert_eq!(cleanup_leftovers(&h, dir.path()), Ok(()));
        assert!(img.exists(), "B still uses it");
        assert!(h.leftovers().unwrap().is_empty());
    }

    #[test]
    fn a_stop_reaches_its_send_before_registration_and_after_the_reply() {
        let r = Arc::new(Requests::default());
        // Stop arrives before the send registered: it is remembered.
        assert_eq!(r.stop(1, "c"), None);
        let g = RequestGuard::open(r.clone(), Some(1), "c");
        assert!(r.stopped(1), "the send sees it was stopped");
        drop(g);
        // The command returned (the webview may not know the turn yet): Stop still finds it.
        let g = RequestGuard::open(r.clone(), Some(2), "c");
        assert!(!r.attach(2, 9));
        let running = g.hand_over();
        assert_eq!(r.stop(2, "c"), Some(9));
        drop(running); // the turn ended
        assert_eq!(r.stop(2, "c"), None);
        // Another chat's request id is never matched.
        let _g = RequestGuard::open(r.clone(), Some(3), "c");
        assert!(!r.attach(3, 4));
        assert_eq!(r.stop(3, "other"), None);
    }

    #[test]
    fn a_shown_image_is_a_small_copy_and_errors_say_what_they_are() {
        use base64::Engine;
        let d = tempfile::tempdir().unwrap();
        let att = d.path().join("attachments");
        std::fs::create_dir(&att).unwrap();
        let img = att.join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png");
        image::RgbaImage::from_pixel(2000, 1000, image::Rgba([200, 30, 30, 255])).save(&img).unwrap();
        let full = image_url(d.path(), &img, None).unwrap();
        let small = image_url(d.path(), &img, Some(320)).unwrap();
        let bytes = base64::engine::general_purpose::STANDARD.decode(small.split_once(',').unwrap().1).unwrap();
        let t = image::load_from_memory(&bytes).unwrap();
        assert!(t.width() <= 320 && t.height() <= 320, "{}x{}", t.width(), t.height());
        assert!(small.len() < full.len());
        assert_eq!(image_url(d.path(), &att.join("6f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png"), Some(320)), Err("not_found".to_string()));
        // A path outside the folder gets one answer whether it exists or not.
        let outside = d.path().join("elsewhere.png");
        std::fs::write(&outside, b"x").unwrap();
        assert_eq!(image_url(d.path(), &outside, None), Err("bad_attachment".to_string()));
        assert_eq!(image_url(d.path(), &d.path().join("missing.png"), None), Err("bad_attachment".to_string()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&img, std::fs::Permissions::from_mode(0o000)).unwrap();
            let r = image_url(d.path(), &img, Some(320));
            std::fs::set_permissions(&img, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(r, Err("read_failed".to_string()), "worth trying again later");
        }
    }

    #[test]
    fn a_small_but_heavy_image_is_still_shown_as_a_light_copy() {
        use base64::Engine;
        let d = tempfile::tempdir().unwrap();
        let att = d.path().join("attachments");
        std::fs::create_dir(&att).unwrap();
        let img = att.join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png");
        // 460x460 of noise: under 480 px, but far over the light-copy size as a PNG.
        let mut seed = 7u32;
        let noise = image::RgbaImage::from_fn(460, 460, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            image::Rgba([(seed >> 16) as u8, (seed >> 8) as u8, seed as u8, 255])
        });
        noise.save(&img).unwrap();
        let original = std::fs::metadata(&img).unwrap().len() as usize;
        assert!(original > THUMB_BYTES, "{original}");
        let small = image_url(d.path(), &img, Some(480)).unwrap();
        let bytes = base64::engine::general_purpose::STANDARD.decode(small.split_once(',').unwrap().1).unwrap();
        assert!(bytes.len() < original / 2, "{} vs {original}", bytes.len());
    }

    #[test]
    fn degraded_storage_refuses_what_must_last() {
        let h = Arc::new(History::open_in_memory().unwrap());
        let rec = Arc::new(Recorder::new(h.clone(), Arc::new(std::sync::Mutex::new(None))));
        let hist = Hist { history: h.clone(), recorder: rec.clone(), degraded: true, files: Default::default(), requests: Default::default() };
        assert_eq!(hist.durable(), Err("storage_unavailable".to_string()));
        let hist = Hist { history: h, recorder: rec, degraded: false, files: Default::default(), requests: Default::default() };
        assert_eq!(hist.durable(), Ok(()));
    }

    #[test]
    fn startup_sweep_skips_degraded_storage() {
        let d = tempfile::tempdir().unwrap();
        let att = d.path().join("attachments");
        std::fs::create_dir(&att).unwrap();
        std::fs::write(att.join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png"), b"x").unwrap();
        let h = crate::history::History::open_in_memory().unwrap();
        assert_eq!(startup_sweep(Some(d.path()), &h, true, std::time::Duration::ZERO), 0, "history unavailable: nothing is deleted");
        assert_eq!(startup_sweep(None, &h, false, std::time::Duration::ZERO), 0, "no data folder: nothing is deleted");
        assert!(att.join("3f2b8c1e-5a6d-4e7f-8a9b-0c1d2e3f4a5b.png").exists());
        assert_eq!(startup_sweep(Some(d.path()), &h, false, std::time::Duration::ZERO), 1);
    }

    #[test]
    fn the_agent_gets_the_text_of_the_marked_draft() {
        assert_eq!(plain_text("see [Image #2\u{200b}] and [Image #1]"), "see [Image #2] and [Image #1]");
        assert!(valid_id("2b1c-4f00-aa"));
        assert!(!valid_id("*") && !valid_id("") && !valid_id("../x") && !valid_id(&"a".repeat(65)));
    }

    #[test]
    fn only_known_folders_are_used() {
        let default = PathBuf::from("/home/u/.edgemate/work");
        let picked: HashSet<PathBuf> = [PathBuf::from("/home/u/proj")].into();
        assert_eq!(resolve_dir(Some("/home/u/proj"), &default, &picked), PathBuf::from("/home/u/proj"));
        assert_eq!(resolve_dir(Some("/home/u/.ssh"), &default, &picked), default);
        assert_eq!(resolve_dir(None, &default, &picked), default);
    }

    fn fake_codex(envs: &[(&str, String)]) -> crate::agent::launch::LaunchSpec {
        let f = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-codex.mjs");
        crate::agent::launch::LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "node".into(), args: vec![f.display().to_string()], envs: envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
    }

    #[test]
    fn versions_compare_by_number_not_text() {
        assert!(version_at_least("1.5.31", "1.5.22"));
        assert!(version_at_least("1.5.22", "1.5.22"));
        assert!(version_at_least("1.10.0", "1.5.22"));
        assert!(version_at_least("2", "1.5.22"));
        assert!(!version_at_least("1.5.21", "1.5.22"));
        assert!(!version_at_least("1.4.99", "1.5.22"));
    }

    #[test]
    fn agy_usage_is_a_short_command_that_never_updates_agy() {
        let s = agy_usage_spec();
        assert_eq!((s.program.as_str(), s.args.clone()), ("agy", vec!["usage".to_string(), "--output-format".into(), "json".into()]));
        assert!(s.envs.contains(&("AGY_CLI_DISABLE_AUTO_UPDATE".to_string(), "true".to_string())));
    }

    #[test]
    fn only_a_plain_version_line_is_trusted() {
        assert_eq!(strict_version("1.5.32\n").as_deref(), Some("1.5.32"));
        assert_eq!(strict_version("v1.5.32 (abc)\n").as_deref(), Some("1.5.32"));
        assert_eq!(strict_version("\n  1.5.32").as_deref(), Some("1.5.32"));
        for bad in ["A new version 1.6.0 is available\n1.5.10", "agy", "", "1", "1..2", "1.5.x"] {
            assert_eq!(strict_version(bad), None, "{bad}");
        }
    }

    fn stdout(s: &str) -> crate::provider::OneShotResult {
        crate::provider::OneShotResult::Stdout(s.into())
    }
    const USAGE: &str = r#"{"status":"SUCCESS","num_turns":0,"conversation_id":"","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.75,"reset_time":"2026-12-16T22:08:09Z"}]}]}}}"#;

    #[tokio::test]
    async fn agy_quota_is_read_only_from_an_agy_that_has_usage_checked_right_before() {
        use crate::quota::QuotaSource;
        let d = tempfile::tempdir().unwrap();
        let st = crate::quota::QuotaStore::new(d.path().to_path_buf());
        let ran = std::cell::Cell::new(0);
        let usage = |text: &'static str| {
            ran.set(ran.get() + 1);
            async move { stdout(text) }
        };
        let ver = |v: &'static str| move || async move { stdout(v) };
        // A version that cannot be read for sure: nothing runs, nothing changes.
        assert!(!refresh_agy_quota_with(&st, true, 1000, ver("Update available: 1.9.0"), || usage(USAGE)).await.1);
        // Too old (also after a downgrade since the last read): not run, said unsupported.
        let (q, changed) = refresh_agy_quota_with(&st, true, 1000, ver("1.5.21"), || usage(USAGE)).await;
        assert!(changed && q.source == QuotaSource::Unsupported && ran.get() == 0);
        // New enough: the numbers.
        let (q, changed) = refresh_agy_quota_with(&st, true, 1000, ver("1.5.31"), || usage(USAGE)).await;
        assert!(changed && ran.get() == 1);
        assert_eq!((q.source, q.windows[0].used_percent, q.windows[0].bucket_name.as_deref()), (QuotaSource::Live, Some(25), Some("Gemini Models")));
        // Downgraded later: the stored numbers give way to "cannot report".
        let (q, _) = refresh_agy_quota_with(&st, true, 1100, ver("1.4.0"), || usage(USAGE)).await;
        assert!(q.source == QuotaSource::Unsupported && q.windows.is_empty());
        // Within 60 s and not forced: not asked.
        refresh_agy_quota_with(&st, false, 1130, ver("1.5.31"), || usage(USAGE)).await;
        assert_eq!(ran.get(), 1);
    }

    #[tokio::test]
    async fn a_model_turn_anywhere_in_the_answer_stops_every_later_read() {
        let d = tempfile::tempdir().unwrap();
        let st = crate::quota::QuotaStore::new(d.path().to_path_buf());
        let ran = std::cell::Cell::new(0);
        let usage = |text: String| {
            ran.set(ran.get() + 1);
            async move { crate::provider::OneShotResult::Stdout(text) }
        };
        let ver = || async { stdout("1.5.31") };
        // A usage answer and a turn in one output: the turn wins.
        let mixed = format!("{USAGE}\n{{\"status\":\"SUCCESS\",\"num_turns\":1,\"conversation_id\":\"c\"}}");
        refresh_agy_quota_with(&st, true, 1000, ver, || usage(mixed)).await;
        assert!(st.agy_turned());
        refresh_agy_quota_with(&st, true, 2000, ver, || usage(USAGE.into())).await;
        assert_eq!(ran.get(), 1);
    }

    #[tokio::test]
    async fn an_answer_that_may_have_cost_a_turn_pauses_automatic_reads() {
        use crate::provider::OneShotResult;
        let d = tempfile::tempdir().unwrap();
        let st = crate::quota::QuotaStore::new(d.path().to_path_buf());
        let ver = || async { stdout("1.5.31") };
        refresh_agy_quota_with(&st, false, 1000, ver, || async { OneShotResult::TimedOut }).await;
        let ran = std::cell::Cell::new(false);
        refresh_agy_quota_with(&st, false, 1100, ver, || {
            ran.set(true);
            async { stdout(USAGE) }
        })
        .await;
        assert!(!ran.get(), "paused for automatic reads");
        refresh_agy_quota_with(&st, true, 1100, ver, || {
            ran.set(true);
            async { stdout(USAGE) }
        })
        .await;
        assert!(ran.get(), "the popover still reads");
        // Plain text that is no usage answer pauses too.
        refresh_agy_quota_with(&st, true, 1200, ver, || async { stdout("Sure! Here is your usage ...") }).await;
        let again = std::cell::Cell::new(false);
        refresh_agy_quota_with(&st, false, 1300, ver, || {
            again.set(true);
            async { stdout(USAGE) }
        })
        .await;
        assert!(!again.get());
    }

    #[tokio::test]
    async fn two_triggers_at_once_run_one_read() {
        let d = tempfile::tempdir().unwrap();
        let st = crate::quota::QuotaStore::new(d.path().to_path_buf());
        let ran = std::sync::atomic::AtomicU32::new(0);
        let gate = tokio::sync::Notify::new();
        let ver = || async { stdout("1.5.31") };
        let first = refresh_agy_quota_with(&st, true, 1000, ver, || async {
            ran.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            gate.notified().await;
            stdout(USAGE)
        });
        let second = async {
            tokio::task::yield_now().await;
            let r = refresh_agy_quota_with(&st, true, 1000, ver, || async {
                ran.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                stdout(USAGE)
            })
            .await;
            gate.notify_one();
            r
        };
        let ((a, _), (b, changed_b)) = tokio::join!(first, second);
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(!changed_b && b.windows.is_empty() && a.windows.len() == 1);
    }

    #[tokio::test]
    async fn signed_out_drops_the_numbers_and_a_read_during_a_sign_out_is_not_stored() {
        let d = tempfile::tempdir().unwrap();
        let st = crate::quota::QuotaStore::new(d.path().to_path_buf());
        let ver = || async { stdout("1.5.31") };
        refresh_agy_quota_with(&st, true, 1000, ver, || async { stdout(USAGE) }).await;
        assert!(st.raw(AgentKind::Agy).is_some());
        let (_, changed) = refresh_agy_quota_with(&st, true, 1100, ver, || async { stdout("AGY_ERROR: {\"error\":\"Not logged in. Run agy login\"}") }).await;
        assert!(changed && st.raw(AgentKind::Agy).is_none());
        let (_, changed) = refresh_agy_quota_with(&st, true, 1200, ver, || {
            st.clear(AgentKind::Agy);
            async { stdout(USAGE) }
        })
        .await;
        assert!(!changed && st.raw(AgentKind::Agy).is_none());
    }

    #[test]
    fn a_status_of_signed_out_from_any_cli_drops_its_stored_numbers() {
        let d = tempfile::tempdir().unwrap();
        let st = crate::quota::QuotaStore::new(d.path().to_path_buf());
        assert!(st.forget_signed_out(AgentKind::Claude, 1).is_none(), "nothing to drop");
        st.put(crate::quota::apply_claude(None, &json!({"status":"allowed","rateLimitType":"five_hour","resetsAt":9999,"utilization":0.5}), 1));
        assert!(st.forget_signed_out(AgentKind::Claude, 2).is_some_and(|q| q.windows.is_empty()));
        assert!(reads_quota_after_turn(AgentKind::Agy) && !reads_quota_after_turn(AgentKind::Claude) && !reads_quota_after_turn(AgentKind::Codex));
    }

    #[tokio::test]
    async fn refresh_quota_is_limited_to_once_per_60_seconds() {
        let (s, mgr) = (store(), SessionManager::new(|k| crate::agent::launch::LaunchSpec { permission: Default::default(), kind: k, program: "none-here".into(), args: vec![], envs: vec![] }));
        let asked = std::cell::Cell::new(0);
        for t in [1000, 1010, 1059] {
            refresh_quota_with(&s, &mgr, AgentKind::Codex, false, t, || asked.set(asked.get() + 1)).await;
        }
        assert_eq!(asked.get(), 1, "the later asks are answered from the store");
        refresh_quota_with(&s, &mgr, AgentKind::Codex, false, 1060, || asked.set(asked.get() + 1)).await;
        assert_eq!(asked.get(), 2, "60 s after the last read it may read again");
    }

    #[tokio::test]
    async fn refresh_quota_force_bypasses_the_limit() {
        let (s, mgr) = (store(), SessionManager::new(|k| crate::agent::launch::LaunchSpec { permission: Default::default(), kind: k, program: "none-here".into(), args: vec![], envs: vec![] }));
        let asked = std::cell::Cell::new(0);
        for _ in 0..3 {
            refresh_quota_with(&s, &mgr, AgentKind::Codex, true, 1000, || asked.set(asked.get() + 1)).await;
        }
        assert_eq!(asked.get(), 3);
    }

    #[tokio::test]
    async fn refresh_quota_for_claude_and_agy_never_spawns() {
        let (s, mgr) = (store(), SessionManager::new(|k| crate::agent::launch::LaunchSpec { permission: Default::default(), kind: k, program: "none-here".into(), args: vec![], envs: vec![] }));
        let asked = std::cell::Cell::new(0);
        s.put(crate::quota::apply_claude(None, &json!({"status":"allowed","rateLimitType":"five_hour","utilization":0.3,"resetsAt":4102444800i64}), 10));
        for a in [AgentKind::Claude, AgentKind::Agy] {
            for force in [false, true] {
                let (q, updated) = refresh_quota_with(&s, &mgr, a, force, 1000, || asked.set(asked.get() + 1)).await;
                assert!(!updated && q.agent == a);
            }
        }
        assert_eq!(asked.get(), 0);
        assert_eq!(mgr.live().await, 0);
        let (q, _) = refresh_quota_with(&s, &mgr, AgentKind::Claude, true, 1000, || {}).await;
        assert_eq!(q.windows.len(), 1, "the stored state is returned");
        assert!(s.due(AgentKind::Claude, 1000, false), "a read that never happened is not noted");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn refresh_quota_reads_the_live_chat_without_a_probe() {
        let (s, mgr) = (store(), SessionManager::new(|_| fake_codex(&[])));
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        mgr.send("c1", AgentKind::Codex, std::env::temp_dir(), "hi".into(), tx).await;
        assert!(mgr.live_rate_limits().await.is_some());
        let asked = std::cell::Cell::new(0);
        let (q, updated) = refresh_quota_with(&s, &mgr, AgentKind::Codex, true, 1000, || asked.set(1)).await;
        assert_eq!(asked.get(), 0, "no second process");
        assert!(updated);
        assert_eq!((q.windows[0].used_percent, q.source), (Some(42), crate::quota::QuotaSource::Live));
        assert_eq!(s.raw(AgentKind::Codex).unwrap().windows.len(), 1, "stored");
        assert!(!s.due(AgentKind::Codex, 1030, false), "the read is noted");
        mgr.shutdown_all().await;
    }

    // ---- settings: hotkeys, autostart, default folder ----

    #[test]
    fn set_hotkey_duplicate_is_refused_and_not_saved() {
        let cur = AppConfig {
            hotkey_toggle: "Ctrl+Alt+A".into(),
            hotkey_new_chat: "Ctrl+N".into(),
            hotkey_model: "Ctrl+Shift+M".into(),
            ..AppConfig::default()
        };
        let calls = std::cell::Cell::new(0);
        let mut replace = |_: &str, _: &str| {
            calls.set(calls.get() + 1);
            Ok(())
        };
        // Another action's hotkey, in any case or spacing; and the global one.
        assert_eq!(apply_hotkey(&cur, "new_chat", "ctrl+shift+m", &mut replace), Err(HotkeyError::Duplicate));
        assert_eq!(apply_hotkey(&cur, "model", "Ctrl+N", &mut replace), Err(HotkeyError::Duplicate));
        assert_eq!(apply_hotkey(&cur, "new_chat", "Ctrl+Alt+A", &mut replace), Err(HotkeyError::Duplicate));
        assert_eq!(apply_hotkey(&cur, "toggle", "Ctrl+N", &mut replace), Err(HotkeyError::Duplicate));
        assert_eq!(calls.get(), 0, "the system hotkey is not touched for a refused change");
        // Its own current value is not a duplicate; a free one is saved in its field only.
        assert_eq!(apply_hotkey(&cur, "new_chat", "Ctrl+N", &mut replace).unwrap(), cur);
        let n = apply_hotkey(&cur, "new_chat", "Ctrl+K", &mut replace).unwrap();
        assert_eq!((n.hotkey_new_chat.as_str(), n.hotkey_model.as_str(), n.hotkey_toggle.as_str()), ("Ctrl+K", "Ctrl+Shift+M", "Ctrl+Alt+A"));
        assert_eq!(calls.get(), 0, "only the toggle hotkey is a system one");
    }

    #[test]
    fn put_hotkey_changes_only_its_own_field() {
        let mut live = AppConfig { hotkey_new_chat: "Ctrl+K".into(), ..AppConfig::default() };
        put_hotkey(&mut live, "model", "Ctrl+Shift+L");
        assert_eq!((live.hotkey_model.as_str(), live.hotkey_new_chat.as_str(), live.hotkey_toggle.as_str()), ("Ctrl+Shift+L", "Ctrl+K", "Ctrl+Alt+A"));
        put_hotkey(&mut live, "toggle", "Ctrl+Alt+B");
        assert_eq!(live.hotkey_toggle, "Ctrl+Alt+B");
    }

    #[test]
    fn autostart_goes_back_in_the_os_when_saving_fails() {
        let cur = AppConfig { autostart: false, ..AppConfig::default() };
        let os_calls = std::cell::RefCell::new(vec![]);
        let r = set_autostart_with(&cur, true, |on| { os_calls.borrow_mut().push(on); Ok(()) }, || Err("disk full".to_string()));
        assert_eq!(r, Err("disk full".to_string()));
        assert_eq!(*os_calls.borrow(), vec![true, false], "set, then put back");
        // Saved: no second call.
        os_calls.borrow_mut().clear();
        let r = set_autostart_with(&cur, true, |on| { os_calls.borrow_mut().push(on); Ok(()) }, || Ok(AppConfig { autostart: true, ..AppConfig::default() }));
        assert!(r.unwrap().autostart);
        assert_eq!(*os_calls.borrow(), vec![true]);
        // The OS refuses: nothing is saved.
        let saved = std::cell::Cell::new(false);
        let r = set_autostart_with(&cur, true, |_| Err("no".to_string()), || { saved.set(true); Ok(cur.clone()) });
        assert_eq!(r, Err("no".to_string()));
        assert!(!saved.get());
    }

    #[test]
    fn set_hotkey_unknown_action_is_invalid() {
        let cur = AppConfig::default();
        assert_eq!(apply_hotkey(&cur, "quit", "Ctrl+Q", &mut |_, _| Ok(())), Err(HotkeyError::Invalid));
        assert_eq!(apply_hotkey(&cur, "", "Ctrl+Q", &mut |_, _| Ok(())), Err(HotkeyError::Invalid));
        assert_eq!(apply_hotkey(&cur, "model", "N", &mut |_, _| Ok(())), Err(HotkeyError::Invalid), "a plain letter");
    }

    #[test]
    fn set_hotkey_toggle_goes_through_the_system_replace() {
        let cur = AppConfig::default();
        let seen = std::cell::RefCell::new(vec![]);
        let n = apply_hotkey(&cur, "toggle", " Ctrl+Alt+B ", &mut |o, n| {
            seen.borrow_mut().push((o.to_string(), n.to_string()));
            Ok(())
        })
        .unwrap();
        assert_eq!(n.hotkey_toggle, "Ctrl+Alt+B", "trimmed");
        assert_eq!(*seen.borrow(), [("Ctrl+Alt+A".to_string(), "Ctrl+Alt+B".to_string())]);
        // The system refuses: nothing changes.
        assert_eq!(apply_hotkey(&cur, "toggle", "Ctrl+Alt+B", &mut |_, _| Err(HotkeyError::Taken)), Err(HotkeyError::Taken));
    }

    #[test]
    fn set_autostart_failure_leaves_config_unchanged() {
        let cur = AppConfig::default();
        assert!(!cur.autostart);
        assert_eq!(apply_autostart(&cur, true, |_| Err("no permission".into())), Err("no permission".to_string()));
        assert!(!cur.autostart);
        let on = apply_autostart(&cur, true, |e| {
            assert!(e);
            Ok(())
        })
        .unwrap();
        assert!(on.autostart);
        assert_eq!(AppConfig { autostart: false, ..on }, cur, "nothing else changed");
    }

    #[test]
    fn autostart_state_syncs_from_os_at_start() {
        let mut c = AppConfig::default();
        assert!(sync_autostart(&mut c, Some(true)), "the OS says on: the config follows");
        assert!(c.autostart);
        assert!(!sync_autostart(&mut c, Some(true)), "no change, nothing to save");
        assert!(sync_autostart(&mut c, Some(false)));
        assert!(!c.autostart);
        c.autostart = true;
        assert!(!sync_autostart(&mut c, None), "the OS cannot say: the config is kept");
        assert!(c.autostart);
    }

    #[tokio::test]
    async fn choose_default_folder_cancel_returns_none() {
        assert_eq!(choose_folder_with(async { None }).await, Ok(None));
    }

    #[tokio::test]
    async fn choose_default_folder_creates_a_missing_folder() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a/b/work");
        assert_eq!(choose_folder_with(async { Some(p.clone()) }).await, Ok(Some(p.clone())));
        assert!(p.is_dir());
        // A folder that cannot be made is an error, not a silent success.
        let file = d.path().join("file");
        std::fs::write(&file, "x").unwrap();
        assert!(choose_folder_with(async { Some(file.join("sub")) }).await.is_err());
        // A relative path is not a place Edgemate can trust.
        assert!(choose_folder_with(async { Some(PathBuf::from("relative/dir")) }).await.is_err());
    }

    #[test]
    fn push_status_names_what_settings_should_show() {
        assert_eq!(push_status(false, true, || panic!("not asked off macOS")), "unsupported");
        assert_eq!(push_status(true, false, || panic!("not asked when off")), "off");
        assert_eq!(push_status(true, true, || false), "needs_permission");
        assert_eq!(push_status(true, true, || true), "on");
    }

    #[test]
    fn exit_action_ignores_our_own_exit() {
        assert_eq!(exit_action(Some(0)), ExitAction::PassThrough);
        assert_eq!(exit_action(Some(1)), ExitAction::PassThrough);
    }

    #[test]
    fn exit_action_quits_on_os_request() {
        assert_eq!(exit_action(None), ExitAction::Quit);
    }
}
