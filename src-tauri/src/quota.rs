//! How much of an account's quota is used, normalized from what each CLI reports.
//!
//! Rust keeps codes and numbers only (no translated text, nothing about the account): the dock
//! translates. `QuotaState::effective` is the one place that applies the "reset time passed" rule.
use crate::config::AgentKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

const FILE: &str = "quota.json";
/// A quota read is skipped when the last one is younger than this (unless forced).
const MIN_READ_GAP_SECS: i64 = 60;
/// From this many percent a window warns.
const WARN_PERCENT: u32 = 90;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    FiveHour,
    SevenDay,
    SevenDayOpus,
    SevenDaySonnet,
    Overage,
    Duration,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum WindowStatus {
    Ok,
    Warning,
    Rejected,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum QuotaSource {
    Live,
    Cache,
    None,
}

/// One limit window of an account.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct QuotaWindow {
    /// Stable key: merges updates, keys the dock's list.
    pub id: String,
    pub kind: WindowKind,
    pub window_mins: Option<u64>,
    pub bucket_name: Option<String>,
    /// 0..=100; None = not known (not 0%).
    pub used_percent: Option<u32>,
    /// Unix seconds.
    pub resets_at: Option<i64>,
    pub status: WindowStatus,
    /// Computed by `effective` (stored as false).
    #[serde(default)]
    pub expired: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct QuotaState {
    pub agent: AgentKind,
    pub windows: Vec<QuotaWindow>,
    pub exhausted: bool,
    pub warning: bool,
    pub plan: Option<String>,
    /// Unix seconds.
    pub fetched_at: i64,
    pub source: QuotaSource,
}

impl QuotaState {
    pub fn empty(agent: AgentKind) -> Self {
        Self { agent, windows: vec![], exhausted: false, warning: false, plan: None, fetched_at: 0, source: QuotaSource::None }
    }

    /// The state as of `now`: windows whose reset time has come are `expired` and count for
    /// nothing. `exhausted` stands when a live window is rejected or full, or when the stored flag is
    /// set and no window has reset since the read (a reset makes the flag stale; the next read
    /// brings a fresh one) or there are no windows. `warning`: a live warning window or one
    /// at 90% or more.
    pub fn effective(&self, now: i64) -> QuotaState {
        let mut s = self.clone();
        for w in &mut s.windows {
            w.expired = w.resets_at.is_some_and(|r| r <= now);
        }
        let live = || s.windows.iter().filter(|w| !w.expired);
        let any_expired = s.windows.iter().any(|w| w.expired);
        let full = |w: &&QuotaWindow| w.status == WindowStatus::Rejected || w.used_percent.is_some_and(|p| p >= 100);
        let exhausted = live().any(|w| full(&w)) || (self.exhausted && !any_expired);
        let warning = live().any(|w| w.status == WindowStatus::Warning || w.used_percent.is_some_and(|p| p >= WARN_PERCENT));
        s.exhausted = exhausted;
        s.warning = warning;
        s
    }
}

fn kind_from_mins(mins: Option<u64>) -> WindowKind {
    match mins {
        Some(300) => WindowKind::FiveHour,
        Some(10080) => WindowKind::SevenDay,
        _ => WindowKind::Duration,
    }
}

fn percent(v: Option<&Value>) -> Option<u32> {
    let f = v?.as_f64()?;
    Some(f.clamp(0.0, 100.0).round() as u32)
}

fn secs(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::to_string)
}

fn codex_window(limit_id: &str, pos: &str, w: &Value, name: Option<&str>) -> QuotaWindow {
    let mins = w.get("windowDurationMins").and_then(Value::as_u64);
    QuotaWindow {
        id: format!("{limit_id}.{pos}"),
        kind: kind_from_mins(mins),
        window_mins: mins,
        bucket_name: name.map(str::to_string),
        used_percent: percent(w.get("usedPercent")),
        resets_at: secs(w.get("resetsAt")),
        status: WindowStatus::Ok,
        expired: false,
    }
}

fn reached(snap: &Value) -> bool {
    !snap.get("rateLimitReachedType").map_or(true, Value::is_null) || snap.get("spendControlReached").and_then(Value::as_bool) == Some(true)
}

