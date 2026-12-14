//! Checks against the real CLIs installed on this machine. Ignored by default; run with
//! `cargo test --test live_cli -- --ignored --nocapture`. The catalog check sends no prompt.
use edgemate_lib::agent::catalog::{fetch, CatalogStatus};
use edgemate_lib::agent::launch::default_spec;
use edgemate_lib::config::AgentKind;
use edgemate_lib::agent::manager::SessionManager;
use edgemate_lib::agent::{AgentEvent, Prompt, ToolKind};
use std::time::Duration;
use tokio::sync::mpsc;

/// A cheap model and low effort per agent (all three CLIs report these on the dev machine).
fn cheap(kind: AgentKind) -> (&'static str, &'static str) {
    match kind {
        AgentKind::Agy => ("gemini-4-neon", "low"),
        AgentKind::Codex => ("gpt-5.6-luna", "low"),
        AgentKind::Claude => ("haiku", "low"),
    }
}

async fn turn(m: &SessionManager, conv: &str, kind: AgentKind, p: Prompt) -> Vec<AgentEvent> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.reserve(conv).unwrap();
    m.run_reserved(conv, kind, std::env::temp_dir(), p, tx).await;
    let mut v = vec![];
    while let Ok(e) = rx.try_recv() {
        v.push(e);
    }
    v
}

fn text(evs: &[AgentEvent]) -> String {
    evs.iter().filter_map(|e| if let AgentEvent::TextDelta { text, .. } = e { Some(text.as_str()) } else { None }).collect()
}

/// One short answer, an image question, a model/effort change, then Stop — per agent. Uses quota.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_turns() {
    let img = std::env::temp_dir().join("edgemate-live-red.png");
    image::RgbImage::from_pixel(64, 64, image::Rgb([220, 20, 20])).save(&img).unwrap();
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy] {
        let m = SessionManager::new(default_spec);
        let conv = format!("live-{kind:?}");
        let (model, effort) = cheap(kind);
        let p = Prompt { text: "Reply with the single word ok".into(), model: Some(model.into()), effort: Some(effort.into()), ..Default::default() };
        let evs = turn(&m, &conv, kind, p).await;
        println!("{kind:?} ok-turn: {:?} last={:?}", text(&evs), evs.last());
        assert!(text(&evs).to_lowercase().contains("ok"), "{kind:?} {evs:?}");
        assert!(matches!(evs.last(), Some(AgentEvent::TurnEnd { .. })), "{kind:?} {evs:?}");

        let p = Prompt {
            text: "What colour is [Image #1]? Answer with one word.".into(),
            images: vec![img.clone()],
            model: Some(model.into()),
            effort: Some("medium".into()),
            ..Default::default()
        };
        let evs = turn(&m, &conv, kind, p).await;
        println!("{kind:?} image-turn: {:?} last={:?}", text(&evs), evs.last());
        assert!(text(&evs).to_lowercase().contains("red"), "{kind:?} {evs:?}");

        let (tx, mut rx) = mpsc::unbounded_channel();
        let turn_id = m.reserve(&conv).unwrap();
        let p = Prompt { text: "Count slowly from 1 to 200, one number per line, no other text.".into(), ..Default::default() };
        let m = std::sync::Arc::new(m);
        let run = tokio::spawn({
            let (m, conv) = (m.clone(), conv.clone());
            async move { m.run_reserved(&conv, kind, std::env::temp_dir(), p, tx).await }
        });
        let mut first = None;
        while let Some(e) = tokio::time::timeout(Duration::from_secs(90), rx.recv()).await.ok().flatten() {
            if matches!(e, AgentEvent::TextDelta { .. }) {
                first = Some(e);
                break;
            }
        }
        assert!(first.is_some(), "{kind:?}: no text before stop");
        let t0 = std::time::Instant::now();
        assert!(m.cancel_turn(&conv, turn_id).await);
        tokio::time::timeout(Duration::from_secs(10), run).await.expect("stop took too long").unwrap();
        let mut rest = vec![];
        while let Ok(e) = rx.try_recv() {
            rest.push(e);
        }
        println!("{kind:?} stop after {:?}: last={:?}", t0.elapsed(), rest.last());
        assert!(matches!(rest.last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"), "{kind:?} {rest:?}");
        m.shutdown_all().await;
    }
}

#[tokio::test]
#[ignore]
async fn live_catalogs() {
    for kind in [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude] {
        let c = fetch(&default_spec(kind), &std::env::temp_dir(), Duration::from_secs(30)).await;
        println!(
            "{kind:?}: {:?}, models {:?}, commands {}, skills {}",
            c.status,
            c.models.iter().map(|m| format!("{}[{}]", m.name, m.efforts.join("/"))).collect::<Vec<_>>(),
            c.commands.len(),
            c.skills.len()
        );
        assert_eq!(c.status, CatalogStatus::Ready, "{kind:?}");
        assert!(!c.models.is_empty(), "{kind:?}");
    }
}

// ---- plan 3: resume and handoff against the real CLIs (uses quota; owner approved)

use edgemate_lib::agent::manager::{Fallback, Start};
use edgemate_lib::history::{ConvChoice, History};
use edgemate_lib::recorder::{plan_send, Recorder};

async fn run_with(m: &SessionManager, conv: &str, kind: AgentKind, p: Prompt, start: Start) -> Vec<AgentEvent> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.reserve_for(conv, kind).unwrap();
    m.run_with(conv, kind, std::env::temp_dir(), p, start, tx).await;
    let mut v = vec![];
    while let Ok(e) = rx.try_recv() {
        v.push(e);
    }
    v
}

