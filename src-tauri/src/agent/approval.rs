//! Permission requests that wait for the user (every mode but Full access).
//!
//! An adapter that gets a request from its CLI asks the broker: the dock is told with
//! `AgentEvent::Approval` and the adapter awaits the answer, given by `answer_approval` from the
//! page or by Stop (`deny_all`). Requests are live only: never recorded, never handed off, and their
//! ids are random (never a session id).
use super::{AgentEvent, EventTx, ToolKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use tokio::sync::oneshot;

/// A live session's permission mode: set at start from its spec, changed by Settings
/// (`SessionManager::set_permission`) and read at each turn and each permission request.
pub type ModeCell = Arc<Mutex<crate::config::PermissionMode>>;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalAnswer {
    Once,
    Always,
    Deny,
    /// Stop (or the turn ending): the CLI is told the turn was cancelled, not that the user said no.
    Stop,
}

/// A request still waiting, as a reopened chat lists it (`pending_approvals`).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Pending {
    pub id: String,
    pub kind: ToolKind,
    pub title: String,
    pub always: bool,
    pub once: bool,
}

struct Waiting {
    conv: String,
    shown: Pending,
    tx: oneshot::Sender<ApprovalAnswer>,
}

#[derive(Default)]
pub struct ApprovalBroker {
    pending: Mutex<HashMap<String, Waiting>>,
}

pub static BROKER: LazyLock<ApprovalBroker> = LazyLock::new(ApprovalBroker::default);

impl ApprovalBroker {
    /// Hold a request of `conv` and tell the dock (`events`). The receiver gets the user's answer,
    /// or `Deny` when the request is dropped (Stop, the chat going away).
    /// `always`: the CLI can allow it for the session; `once`: it can allow it this time only.
    pub fn ask(&self, conv: &str, events: Option<&EventTx>, kind: ToolKind, title: String, always: bool, once: bool) -> (String, oneshot::Receiver<ApprovalAnswer>) {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        let shown = Pending { id: id.clone(), kind, title: title.clone(), always, once };
        self.pending.lock().unwrap().insert(id.clone(), Waiting { conv: conv.to_string(), shown, tx });
        if let Some(ev) = events {
            let _ = ev.send(AgentEvent::Approval { conv_id: conv.to_string(), id: id.clone(), kind, title, always, once });
        }
        (id, rx)
    }

    /// The requests of `conv` still waiting (a chat opened again shows their cards).
    pub fn pending(&self, conv: &str) -> Vec<Pending> {
        self.pending.lock().unwrap().values().filter(|w| w.conv == conv).map(|w| w.shown.clone()).collect()
    }

    /// The user's answer to `id` of `conv`; false when it is no longer waiting (answered, stopped).
    pub fn answer(&self, conv: &str, id: &str, a: ApprovalAnswer) -> bool {
        let mut g = self.pending.lock().unwrap();
        match g.get(id) {
            Some(w) if w.conv == conv => g.remove(id).unwrap().tx.send(a).is_ok(),
            _ => false,
        }
    }

    /// Stop, the turn ending or the session dying: every request of `conv` still waiting is
    /// answered `Stop`.
    pub fn deny_all(&self, conv: &str) {
        let mut g = self.pending.lock().unwrap();
        let ids: Vec<String> = g.iter().filter(|(_, w)| w.conv == conv).map(|(k, _)| k.clone()).collect();
        for id in ids {
            if let Some(w) = g.remove(&id) {
                let _ = w.tx.send(ApprovalAnswer::Stop);
            }
        }
    }
}

/// Wait for the answer (a dropped request is a denial) and tell the dock the card is done.
pub async fn wait(conv: &str, id: &str, rx: oneshot::Receiver<ApprovalAnswer>, events: Option<EventTx>) -> ApprovalAnswer {
    let a = rx.await.unwrap_or(ApprovalAnswer::Stop);
    if let Some(ev) = events {
        let _ = ev.send(AgentEvent::ApprovalDone { conv_id: conv.to_string(), id: id.to_string() });
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn two_pending_requests_resolve_independently() {
        let b = ApprovalBroker::default();
        let (tx, mut ev) = tokio::sync::mpsc::unbounded_channel();
        let (a, ra) = b.ask("c", Some(&tx), ToolKind::Command, "ls".into(), false, true);
        let (z, rz) = b.ask("c", Some(&tx), ToolKind::FileEdit, "a.rs".into(), true, true);
        assert_ne!(a, z);
        assert!(matches!(ev.recv().await, Some(AgentEvent::Approval { title, always: false, .. }) if title == "ls"));
        assert!(b.answer("c", &z, ApprovalAnswer::Always));
        assert!(b.answer("c", &a, ApprovalAnswer::Deny));
        assert_eq!(rz.await.unwrap(), ApprovalAnswer::Always);
        assert_eq!(ra.await.unwrap(), ApprovalAnswer::Deny);
    }

    #[tokio::test]
    async fn waiting_requests_are_listed_for_a_reopened_chat_and_stop_says_stop() {
        let b = ApprovalBroker::default();
        let (a, ra) = b.ask("c", None, ToolKind::Command, "ls".into(), true, false);
        let _other = b.ask("d", None, ToolKind::Command, "pwd".into(), false, true);
        let p = b.pending("c");
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].id.as_str(), p[0].title.as_str(), p[0].always, p[0].once), (a.as_str(), "ls", true, false));
        b.deny_all("c");
        assert_eq!(ra.await.unwrap(), ApprovalAnswer::Stop, "Stop is told apart from Deny");
        assert!(b.pending("c").is_empty());
    }

    #[tokio::test]
    async fn an_answer_after_stop_is_ignored() {
        let b = ApprovalBroker::default();
        let (a, ra) = b.ask("c", None, ToolKind::Command, "ls".into(), false, true);
        let (o, ro) = b.ask("other", None, ToolKind::Command, "ls".into(), false, true);
        b.deny_all("c");
        assert_eq!(ra.await.unwrap(), ApprovalAnswer::Stop);
        assert!(!b.answer("c", &a, ApprovalAnswer::Once), "already denied");
        assert!(!b.answer("c", &o, ApprovalAnswer::Once), "another chat's request is not this chat's");
        assert!(b.answer("other", &o, ApprovalAnswer::Once));
        assert_eq!(ro.await.unwrap(), ApprovalAnswer::Once);
    }
}