/// Normalize the result of Codex's `account/rateLimits/read`. The bucket map wins when it has
/// entries (the top-level snapshot repeats one of them); otherwise the top-level snapshot is used.
pub fn from_codex(read: &Value, now: i64) -> QuotaState {
    // Each snapshot with the id it has in the map (used when the snapshot does not name itself).
    let mut snaps: Vec<(Option<&str>, &Value)> = read.get("rateLimitsByLimitId").and_then(Value::as_object).map(|m| m.iter().map(|(k, v)| (Some(k.as_str()), v)).collect()).unwrap_or_default();
    if snaps.is_empty() {
        snaps.extend(read.get("rateLimits").filter(|v| v.is_object()).map(|v| (None, v)));
    }
    let several = snaps.len() > 1;
    let mut s = QuotaState::empty(AgentKind::Codex);
    s.source = QuotaSource::Live;
    s.fetched_at = now;
    for (key, snap) in &snaps {
        let id = snap.get("limitId").and_then(Value::as_str).or(*key).unwrap_or("codex");
        let name = if several { snap.get("limitName").and_then(Value::as_str) } else { None };
        for pos in ["primary", "secondary"] {
            if let Some(w) = snap.get(pos).filter(|w| w.is_object()) {
                s.windows.push(codex_window(id, pos, w, name));
            }
        }
        if s.plan.is_none() {
            s.plan = text(snap.get("planType"));
        }
        s.exhausted |= reached(snap);
    }
    s.exhausted |= read.get("ordinaryUsageAllowed").and_then(Value::as_bool) == Some(false);
    s.warning = s.effective(now).warning;
    s
}

/// Fold Codex's sparse `account/rateLimits/updated` (`{rateLimits: snapshot}`) into `prev`: only the
/// bucket it names changes, null fields never erase, the exhausted flag and plan stay. `None` when
/// the bucket is not one we know (the caller reads the limits again).
pub fn merge_codex_push(prev: &QuotaState, params: &Value, now: i64) -> Option<QuotaState> {
    let snap = params.get("rateLimits").filter(|v| v.is_object())?;
    let id = snap.get("limitId").and_then(Value::as_str)?;
    let prefix = format!("{id}.");
    if !prev.windows.iter().any(|w| w.id.starts_with(&prefix)) {
        return None;
    }
    let mut s = prev.clone();
    s.fetched_at = now;
    s.source = QuotaSource::Live;
    // Names show only when the account has several buckets (a lone one is just "5 hours").
    let several = prev.windows.iter().filter_map(|w| w.id.split('.').next()).collect::<std::collections::HashSet<_>>().len() > 1;
    let name = text(snap.get("limitName")).filter(|_| several);
    for pos in ["primary", "secondary"] {
        let Some(w) = snap.get(pos).filter(|w| w.is_object()) else { continue };
        let new = codex_window(id, pos, w, None);
        match s.windows.iter_mut().find(|o| o.id == new.id) {
            Some(old) => {
                old.window_mins = new.window_mins.or(old.window_mins);
                old.kind = kind_from_mins(old.window_mins);
                old.used_percent = new.used_percent.or(old.used_percent);
                old.resets_at = new.resets_at.or(old.resets_at);
                if name.is_some() {
                    old.bucket_name = name.clone();
                }
            }
            None => {
                // A position the bucket did not have yet; it carries the bucket's name like its siblings.
                let sibling = s.windows.iter().find(|o| o.id.starts_with(&prefix)).and_then(|o| o.bucket_name.clone());
                s.windows.push(QuotaWindow { bucket_name: name.clone().or(sibling), ..new });
            }
        }
    }
    if let Some(p) = text(snap.get("planType")) {
        s.plan = Some(p);
    }
    s.exhausted |= reached(snap);
    s.warning = s.effective(now).warning;
    Some(s)
}

