//! Desktop notifications: an answer ended, or a permission request waits, while the user is not
//! looking at that chat. One per chat (a newer one replaces it); a click opens the chat.
use crate::agent::{AgentEvent, ErrorCode};
use crate::recorder::Recorder;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// Letters of an answer shown: about what desktops draw before they cut the text themselves.
const BODY_MAX: usize = 180;
/// An ended answer is told after this long, unless the chat answers again by then (its next queued
/// message was sent).
const SETTLE: Duration = Duration::from_millis(1500);

/// Markdown as one line of plain text, at most `BODY_MAX` characters.
pub fn plain(md: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let md = &name_citations(md);
    let mut out = String::new();
    // Text inside a line is joined as it is; blocks, cells and lines are set apart.
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for ev in Parser::new_ext(md, options) {
        match ev {
            Event::Text(t) | Event::Code(t) => out.push_str(&t),
            Event::Start(Tag::Item) => out.push_str(" • "),
            Event::SoftBreak | Event::HardBreak | Event::Rule => out.push(' '),
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::Item | TagEnd::TableCell) => out.push(' '),
            _ => {}
        }
    }
    let line = one_line(&out);
    line.strip_prefix("• ").unwrap_or(&line).to_string()
}

/// Codex's file citations (`:codex-file-citation{path="..." ...}`) as the file's name.
fn name_citations(md: &str) -> String {
    const MARK: &str = ":codex-file-citation{";
    let (mut out, mut rest) = (String::new(), md);
    while let Some((before, after)) = rest.split_once(MARK) {
        out.push_str(before);
        let Some((inside, next)) = after.split_once('}') else { return out + MARK + after };
        let path = inside.split_once("path=\"").and_then(|(_, p)| p.split_once('"')).map_or("", |(p, _)| p);
        out.push_str(path.rsplit(['/', '\\']).next().unwrap_or(path));
        rest = next;
    }
    out + rest
}

/// `text` on one line, without control characters, at most `BODY_MAX` characters.
fn one_line(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= BODY_MAX {
        return line;
    }
    let cut: String = line.chars().take(BODY_MAX - 1).collect();
    format!("{}…", cut.trim_end())
}

/// What the notification of an ended answer says: the answer, or why there is none.
pub fn ended_body(said: &str, error: Option<ErrorCode>, vi: bool) -> String {
    let words = |v: &str, e: &str| if vi { v.to_string() } else { e.to_string() };
    match error {
        Some(ErrorCode::QuotaExceeded) => words("Đã hết quota, chưa trả lời xong.", "The quota is used up; the answer did not finish."),
        Some(ErrorCode::AuthRequired) => words("Cần đăng nhập lại để tiếp tục.", "You need to sign in again to go on."),
        Some(_) => words("Có lỗi, chưa trả lời xong.", "Something went wrong; the answer did not finish."),
        None => match plain(said) {
            s if s.is_empty() => words("Đã trả lời xong.", "The answer is ready."),
            s => s,
        },
    }
}

/// What the notification of a waiting permission request says.
pub fn approval_body(title: &str, vi: bool) -> String {
    one_line(&format!("{} {title}", if vi { "Cần bạn cho phép:" } else { "Needs your permission:" }))
}

/// Whether the user has the chat before them: the whole dock is on screen (not hidden, not the
/// rail) and shows it.
pub fn watching(visible: bool, collapsed: bool, open: Option<&str>, conv: &str) -> bool {
    visible && !collapsed && open == Some(conv)
}

/// What the desktop is asked to do.
#[derive(Debug)]
enum Cmd {
    Show { conv: String, body: String },
    Withdraw(String),
}

/// A desktop's notifications. Used from one thread only: a slow desktop holds nothing else up.
trait Desktop {
    /// Show `body` for `conv`, in the place of the one it has.
    fn show(&mut self, conv: &str, body: &str);
    /// Take the notification of `conv` away, if it is still there.
    fn withdraw(&mut self, conv: &str);
}

/// Called with the chat whose notification was clicked.
type OnClick = Arc<dyn Fn(&str) + Send + Sync>;

/// The one thread that talks to the desktop (started by the first notification), and the ended
/// answers not told yet.
#[derive(Default)]
pub struct Notifier {
    tx: Mutex<Option<Sender<Cmd>>>,
    waiting: Mutex<Waiting>,
}

/// The last ended answer of each chat that waits for `SETTLE`. Whatever makes it old news (the
/// next end, a Stop, the chat seen or deleted) takes its place or takes it out.
#[derive(Default)]
struct Waiting {
    last: u64,
    by_chat: HashMap<String, u64>,
}

impl Waiting {
    fn add(&mut self, conv: &str) -> u64 {
        self.last += 1;
        self.by_chat.insert(conv.to_string(), self.last);
        self.last
    }
    /// Whether `ticket` is still to be told (once).
    fn take(&mut self, conv: &str, ticket: u64) -> bool {
        let due = self.by_chat.get(conv) == Some(&ticket);
        if due {
            self.by_chat.remove(conv);
        }
        due
    }
    fn drop_chat(&mut self, conv: &str) {
        self.by_chat.remove(conv);
    }
}

