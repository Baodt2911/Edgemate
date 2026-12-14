//! How full an agent's context is, and what each model's window is.
use crate::config::AgentKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

const FILE: &str = "context_windows.json";

/// The context of one chat's agent session as the dock shows it. `window == 0` means the window
/// is not known (the dock draws the ring grey); `at == 0` means nothing was measured yet.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ContextState {
    pub conv_id: String,
    pub agent: AgentKind,
    pub used: u64,
    pub window: u64,
    pub compact_threshold: Option<u64>,
    pub compacted: bool,
    /// Unix milliseconds.
    pub at: i64,
}

impl ContextState {
    pub fn empty(conv_id: String, agent: AgentKind) -> Self {
        Self { conv_id, agent, used: 0, window: 0, compact_threshold: None, compacted: false, at: 0 }
    }
}

/// The context window last seen for each model, so a sample without one can still be drawn.
/// Rust-only file: written atomically, a failed write keeps the value in memory, a corrupt file is
/// ignored.
pub struct ContextWindows {
    path: PathBuf,
    map: Mutex<HashMap<String, u64>>,
}

impl ContextWindows {
    pub fn new(dir: PathBuf) -> Self {
        let path = dir.join(FILE);
        let map = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Self { path, map: Mutex::new(map) }
    }

    pub fn get(&self, model: &str) -> Option<u64> {
        self.map.lock().unwrap().get(model).copied()
    }

    /// Remember `window` for `model` (0 is "unknown" and is not remembered).
    pub fn learn(&self, model: &str, window: u64) {
        if window == 0 {
            return;
        }
        let json = {
            let mut m = self.map.lock().unwrap();
            if m.get(model) == Some(&window) {
                return;
            }
            m.insert(model.to_string(), window);
            serde_json::to_vec(&*m)
        };
        if let Ok(b) = json {
            let _ = crate::config::write_atomic(&self.path, &b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_falls_back_to_last_known_for_the_model() {
        let d = tempfile::tempdir().unwrap();
        let w = ContextWindows::new(d.path().to_path_buf());
        assert_eq!(w.get("m"), None);
        w.learn("m", 200_000);
        assert_eq!(w.get("m"), Some(200_000));
        w.learn("m", 0); // unknown is not learned
        assert_eq!(w.get("m"), Some(200_000));
        // A new process remembers it.
        assert_eq!(ContextWindows::new(d.path().to_path_buf()).get("m"), Some(200_000));
        assert_eq!(w.get("other"), None);
    }

    #[test]
    fn windows_file_is_atomic_and_corrupt_is_ignored() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("context_windows.json"), "{oops").unwrap();
        let w = ContextWindows::new(d.path().to_path_buf());
        assert_eq!(w.get("m"), None);
        w.learn("m", 1000);
        assert!(!d.path().join("context_windows.json.tmp").exists());
        assert_eq!(ContextWindows::new(d.path().to_path_buf()).get("m"), Some(1000));
        // A write that fails keeps the value in memory.
        let bad = ContextWindows::new(d.path().join("missing").join("file-in-the-way"));
        std::fs::create_dir_all(d.path().join("missing")).unwrap();
        std::fs::write(d.path().join("missing").join("file-in-the-way"), "x").unwrap();
        bad.learn("n", 5);
        assert_eq!(bad.get("n"), Some(5));
    }

    #[test]
    fn empty_state_is_all_zero() {
        let e = ContextState::empty("c".into(), AgentKind::Claude);
        assert_eq!((e.used, e.window, e.compact_threshold, e.compacted, e.at), (0, 0, None, false, 0));
    }
}