/// Fold one Claude `rate_limit_event.rate_limit_info` into the state (windows merge by
/// `rateLimitType`). Unknown or missing keys are tolerated; a missing `utilization` is "unknown".
pub fn apply_claude(prev: Option<QuotaState>, info: &Value, now: i64) -> QuotaState {
    let mut s = prev.unwrap_or_else(|| QuotaState::empty(AgentKind::Claude));
    let ty = info.get("rateLimitType").and_then(Value::as_str);
    let kind = match ty {
        Some("five_hour") => WindowKind::FiveHour,
        Some("seven_day") => WindowKind::SevenDay,
        Some("seven_day_opus") => WindowKind::SevenDayOpus,
        Some("seven_day_sonnet") => WindowKind::SevenDaySonnet,
        Some("overage") => WindowKind::Overage,
        _ => WindowKind::Duration,
    };
    let status = match info.get("status").and_then(Value::as_str) {
        Some("allowed_warning") => WindowStatus::Warning,
        Some("rejected") => WindowStatus::Rejected,
        _ => WindowStatus::Ok,
    };
    let used = info.get("utilization").and_then(Value::as_f64).map(|u| (u.clamp(0.0, 1.0) * 100.0).round() as u32);
    let w = QuotaWindow {
        id: ty.unwrap_or("other").to_string(),
        kind,
        window_mins: None,
        bucket_name: None,
        used_percent: used,
        resets_at: secs(info.get("resetsAt")),
        status,
        expired: false,
    };
    match s.windows.iter_mut().find(|o| o.id == w.id) {
        Some(old) => *old = w,
        None => s.windows.push(w),
    }
    s.agent = AgentKind::Claude;
    s.source = QuotaSource::Live;
    s.fetched_at = now;
    s.exhausted = s.windows.iter().any(|w| w.status == WindowStatus::Rejected);
    s.warning = s.effective(now).warning;
    s
}

/// The last quota state of each agent, kept in memory and in `quota.json` (Rust-only file: written
/// atomically, a failed write keeps memory, a corrupt file is ignored). agy has no quota and is
/// never stored.
pub struct QuotaStore {
    path: PathBuf,
    map: Mutex<HashMap<AgentKind, QuotaState>>,
    last_read: Mutex<HashMap<AgentKind, i64>>,
    /// Bumped by `clear`: a read started before it (the previous account) is not stored.
    generation: Mutex<HashMap<AgentKind, u64>>,
}

impl QuotaStore {
    pub fn new(dir: PathBuf) -> Self {
        let path = dir.join(FILE);
        let list: Vec<QuotaState> = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let map = list
            .into_iter()
            .filter(|s| s.agent != AgentKind::Agy)
            .map(|mut s| {
                s.source = QuotaSource::Cache;
                for w in &mut s.windows {
                    w.expired = false;
                }
                (s.agent, s)
            })
            .collect();
        Self { path, map: Mutex::new(map), last_read: Mutex::default(), generation: Mutex::default() }
    }

    fn save(&self, map: &HashMap<AgentKind, QuotaState>) {
        let mut list: Vec<&QuotaState> = map.values().collect();
        list.sort_by_key(|s| s.agent as u8);
        if let Ok(b) = serde_json::to_vec(&list) {
            let _ = crate::config::write_atomic(&self.path, &b);
        }
    }

    pub fn raw(&self, agent: AgentKind) -> Option<QuotaState> {
        self.map.lock().unwrap().get(&agent).cloned()
    }

    /// The state as of `now` (already `effective`); empty when nothing is known.
    pub fn get(&self, agent: AgentKind, now: i64) -> QuotaState {
        self.raw(agent).map_or_else(|| QuotaState::empty(agent), |s| s.effective(now))
    }

    /// Agy, Codex, Claude, in that order.
    pub fn all(&self, now: i64) -> Vec<QuotaState> {
        [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude].into_iter().map(|a| self.get(a, now)).collect()
    }

    pub fn put(&self, state: QuotaState) {
        if state.agent == AgentKind::Agy {
            return;
        }
        let mut m = self.map.lock().unwrap();
        m.insert(state.agent, state);
        self.save(&m);
    }

    /// The number a read of `agent` takes when it starts (see `put_if_current`).
    pub fn generation(&self, agent: AgentKind) -> u64 {
        self.generation.lock().unwrap().get(&agent).copied().unwrap_or(0)
    }

    /// `put`, unless the agent's quota was cleared since `generation` was taken.
    pub fn put_if_current(&self, generation: u64, state: QuotaState) -> bool {
        let mut m = self.map.lock().unwrap();
        if state.agent == AgentKind::Agy || self.generation(state.agent) != generation {
            return false;
        }
        m.insert(state.agent, state);
        self.save(&m);
        true
    }