impl Notifier {
    fn send(&self, app: &AppHandle, cmd: Cmd) {
        let mut tx = self.tx.lock().unwrap();
        let cmd = match &*tx {
            Some(t) => match t.send(cmd) {
                Ok(()) => return,
                Err(e) => e.0, // the thread is gone: a new one
            },
            None => cmd,
        };
        *tx = None;
        if matches!(cmd, Cmd::Withdraw(_)) {
            return; // nothing of ours is shown
        }
        let (t, rx) = channel();
        let h = app.clone();
        if std::thread::Builder::new().name("notify".into()).spawn(move || work(&h, rx)).is_ok() {
            let _ = t.send(cmd);
            *tx = Some(t);
        }
    }
}

fn work(app: &AppHandle, rx: Receiver<Cmd>) {
    let h = app.clone();
    let on_click: OnClick = Arc::new(move |conv: &str| open_chat(&h, conv));
    #[cfg(target_os = "linux")]
    let mut desktop = linux::Linux::new(None, icon_file(app), on_click);
    #[cfg(windows)]
    let mut desktop = windows::Windows::new((!tauri::is_dev()).then(|| app.config().identifier.clone()), on_click);
    #[cfg(target_os = "macos")]
    let mut desktop = macos::MacOs::new(on_click);
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Show { conv, body } => desktop.show(&conv, &body),
            Cmd::Withdraw(conv) => desktop.withdraw(&conv),
        }
    }
}

/// Edgemate's logo as a file: a name in the icon theme exists only for the installed package, not
/// for the AppImage.
#[cfg(target_os = "linux")]
fn icon_file(app: &AppHandle) -> Option<std::path::PathBuf> {
    const LOGO: &[u8] = include_bytes!("../../icons/128x128.png");
    let path = app.path().app_cache_dir().ok()?.join("notification.png");
    if std::fs::read(&path).ok().as_deref() != Some(LOGO) {
        crate::config::write_atomic(&path, LOGO).ok()?;
    }
    Some(path)
}

/// A clicked notification: the dock comes up with its chat. The chat it had open is not seen by
/// this, so that one keeps its notification.
fn open_chat(app: &AppHandle, conv: &str) {
    withdraw(app, conv);
    crate::shell::show_for_another_chat(app);
    let _ = app.emit("open-chat", conv);
}

/// The chat before the user now, if any.
fn watched(app: &AppHandle) -> Option<String> {
    let open = app.try_state::<crate::commands::Hist>()?.recorder.open.lock().unwrap().clone()?;
    watching(crate::shell::on_screen(), crate::dock::dock_collapsed(), Some(&open), &open).then_some(open)
}

/// Tell the user, unless they turned this off or have the chat before them.
fn offer(app: &AppHandle, conv: String, body: impl FnOnce(bool) -> String) {
    let cfg = app.state::<crate::AppState>().config.lock().unwrap().clone();
    if !cfg.notifications || watched(app).as_deref() == Some(conv.as_str()) {
        return;
    }
    let body = body(crate::shell::is_vi(&cfg));
    app.state::<Notifier>().send(app, Cmd::Show { conv, body });
}

/// The chat's notification goes, also one still to come.
pub fn withdraw(app: &AppHandle, conv: &str) {
    if let Some(n) = app.try_state::<Notifier>() {
        n.waiting.lock().unwrap().drop_chat(conv);
        n.send(app, Cmd::Withdraw(conv.to_string()));
    }
}

/// The dock came up, opened or shows another chat: what it shows needs no notification any more.
pub fn seen(app: &AppHandle) {
    if let Some(conv) = watched(app) {
        withdraw(app, &conv);
    }
}

/// What an event means for the chat's notification.
#[derive(Debug, PartialEq)]
enum Wants {
    /// A permission request (its title) waits: told at once.
    Permission(String),
    /// The answer ended (with this error): told once the chat has settled.
    Ended(Option<ErrorCode>),
    /// A request was answered: another one of the chat may still wait.
    Answered,
    /// Nothing is left to tell.
    Gone,
}

fn wants(ev: &AgentEvent) -> Option<(&str, Wants)> {
    Some(match ev {
        AgentEvent::Approval { conv_id, title, .. } => (conv_id, Wants::Permission(title.clone())),
        AgentEvent::ApprovalDone { conv_id, .. } => (conv_id, Wants::Answered),
        // The user stopped it: they know.
        AgentEvent::TurnEnd { conv_id, stop_reason } if stop_reason == "cancelled" => (conv_id, Wants::Gone),
        AgentEvent::TurnEnd { conv_id, .. } => (conv_id, Wants::Ended(None)),
        AgentEvent::Error { conv_id, code, .. } => (conv_id, Wants::Ended(Some(*code))),
        _ => return None,
    })
}

