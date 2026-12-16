//! Permission requests that wait for the user (every mode but Full access).
//!
//! An adapter that gets a request from its CLI asks the broker: the dock is told with
//! `AgentEvent::Approval` and the adapter awaits the answer, given by `answer_approval` from the
//! page or by Stop (`deny_all`). Requests are live only: never recorded, never handed off, and their
//! ids are random (never a session id).
use super::{AgentEvent, EventTx, ToolKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use tokio::sync::oneshot;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalAnswer {
    Once,
    Always,
    Deny,
}

#[derive(Default)]
pub struct ApprovalBroker {
    pending: Mutex<HashMap<String, (String, oneshot::Sender<ApprovalAnswer>)>>,
}

pub static BROKER: LazyLock<ApprovalBroker> = LazyLock::new(ApprovalBroker::default);

impl ApprovalBroker {
    /// Hold a request of `conv` and tell the dock (`events`). The receiver gets the user's answer,
    /// or `Deny` when the request is dropped (Stop, the chat going away).
    pub fn ask(&self, conv: &str, events: Option<&EventTx>, kind: ToolKind, title: String, always: bool) -> (String, oneshot::Receiver<ApprovalAnswer>) {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), (conv.to_string(), tx));
        if let Some(ev) = events {
            let _ = ev.send(AgentEvent::Approval { conv_id: conv.to_string(), id: id.clone(), kind, title, always });
        }
        (id, rx)
    }

    /// The user's answer to `id` of `conv`; false when it is no longer waiting (answered, stopped).
    pub fn answer(&self, conv: &str, id: &str, a: ApprovalAnswer) -> bool {
        let mut g = self.pending.lock().unwrap();
        match g.get(id) {
            Some((c, _)) if c == conv => {
                let (_, tx) = g.remove(id).unwrap();
                tx.send(a).is_ok()
            }
            _ => false,
        }
    }

    /// Stop: every request of `conv` still waiting is denied.
    pub fn deny_all(&self, conv: &str) {
        let mut g = self.pending.lock().unwrap();
        let ids: Vec<String> = g.iter().filter(|(_, (c, _))| c == conv).map(|(k, _)| k.clone()).collect();
        for id in ids {
            if let Some((_, tx)) = g.remove(&id) {
                let _ = tx.send(ApprovalAnswer::Deny);
            }
        }
    }
}

/// Wait for the answer (a dropped request is a denial) and tell the dock the card is done.
pub async fn wait(conv: &str, id: &str, rx: oneshot::Receiver<ApprovalAnswer>, events: Option<EventTx>) -> ApprovalAnswer {
    let a = rx.await.unwrap_or(ApprovalAnswer::Deny);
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
        let (a, ra) = b.ask("c", Some(&tx), ToolKind::Command, "ls".into(), false);
        let (z, rz) = b.ask("c", Some(&tx), ToolKind::FileEdit, "a.rs".into(), true);
        assert_ne!(a, z);
        assert!(matches!(ev.recv().await, Some(AgentEvent::Approval { title, always: false, .. }) if title == "ls"));
        assert!(b.answer("c", &z, ApprovalAnswer::Always));
        assert!(b.answer("c", &a, ApprovalAnswer::Deny));
        assert_eq!(rz.await.unwrap(), ApprovalAnswer::Always);
        assert_eq!(ra.await.unwrap(), ApprovalAnswer::Deny);
    }

    #[tokio::test]
    async fn an_answer_after_stop_is_ignored() {
        let b = ApprovalBroker::default();
        let (a, ra) = b.ask("c", None, ToolKind::Command, "ls".into(), false);
        let (o, ro) = b.ask("other", None, ToolKind::Command, "ls".into(), false);
        b.deny_all("c");
        assert_eq!(ra.await.unwrap(), ApprovalAnswer::Deny);
        assert!(!b.answer("c", &a, ApprovalAnswer::Once), "already denied");
        assert!(!b.answer("c", &o, ApprovalAnswer::Once), "another chat's request is not this chat's");
        assert!(b.answer("other", &o, ApprovalAnswer::Once));
        assert_eq!(ro.await.unwrap(), ApprovalAnswer::Once);
    }
}
