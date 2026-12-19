//! A lease belongs to one dock renderer. No snapshot is written to disk.
use crate::{
    commands::valid_id,
    config::{AgentKind, Choice},
};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{State, WebviewWindow};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attachment {
    id: String,
    path: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    agent: AgentKind,
    folder: Option<String>,
    choice: Option<Choice>,
    /// The agent came from the start rule, not from the user (it may still change).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    auto: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredDraft {
    text: String,
    atts: Vec<Attachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ctx: Option<Context>,
    incomplete: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    active: String,
    saved: bool,
    drafts: Vec<(String, StoredDraft)>,
    unsent: Vec<String>,
    selection: (u32, u32),
    pending: bool,
}

impl Snapshot {
    fn valid(&self) -> bool {
        let mut ids = std::collections::HashSet::new();
        valid_id(&self.active)
            && self.unsent.iter().all(|id| valid_id(id))
            && self.drafts.iter().all(|(id, d)| {
                valid_id(id)
                    && ids.insert(id)
                    && d.atts.len() <= crate::attachments::MAX_IMAGES
                    && d.atts
                        .iter()
                        .all(|a| valid_id(&a.id) && std::path::Path::new(&a.path).is_absolute())
            })
    }
}

#[derive(Default)]
pub struct Recovery {
    restoring: bool,
    epoch: u32,
    seq: u32,
    snapshot: Option<Snapshot>,
}
#[derive(Serialize)]
pub struct Lease {
    epoch: u32,
    snapshot: Option<Snapshot>,
}

impl Recovery {
    fn invalidate(&mut self) {
        self.restoring = false;
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.seq = 0;
    }
    fn begin(&mut self) -> Lease {
        self.invalidate();
        self.restoring = self.snapshot.is_some();
        Lease {
            epoch: self.epoch,
            snapshot: self.snapshot.clone(),
        }
    }
    fn put(&mut self, epoch: u32, seq: u32, snapshot: Snapshot) -> bool {
        if epoch == 0 || epoch != self.epoch || seq <= self.seq || !snapshot.valid() {
            return false;
        }
        self.snapshot = Some(snapshot);
        self.seq = seq;
        true
    }
    pub fn forget(&mut self, id: &str) {
        self.invalidate();
        if id == "*" {
            self.snapshot = None;
            return;
        }
        if let Some(s) = &mut self.snapshot {
            s.drafts.retain(|(key, _)| key != id);
            s.unsent.retain(|key| key != id);
            if s.active == id {
                s.active.clear();
                s.saved = false;
                s.pending = false;
                s.selection = (0, 0);
            }
            if s.active.is_empty() && s.drafts.is_empty() {
                self.snapshot = None
            }
        }
    }
}

pub type Shared = Mutex<Recovery>;
#[tauri::command]
pub fn begin_recovery(window: WebviewWindow, state: State<'_, Shared>) -> Result<Lease, ()> {
    if window.label() != "dock" {
        return Err(());
    }
    Ok(state.lock().map_err(|_| ())?.begin())
}

#[tauri::command]
pub fn save_recovery(
    window: WebviewWindow,
    state: State<'_, Shared>,
    epoch: u32,
    seq: u32,
    snapshot: Snapshot,
) -> bool {
    window.label() == "dock" && state.lock().is_ok_and(|mut r| r.put(epoch, seq, snapshot))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_draft_context_remembers_whether_its_agent_was_automatic() {
        let auto: StoredDraft = serde_json::from_str(r#"{"text":"","atts":[],"incomplete":false,"ctx":{"agent":"codex","folder":null,"choice":null,"auto":true}}"#).unwrap();
        assert!(auto.ctx.as_ref().unwrap().auto);
        assert!(serde_json::to_string(&auto).unwrap().contains(r#""auto":true"#));
        // An older snapshot has no flag: the agent counts as chosen, and a chosen one writes none.
        let old: StoredDraft = serde_json::from_str(r#"{"text":"","atts":[],"incomplete":false,"ctx":{"agent":"codex","folder":null,"choice":null}}"#).unwrap();
        assert!(!old.ctx.as_ref().unwrap().auto);
        assert!(!serde_json::to_string(&old).unwrap().contains("auto"));
    }

    #[test]
    fn rejects_stale_writers_and_deleted_chats() {
        let mut state = Recovery::default();
        let first = state.begin().epoch;
        let snap = Snapshot {
            active: "c-old".into(),
            ..Snapshot::default()
        };
        assert!(state.put(first, 2, snap.clone()));
        assert!(!state.put(first, 1, snap.clone()));
        let next = state.begin();
        assert_eq!(next.snapshot.unwrap().active, "c-old");
        assert!(!state.put(first, 3, snap.clone()));
        state.forget("c-old");
        assert!(!state.put(next.epoch, 4, snap));
        assert!(state.begin().snapshot.is_none());
    }

    #[test]
    fn deleting_active_preserves_other_drafts_and_rejects_invalid_updates() {
        let mut state = Recovery::default();
        let epoch = state.begin().epoch;
        let snap = Snapshot {
            active: "a".into(),
            unsent: vec!["b".into()],
            drafts: vec![("b".into(), StoredDraft::default())],
            ..Snapshot::default()
        };
        assert!(state.put(epoch, 1, snap.clone()));
        assert!(!state.put(
            epoch,
            2,
            Snapshot {
                active: "../outside".into(),
                ..snap
            }
        ));
        state.forget("a");
        let kept = state.begin().snapshot.unwrap();
        assert_eq!(kept.active, "");
        assert_eq!(kept.drafts[0].0, "b");
        state.forget("*");
        assert!(state.begin().snapshot.is_none());
    }
}
#[test]
fn hidden_and_repeated_crashes_wait_for_one_map() {
    let mut g = ReloadGate::default();
    assert_eq!(g.terminated(0, true), Action::Reload);
    assert_eq!(g.terminated(9999, true), Action::Wait);
    assert_eq!(g.mapped(), Action::Reload);
    assert_eq!(g.mapped(), Action::None);
    assert_eq!(g.terminated(19999, true), Action::Reload);
    assert_eq!(g.terminated(31000, false), Action::Wait);
    assert_eq!(g.mapped(), Action::Reload);
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Reload,
    Wait,
    None,
}
#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
pub struct ReloadGate {
    pub last: Option<u64>,
    pending: bool,
}
#[cfg(any(target_os = "linux", test))]
impl ReloadGate {
    pub fn terminated(&mut self, now_ms: u64, visible: bool) -> Action {
        let repeated = self
            .last
            .replace(now_ms)
            .is_some_and(|t| now_ms.saturating_sub(t) < 10000);
        self.pending = repeated || !visible;
        if self.pending {
            Action::Wait
        } else {
            Action::Reload
        }
    }
    pub fn mapped(&mut self) -> Action {
        if std::mem::take(&mut self.pending) {
            Action::Reload
        } else {
            Action::None
        }
    }
}

#[tauri::command]
pub fn recovery_ready(window: WebviewWindow, state: State<'_, Shared>, epoch: u32) {
    if window.label() != "dock" {
        return;
    }
    if let Ok(mut r) = state.lock() {
        if epoch == r.epoch && r.restoring {
            r.restoring = false;
            eprintln!("Dock renderer action=restored");
        }
    }
}