/// An agent event, before the recorder takes it (the end of a turn drops what was said in it).
pub fn on_event(app: &AppHandle, recorder: &Arc<Recorder>, ev: &AgentEvent) {
    let Some((conv, wants)) = wants(ev) else { return };
    let error = match wants {
        Wants::Permission(title) => return offer(app, conv.to_string(), |vi| approval_body(&title, vi)),
        Wants::Answered => {
            if crate::agent::approval::BROKER.pending(conv).is_empty() {
                withdraw(app, conv);
            }
            return;
        }
        Wants::Gone => return withdraw(app, conv),
        Wants::Ended(error) => error,
    };
    // No turn is open: its end was told already.
    let Some(said) = recorder.said(conv) else { return };
    if watched(app).as_deref() == Some(conv) {
        return withdraw(app, conv); // read as it ended, also when the dock is hidden right after
    }
    let ticket = app.state::<Notifier>().waiting.lock().unwrap().add(conv);
    let (app, recorder, conv) = (app.clone(), recorder.clone(), conv.to_string());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        let due = app.state::<Notifier>().waiting.lock().unwrap().take(&conv, ticket);
        if due && !recorder.has_turn(&conv) {
            offer(&app, conv, |vi| ended_body(&said, error, vi));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_becomes_one_plain_line() {
        assert_eq!(plain("## Done\n\nI fixed **two** bugs in `a.rs`,\nsee [the log](http://x.y)."), "Done I fixed two bugs in a.rs, see the log.");
        assert_eq!(plain("- one\n- two"), "one • two");
        assert_eq!(plain("| a | b |\n|---|---|\n| c | d |"), "a b c d");
        assert_eq!(plain("```rust\nlet a = 1;\nlet b = 2;\n```"), "let a = 1; let b = 2;");
        assert_eq!(plain("a < b && c > d"), "a < b && c > d");
        assert_eq!(plain("---"), "");
        assert_eq!(plain("a\u{1b}[31mb"), "a [31mb");
    }

    #[test]
    fn a_long_answer_is_cut_between_characters() {
        let s = plain(&"ề".repeat(500));
        assert_eq!(s.chars().count(), BODY_MAX);
        assert!(s.ends_with('…'));
        assert_eq!(plain(&"ề".repeat(BODY_MAX)).chars().count(), BODY_MAX);
        assert!(approval_body(&"x".repeat(500), false).chars().count() <= BODY_MAX);
    }

    #[test]
    fn the_body_is_the_answer_or_why_there_is_none() {
        assert_eq!(ended_body("**Hi**", None, true), "Hi");
        assert_eq!(ended_body(" \n", None, true), "Đã trả lời xong.");
        assert_eq!(ended_body("half an ans", Some(ErrorCode::QuotaExceeded), false), "The quota is used up; the answer did not finish.");
        assert_eq!(ended_body("half", Some(ErrorCode::Crashed), true), "Có lỗi, chưa trả lời xong.");
        assert_eq!(approval_body("rm -rf\nbuild", true), "Cần bạn cho phép: rm -rf build");
    }

    #[test]
    fn a_stopped_answer_is_not_told() {
        let end = |r: &str| AgentEvent::TurnEnd { conv_id: "c".into(), stop_reason: r.into() };
        assert_eq!(wants(&end("end_turn")), Some(("c", Wants::Ended(None))));
        assert_eq!(wants(&end("cancelled")), Some(("c", Wants::Gone)));
        assert_eq!(wants(&AgentEvent::Error { conv_id: "c".into(), code: ErrorCode::Crashed, hint: None }), Some(("c", Wants::Ended(Some(ErrorCode::Crashed)))));
        assert_eq!(wants(&AgentEvent::ApprovalDone { conv_id: "c".into(), id: "a".into() }), Some(("c", Wants::Answered)));
        assert_eq!(wants(&AgentEvent::TextDelta { conv_id: "c".into(), text: "x".into() }), None);
    }

    #[test]
    fn an_ended_answer_is_told_once_and_never_when_it_is_old_news() {
        let mut w = Waiting::default();
        let first = w.add("c");
        let second = w.add("c"); // the chat answered again (or failed) before the first was told
        let other = w.add("d");
        assert!(!w.take("c", first));
        assert!(w.take("c", second));
        assert!(!w.take("c", second), "once");
        w.drop_chat("d"); // stopped, seen or deleted meanwhile
        assert!(!w.take("d", other));
        assert!(w.by_chat.is_empty());
    }

    #[test]
    fn a_codex_citation_reads_as_the_file_name() {
        assert_eq!(plain("See :codex-file-citation{path=\"/w/a b.ts\" line=3} and :codex-file-citation{path=\"C:\\w\\c.rs\"}."), "See a b.ts and c.rs.");
        assert_eq!(plain("cut :codex-file-citation{path="), "cut :codex-file-citation{path=");
    }

    #[test]
    fn only_the_chat_on_a_whole_visible_dock_is_watched() {
        assert!(watching(true, false, Some("c"), "c"));
        assert!(!watching(false, false, Some("c"), "c"), "hidden");
        assert!(!watching(true, true, Some("c"), "c"), "the rail");
        assert!(!watching(true, false, Some("d"), "c"), "another chat");
        assert!(!watching(true, false, None, "c"), "a new chat");
    }
}