    /// Forget an agent's quota (memory and file), e.g. after sign-out.
    pub fn clear(&self, agent: AgentKind) {
        let mut m = self.map.lock().unwrap();
        *self.generation.lock().unwrap().entry(agent).or_default() += 1;
        if m.remove(&agent).is_some() {
            self.save(&m);
        }
        // The next account is read at once, not after the 60 s rule of the old one.
        self.last_read.lock().unwrap().remove(&agent);
    }

    /// Whether a read should happen now: the last one is 60 s old or more, or `force`.
    pub fn due(&self, agent: AgentKind, now: i64, force: bool) -> bool {
        force || self.last_read.lock().unwrap().get(&agent).is_none_or(|&t| now - t >= MIN_READ_GAP_SECS)
    }

    pub fn note_read(&self, agent: AgentKind, now: i64) {
        self.last_read.lock().unwrap().insert(agent, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_started_before_a_clear_is_not_stored() {
        let d = tempfile::tempdir().unwrap();
        let store = QuotaStore::new(d.path().to_path_buf());
        let g0 = store.generation(AgentKind::Codex);
        store.clear(AgentKind::Codex);
        let mut q = QuotaState::empty(AgentKind::Codex);
        q.plan = Some("old".into());
        assert!(!store.put_if_current(g0, q.clone()));
        assert!(store.raw(AgentKind::Codex).is_none());
        assert!(store.put_if_current(store.generation(AgentKind::Codex), q));
        assert!(store.raw(AgentKind::Codex).is_some());
    }
    use crate::config::AgentKind;
    use serde_json::json;

    fn snap(id: &str, name: Option<&str>, p: (u32, u64, i64), s: Option<(u32, u64, i64)>) -> serde_json::Value {
        let w = |t: (u32, u64, i64)| json!({"usedPercent": t.0, "windowDurationMins": t.1, "resetsAt": t.2});
        json!({"limitId": id, "limitName": name, "primary": w(p), "secondary": s.map(w),
               "planType": "plus", "rateLimitReachedType": null, "spendControlReached": false})
    }

    fn read(by: serde_json::Value, top: serde_json::Value, allowed: Option<bool>) -> serde_json::Value {
        let mut v = json!({"rateLimits": top, "rateLimitsByLimitId": by});
        if let Some(a) = allowed {
            v["ordinaryUsageAllowed"] = json!(a);
        }
        v
    }

    fn codex_state() -> QuotaState {
        let main = snap("codex", None, (40, 300, 5000), Some((10, 10080, 90000)));
        let other = snap("codex_x", Some("Spark"), (5, 300, 6000), None);
        from_codex(&read(json!({"codex": main, "codex_x": other}), main.clone(), Some(true)), 100)
    }

    #[test]
    fn codex_prefers_bucket_map_over_duplicate_snapshot() {
        let main = snap("codex", None, (40, 300, 5000), Some((10, 10080, 90000)));
        let s = from_codex(&read(json!({"codex": main}), main.clone(), Some(true)), 100);
        assert_eq!(s.windows.len(), 2, "the top-level copy is not counted again");
        assert_eq!(s.windows[0].id, "codex.primary");
        assert_eq!(s.windows[0].kind, WindowKind::FiveHour);
        assert_eq!(s.windows[0].used_percent, Some(40));
        assert_eq!(s.windows[0].resets_at, Some(5000));
        assert_eq!(s.windows[1].kind, WindowKind::SevenDay);
        assert_eq!(s.windows[0].bucket_name, None, "one bucket: no name");
        assert_eq!(s.plan.as_deref(), Some("plus"));
        assert_eq!((s.agent, s.source, s.fetched_at), (AgentKind::Codex, QuotaSource::Live, 100));
        // Several buckets: named, and an odd duration is `duration`.
        let two = codex_state();
        assert_eq!(two.windows.len(), 3);
        assert_eq!(two.windows[2].bucket_name.as_deref(), Some("Spark"));
        // Map empty or missing: the top-level snapshot is used.
        let s = from_codex(&read(json!({}), snap("codex", None, (7, 45, 9), None), None), 1);
        assert_eq!(s.windows.len(), 1);
        assert_eq!((s.windows[0].kind, s.windows[0].window_mins), (WindowKind::Duration, Some(45)));
        let s = from_codex(&json!({"rateLimits": snap("codex", None, (7, 300, 9), None), "rateLimitsByLimitId": null}), 1);
        assert_eq!(s.windows.len(), 1);
    }

    #[test]
    fn codex_exhausted_from_reached_type() {
        let mut m = snap("codex", None, (50, 300, 5000), None);
        m["rateLimitReachedType"] = json!("rate_limit_reached");
        let s = from_codex(&read(json!({"codex": m.clone()}), m, Some(true)), 1);
        assert!(s.exhausted);
    }

    #[test]
    fn codex_exhausted_from_spend_control() {
        let mut m = snap("codex", None, (50, 300, 5000), None);
        m["spendControlReached"] = json!(true);
        let s = from_codex(&read(json!({"codex": m.clone()}), m, Some(true)), 1);
        assert!(s.exhausted);
    }

    #[test]
    fn codex_exhausted_from_ordinary_usage_false_not_from_percent() {
        let m = snap("codex", None, (100, 300, 5000), None);
        let s = from_codex(&read(json!({"codex": m.clone()}), m.clone(), Some(true)), 1);
        assert!(!s.exhausted, "100% alone is not exhausted");
        assert!(s.effective(1).warning, "but it is a warning");
        let s = from_codex(&read(json!({"codex": m.clone()}), m, Some(false)), 1);
        assert!(s.exhausted);
    }

    #[test]
    fn codex_sparse_push_replaces_only_its_bucket() {
        let prev = codex_state();
        let push = json!({"rateLimits": {"limitId": "codex", "primary": {"usedPercent": 55, "windowDurationMins": 300, "resetsAt": 7000},
                                           "secondary": null, "planType": null, "limitName": null}});
        let s = merge_codex_push(&prev, &push, 200).unwrap();
        assert_eq!(s.windows.len(), 3);
        let by = |id: &str| s.windows.iter().find(|w| w.id == id).unwrap().clone();
        assert_eq!(by("codex.primary").used_percent, Some(55));
        assert_eq!(by("codex.primary").resets_at, Some(7000));
        assert_eq!(by("codex.secondary").used_percent, Some(10), "null does not erase");
        assert_eq!(by("codex_x.primary").used_percent, Some(5), "other bucket kept");
        assert_eq!(by("codex_x.primary").bucket_name.as_deref(), Some("Spark"));
        assert_eq!(s.plan.as_deref(), Some("plus"));
        assert_eq!(s.fetched_at, 200);
        // An exhausted flag from the full read stays.
        let mut e = prev.clone();
        e.exhausted = true;
        assert!(merge_codex_push(&e, &push, 200).unwrap().exhausted);
        // A null field inside a window does not erase either.
        let push = json!({"rateLimits": {"limitId": "codex", "primary": {"usedPercent": null, "windowDurationMins": 300, "resetsAt": null}}});
        let s = merge_codex_push(&prev, &push, 3).unwrap();
        assert_eq!(s.windows[0].used_percent, Some(40));
        assert_eq!(s.windows[0].resets_at, Some(5000));
    }

    #[test]
    fn codex_sparse_push_unknown_bucket_asks_reread() {
        let prev = codex_state();
        let push = json!({"rateLimits": {"limitId": "brand_new", "primary": {"usedPercent": 1, "windowDurationMins": 300, "resetsAt": 1}}});
        assert!(merge_codex_push(&prev, &push, 1).is_none());
        assert!(merge_codex_push(&prev, &json!({"rateLimits": {"primary": null}}), 1).is_none(), "no limitId");
        assert!(merge_codex_push(&QuotaState::empty(AgentKind::Codex), &json!({"rateLimits": {"limitId": "codex"}}), 1).is_none());
    }

    fn ev(kind: Option<&str>, status: &str, util: Option<f64>, resets: i64) -> serde_json::Value {
        let mut v = json!({"status": status, "resetsAt": resets, "isUsingOverage": false});
        if let Some(k) = kind {
            v["rateLimitType"] = json!(k);
        }
        if let Some(u) = util {
            v["utilization"] = json!(u);
        }
        v
    }

    #[test]
    fn claude_event_merges_by_rate_limit_type() {
        let a = apply_claude(None, &ev(Some("five_hour"), "allowed", Some(0.42), 1000), 10);
        let b = apply_claude(Some(a), &ev(Some("seven_day"), "allowed_warning", Some(0.8), 2000), 20);
        assert_eq!(b.windows.len(), 2);
        assert_eq!((b.windows[0].kind, b.windows[0].used_percent, b.windows[0].status), (WindowKind::FiveHour, Some(42), WindowStatus::Ok));
        assert_eq!((b.windows[1].kind, b.windows[1].used_percent, b.windows[1].status), (WindowKind::SevenDay, Some(80), WindowStatus::Warning));
        assert_eq!((b.windows[1].resets_at, b.fetched_at, b.source, b.agent), (Some(2000), 20, QuotaSource::Live, AgentKind::Claude));
        // The same type again replaces its window.
        let c = apply_claude(Some(b), &ev(Some("five_hour"), "rejected", Some(1.0), 1500), 30);
        assert_eq!(c.windows.len(), 2);
        assert_eq!((c.windows[0].status, c.windows[0].resets_at), (WindowStatus::Rejected, Some(1500)));
        assert!(c.exhausted && c.warning);
        // Each known type maps to its kind.
        for (t, k) in [("seven_day_opus", WindowKind::SevenDayOpus), ("seven_day_sonnet", WindowKind::SevenDaySonnet), ("overage", WindowKind::Overage)] {
            assert_eq!(apply_claude(None, &ev(Some(t), "allowed", Some(0.1), 1), 1).windows[0].kind, k);
        }
    }

    #[test]
    fn claude_event_without_utilization_is_unknown() {
        let s = apply_claude(None, &ev(Some("five_hour"), "allowed_warning", None, 1000), 1);
        assert_eq!(s.windows[0].used_percent, None, "missing is not 0%");
        assert!(s.effective(1).warning, "the CLI's own warning counts");
        let s = apply_claude(None, &json!({}), 1);
        assert_eq!(s.windows.len(), 1);
        assert_eq!(s.windows[0].used_percent, None);
        let s = apply_claude(None, &json!({"utilization": "lots", "resetsAt": "soon", "status": 5}), 1);
        assert_eq!((s.windows[0].used_percent, s.windows[0].resets_at, s.windows[0].status), (None, None, WindowStatus::Ok));
    }

    #[test]
    fn unknown_rate_limit_type_becomes_other() {
        let s = apply_claude(None, &ev(Some("weekly_mystery"), "allowed", Some(0.3), 1), 1);
        assert_eq!((s.windows[0].kind, s.windows[0].window_mins), (WindowKind::Duration, None));
        let t = apply_claude(Some(s), &ev(None, "allowed", Some(0.3), 1), 1);
        assert_eq!(t.windows.len(), 2, "a missing type is its own window");
        assert_ne!(t.windows[0].id, t.windows[1].id);
    }

    #[test]
    fn utilization_over_one_is_100() {
        let s = apply_claude(None, &ev(Some("five_hour"), "allowed", Some(1.7), 1), 1);
        assert_eq!(s.windows[0].used_percent, Some(100));
        let s = apply_claude(None, &ev(Some("five_hour"), "allowed", Some(-0.2), 1), 1);
        assert_eq!(s.windows[0].used_percent, Some(0));
        let s = apply_claude(None, &ev(Some("five_hour"), "allowed", Some(0.555), 1), 1);
        assert_eq!(s.windows[0].used_percent, Some(56));
    }

    #[test]
    fn claude_exhausted_clears_after_reset() {
        let s = apply_claude(None, &ev(Some("five_hour"), "rejected", Some(1.0), 1000), 10);
        let e = s.effective(999);
        assert!(e.exhausted && !e.windows[0].expired);
        let e = s.effective(1001);
        assert!(!e.exhausted && !e.warning);
        assert!(e.windows[0].expired);
        // `resets_at == now` is already over.
        assert!(s.effective(1000).windows[0].expired);
        // The raw state is untouched.
        assert!(s.exhausted && !s.windows[0].expired);
        // A stored flag with every window expired does not stand; with one alive, it does.
        let mut c = codex_state();
        c.exhausted = true;
        assert!(c.effective(4000).exhausted);
        assert!(!c.effective(100_000).exhausted);
        // A flag with no windows at all stands.
        let mut n = QuotaState::empty(AgentKind::Codex);
        n.exhausted = true;
        assert!(n.effective(1).exhausted);
    }

    #[test]
    fn claude_exhausted_clears_when_five_hour_resets_but_seven_day_is_live() {
        let s = apply_claude(None, &ev(Some("five_hour"), "rejected", Some(1.0), 1000), 10);
        let s = apply_claude(Some(s), &ev(Some("seven_day"), "allowed", Some(0.3), 90_000), 11);
        assert!(s.exhausted);
        assert!(s.effective(999).exhausted);
        let e = s.effective(1001);
        assert!(!e.exhausted, "the 5 h window is over; the live 7 day window is fine");
        assert!(e.windows[0].expired && !e.windows[1].expired);
    }

    #[test]
    fn codex_flag_does_not_outlive_an_expired_window_but_a_full_live_window_stands() {
        // Account flag set, the 5 h window resets while the weekly one is live at 40%: stale flag.
        let mut c = codex_state();
        c.exhausted = true;
        assert!(c.effective(4000).exhausted);
        assert!(!c.effective(5500).exhausted, "a window reset since the read: the flag is stale");
        // A live window at 100% is exhausted whatever the flag says.
        let mut full = codex_state();
        full.exhausted = false;
        full.windows[1].used_percent = Some(100);
        assert!(full.effective(5500).exhausted);
        assert!(!full.effective(95_000).exhausted);
    }

    #[test]
    fn a_push_for_a_lone_bucket_adds_no_name_and_the_map_key_names_a_bucket_without_an_id() {
        let main = snap("codex", Some("Codex"), (40, 300, 5000), Some((10, 10080, 90000)));
        let lone = from_codex(&read(json!({"codex": main}), main.clone(), Some(true)), 100);
        assert!(lone.windows.iter().all(|w| w.bucket_name.is_none()));
        let push = json!({"rateLimits": snap("codex", Some("Codex"), (55, 300, 5000), None)});
        let s = merge_codex_push(&lone, &push, 200).unwrap();
        assert_eq!(s.windows[0].used_percent, Some(55));
        assert!(s.windows.iter().all(|w| w.bucket_name.is_none()), "{:?}", s.windows);
        // Several buckets: the name stays on a push.
        let two = codex_state();
        let s = merge_codex_push(&two, &json!({"rateLimits": snap("codex_x", Some("Spark 2"), (6, 300, 6000), None)}), 200).unwrap();
        assert_eq!(s.windows.iter().find(|w| w.id == "codex_x.primary").unwrap().bucket_name.as_deref(), Some("Spark 2"));
        // A bucket object without `limitId`: the map key is its id, and it stays mergeable.
        let mut anon = snap("x", Some("Spark"), (5, 300, 6000), None);
        anon.as_object_mut().unwrap().remove("limitId");
        let main2 = snap("codex", None, (40, 300, 5000), None);
        let s = from_codex(&read(json!({"codex": main2, "codex_x": anon}), main2.clone(), None), 100);
        assert!(s.windows.iter().any(|w| w.id == "codex_x.primary"), "{:?}", s.windows.iter().map(|w| &w.id).collect::<Vec<_>>());
    }

    #[test]
    fn expired_windows_do_not_count_as_warning() {
        let a = apply_claude(None, &ev(Some("five_hour"), "allowed_warning", Some(0.95), 1000), 1);
        assert!(a.effective(500).warning);
        assert!(!a.effective(1000).warning);
        let b = apply_claude(Some(a), &ev(Some("seven_day"), "allowed", Some(0.2), 9000), 1);
        assert!(!b.effective(2000).warning, "the live window is fine, the expired one is ignored");
        // 90% alone warns; 89% does not.
        let c = apply_claude(None, &ev(Some("five_hour"), "allowed", Some(0.9), 9000), 1);
        assert!(c.effective(5).warning);
        let d = apply_claude(None, &ev(Some("five_hour"), "allowed", Some(0.89), 9000), 1);
        assert!(!d.effective(5).warning);
    }

    #[test]
    fn store_roundtrip_is_atomic_and_corrupt_file_ignored() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("quota.json");
        std::fs::write(&p, "[oops").unwrap();
        let st = QuotaStore::new(d.path().to_path_buf());
        assert!(st.raw(AgentKind::Codex).is_none());
        st.put(codex_state());
        st.put(apply_claude(None, &ev(Some("five_hour"), "allowed", Some(0.5), 9999), 5));
        assert!(crate::config::temp_leftovers(&d.path().join("quota.json")).is_empty());
        let again = QuotaStore::new(d.path().to_path_buf());
        let c = again.raw(AgentKind::Codex).unwrap();
        assert_eq!(c.source, QuotaSource::Cache, "read from disk is a cache");
        assert_eq!(c.windows.len(), 3);
        assert_eq!(st.raw(AgentKind::Codex).unwrap().source, QuotaSource::Live);
        // `all` is in the order agy, codex, claude; a missing agent is empty, agy has no quota.
        let all = again.all(10);
        assert_eq!(all.iter().map(|s| s.agent).collect::<Vec<_>>(), [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude]);
        assert_eq!(all[0].source, QuotaSource::None);
        assert!(all[0].windows.is_empty());
        // `get` is already effective.
        assert!(again.get(AgentKind::Claude, 10_000).windows[0].expired);
        assert!(!again.get(AgentKind::Claude, 10).windows[0].expired);
        // agy never stores anything.
        let mut agy = QuotaState::empty(AgentKind::Agy);
        agy.windows = codex_state().windows;
        st.put(agy);
        assert!(st.get(AgentKind::Agy, 1).windows.is_empty());
    }

    #[test]
    fn store_write_failure_keeps_memory() {
        let d = tempfile::tempdir().unwrap();
        let blocker = d.path().join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        let st = QuotaStore::new(blocker.join("inside"));
        st.put(codex_state());
        assert_eq!(st.get(AgentKind::Codex, 1).windows.len(), 3);
    }

    #[test]
    fn clear_removes_agent_from_memory_and_file() {
        let d = tempfile::tempdir().unwrap();
        let st = QuotaStore::new(d.path().to_path_buf());
        st.put(codex_state());
        st.put(apply_claude(None, &ev(Some("five_hour"), "allowed", Some(0.5), 9999), 5));
        st.clear(AgentKind::Codex);
        assert!(st.raw(AgentKind::Codex).is_none());
        assert!(st.get(AgentKind::Codex, 1).windows.is_empty());
        let again = QuotaStore::new(d.path().to_path_buf());
        assert!(again.raw(AgentKind::Codex).is_none());
        assert!(again.raw(AgentKind::Claude).is_some(), "the other agent stays");
    }

    #[test]
    fn due_respects_60_seconds_unless_force() {
        let st = QuotaStore::new(tempfile::tempdir().unwrap().path().to_path_buf());
        assert!(st.due(AgentKind::Codex, 1000, false), "never read");
        st.note_read(AgentKind::Codex, 1000);
        assert!(!st.due(AgentKind::Codex, 1059, false));
        assert!(st.due(AgentKind::Codex, 1060, false));
        assert!(st.due(AgentKind::Codex, 1001, true));
        assert!(st.due(AgentKind::Claude, 1001, false), "per agent");
    }

    #[test]
    fn no_personal_fields_are_serialized() {
        let all = [codex_state(), apply_claude(None, &json!({"status":"allowed","email":"a@b.c","org":"x","account":"y","authUrl":"https://z","rateLimitType":"five_hour"}), 1)];
        for s in all {
            let j = serde_json::to_string(&s).unwrap();
            for bad in ["email", "org", "account", "authUrl", "a@b.c"] {
                assert!(!j.contains(bad), "{bad} in {j}");
            }
        }
        let j = serde_json::to_value(codex_state()).unwrap();
        assert_eq!(j["source"], "live");
        assert_eq!(j["windows"][0]["kind"], "five_hour");
        assert_eq!(j["windows"][0]["status"], "ok");
    }
}