fn cheap_prompt(kind: AgentKind, text: &str) -> Prompt {
    let (model, effort) = cheap(kind);
    Prompt { text: text.into(), model: Some(model.into()), effort: Some(effort.into()), ..Default::default() }
}

/// Remember a word, end the process, resume the session in a new process, ask for the word.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_resume() {
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy] {
        let conv = format!("resume-{kind:?}");
        let m = SessionManager::new(default_spec);
        let evs = run_with(&m, &conv, kind, cheap_prompt(kind, "Remember the word kiwi for later. Reply with just: ok"), Start::default()).await;
        let id = evs.iter().rev().find_map(|e| if let AgentEvent::Session { native_id, .. } = e { Some(native_id.clone()) } else { None });
        println!("{kind:?} first: {:?} session={id:?}", text(&evs));
        let id = id.expect("session id reported");
        m.shutdown_all().await;

        let m = SessionManager::new(default_spec);
        let evs = run_with(&m, &conv, kind, cheap_prompt(kind, "Which word did I ask you to remember? Reply with that one word."), Start { resume: Some(id), fallback: None }).await;
        println!("{kind:?} resumed: {:?} last={:?}", text(&evs), evs.last());
        assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Notice { code, .. } if code == "context_moved")), "{kind:?} resume fell back: {evs:?}");
        assert!(text(&evs).to_lowercase().contains("kiwi"), "{kind:?} {evs:?}");
        m.shutdown_all().await;
    }
}

/// An unknown session id: the agent refuses before taking the question, the app starts fresh
/// with the fallback (this records what each CLI does when it does not know the id).
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_unknown_session_falls_back() {
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy] {
        let m = SessionManager::new(default_spec);
        let bogus = match kind {
            AgentKind::Codex => "00000000-0000-7000-8000-000000000000",
            _ => "00000000-0000-4000-8000-000000000000",
        };
        let start = Start { resume: Some(bogus.into()), fallback: Some(Fallback::of(cheap_prompt(kind, "Reply with just: fallback-ok"))) };
        let evs = run_with(&m, &format!("bogus-{kind:?}"), kind, cheap_prompt(kind, "Reply with just: resumed"), start).await;
        println!("{kind:?}: {:?} last={:?}", text(&evs), evs.last());
        assert!(matches!(evs.first(), Some(AgentEvent::Notice { code, .. }) if code == "context_moved"), "{kind:?} {evs:?}");
        assert!(text(&evs).to_lowercase().contains("fallback-ok"), "{kind:?} {evs:?}");
        m.shutdown_all().await;
    }
}

/// Codex runs a command; the chat switches to Claude, which must know what the command printed
/// (a random value made by the command itself: it is in no question, command or prose).
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_handoff_codex_to_claude() {
    let h = std::sync::Arc::new(History::open_in_memory().unwrap());
    let rec = Recorder::new(h.clone(), Default::default());
    let m = SessionManager::new(default_spec);
    let conv = "handoff-live";
    let ask_codex = "Run exactly this shell command and nothing else:\nod -An -N6 -tx1 /dev/urandom | tr -d ' \\n'\nThen reply with just the word: done (do not repeat the output).";
    let ask_claude = "What exact text did the last shell command in this conversation print? Reply with just that text.";
    let mut value = String::new();
    for (kind, q) in [(AgentKind::Codex, ask_codex), (AgentKind::Claude, ask_claude)] {
        let (model, effort) = cheap(kind);
        let choice = ConvChoice { agent: kind, model: Some(model.into()), effort: Some(effort.into()) };
        let p = plan_send(&h, conv, "/tmp", &choice, q, q, &[], 2).unwrap();
        rec.begin_turn(conv, p.answer, kind, p.slash, p.start.resume.clone());
        if kind == AgentKind::Claude {
            assert!(p.text.contains(&value), "the handoff carries the output: {}", p.text);
        }
        let evs = run_with(&m, conv, kind, Prompt { text: p.text, ..cheap_prompt(kind, "") }, p.start).await;
        for e in &evs {
            rec.on_event(e, 4);
        }
        println!("{kind:?}: {:?} last={:?}", text(&evs), evs.last());
        match kind {
            AgentKind::Codex => {
                // The output of a successful command call, matched to that call by its id.
                let commands: Vec<(&String, &String)> = evs
                    .iter()
                    .filter_map(|e| match e {
                        AgentEvent::Tool { call_id, kind: ToolKind::Command, title, .. } => Some((call_id, title)),
                        _ => None,
                    })
                    .collect();
                value = evs
                    .iter()
                    .find_map(|e| match e {
                        AgentEvent::ToolDone { call_id, output, ok: true, .. } if commands.iter().any(|(id, _)| *id == call_id) => {
                            Some(output.trim().to_string()).filter(|o| o.len() == 12 && o.chars().all(|c| c.is_ascii_hexdigit()))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("no random value in a successful command's output: {evs:?}"));
                // Only the command output holds it: not a question, not a command line, not Codex's prose.
                assert!(!ask_codex.contains(&value) && !ask_claude.contains(&value));
                assert!(commands.iter().all(|(_, t)| !t.contains(&value)), "the command itself printed a literal: {commands:?}");
                assert!(!text(&evs).contains(&value), "Codex repeated the value: {}", text(&evs));
            }
            _ => assert!(text(&evs).contains(&value), "{evs:?}"),
        }
    }
    m.shutdown_all().await;
}
