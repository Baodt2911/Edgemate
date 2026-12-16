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
    /// This CLI cannot say (an agy older than `usage`): the dock says so instead of "no figures yet".
    Unsupported,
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
        let counts = counted(&s);
        let live = || s.windows.iter().filter(|w| !w.expired && counts(w));
        let any_expired = s.windows.iter().any(|w| w.expired && counts(w));
        let full = |w: &&QuotaWindow| w.status == WindowStatus::Rejected || w.used_percent.is_some_and(|p| p >= 100);
        let exhausted = live().any(|w| full(&w)) || (self.exhausted && !any_expired);
        let warning = live().any(|w| w.status == WindowStatus::Warning || w.used_percent.is_some_and(|p| p >= WARN_PERCENT));
        s.exhausted = exhausted;
        s.warning = warning;
        s
    }
}

fn is_gemini(w: &QuotaWindow) -> bool {
    w.id.to_ascii_lowercase().starts_with("gemini") || w.bucket_name.as_deref().is_some_and(|n| n.to_ascii_lowercase().starts_with("gemini"))
}

/// Which windows colour the ring and decide `warning`/`exhausted` (a test per window, never by id:
/// two groups may reuse one). agy reports a group per model family (Gemini; Claude and GPT): when a
/// Gemini group is there, only it counts, so a full group of models the user may never pick does
/// not mark agy as out of quota (the popover lists them all). `src/lib/quota.ts` has the same rule.
pub fn counted(s: &QuotaState) -> impl Fn(&QuotaWindow) -> bool + use<> {
    let only_gemini = s.agent == AgentKind::Agy && s.windows.iter().any(is_gemini);
    move |w| !only_gemini || is_gemini(w)
}

/// What `agy usage --output-format json` printed.
#[derive(Debug, PartialEq)]
pub enum AgyUsage {
    Windows(Vec<QuotaWindow>),
    /// It answered as a model turn (an agy that takes `usage` for a prompt): never ask it again.
    ModelTurn,
    /// agy says it is not signed in: no account, no quota.
    SignedOut,
    Unreadable,
}

/// Unix seconds of an RFC 3339 time (`2026-12-23T10:44:10Z`, fractions and offsets allowed).
pub fn rfc3339_secs(t: &str) -> Option<i64> {
    let b = t.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut rest = &t[19..];
    if let Some(r) = rest.strip_prefix('.') {
        let n = r.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return None;
        }
        rest = &r[n..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (oh, om) = (rest.get(1..3)?.parse::<i64>().ok()?, rest.get(4..6)?.parse::<i64>().ok()?);
            if rest.len() != 6 || rest.as_bytes()[3] != b':' {
                return None;
            }
            sign * (oh * 3600 + om * 60)
        }
    };
    // Days from 1970-01-01 (Howard Hinnant's days_from_civil).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + se - offset)
}

fn agy_window(group: &str, b: &Value) -> Option<QuotaWindow> {
    if b.get("disabled").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let id = b.get("id").and_then(Value::as_str).filter(|s| !s.is_empty())?;
    let left = b.get("remaining_fraction").and_then(Value::as_f64).filter(|f| f.is_finite())?;
    let (kind, mins) = match b.get("window").and_then(Value::as_str) {
        Some("5h") => (WindowKind::FiveHour, Some(300)),
        Some("weekly") => (WindowKind::SevenDay, Some(10080)),
        _ => (WindowKind::Duration, None),
    };
    Some(QuotaWindow {
        id: id.to_string(),
        kind,
        window_mins: mins,
        bucket_name: Some(group.to_string()),
        // 100% only when nothing is left: a small balance (0.4%) is not "out of quota".
        used_percent: Some(if left > 0.0 { ((1.0 - left) * 100.0).round().clamp(0.0, 99.0) } else { 100.0 } as u32),
        resets_at: b.get("reset_time").and_then(Value::as_str).and_then(rfc3339_secs),
        status: WindowStatus::Ok,
        expired: false,
    })
}

/// A JSON object that is a model's answer, not the `usage` command's (it spent quota).
fn is_model_turn(v: &Value) -> bool {
    v.get("num_turns").and_then(Value::as_u64).is_some_and(|n| n > 0)
        || v.get("conversation_id").and_then(Value::as_str).is_some_and(|c| !c.is_empty())
        || v.get("denied_actions").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
}

/// Every JSON object in `out`, whatever surrounds it (update notices, `AGY_ERROR:` prefixes,
/// pretty-printing): each `{` that starts a complete value is read, then the scan goes on after it.
fn json_objects(out: &str) -> Vec<Value> {
    let mut found = Vec::new();
    let mut i = 0;
    while let Some(off) = out[i..].find('{') {
        let start = i + off;
        let mut it = serde_json::Deserializer::from_str(&out[start..]).into_iter::<Value>();
        match it.next() {
            Some(Ok(v)) => {
                found.push(v);
                i = start + it.byte_offset().max(1);
            }
            _ => i = start + 1,
        }
    }
    found
}

const SIGNED_OUT: [&str; 8] = ["not logged in", "not signed in", "not authenticated", "unauthenticated", "run agy login", "please sign in", "please log in", "authentication required"];

/// Read what `agy usage --output-format json` printed. Any sign of a model turn anywhere in it
/// wins over a usage answer (it spent quota: agy is not asked again); each group's buckets become
/// windows named after the group.
pub fn parse_agy_usage(out: &str) -> AgyUsage {
    let objects = json_objects(out);
    if objects.iter().any(is_model_turn) {
        return AgyUsage::ModelTurn;
    }
    for v in &objects {
        let cmd = v.get("command");
        let usage = v.get("status").and_then(Value::as_str) == Some("SUCCESS") && cmd.and_then(|c| c.get("name")).and_then(Value::as_str) == Some("usage");
        if let (true, Some(groups)) = (usage, cmd.and_then(|c| c.get("data")).and_then(|d| d.get("groups")).and_then(Value::as_array)) {
            let mut windows = Vec::new();
            for g in groups {
                let (Some(name), Some(buckets)) = (g.get("name").and_then(Value::as_str), g.get("buckets").and_then(Value::as_array)) else { continue };
                windows.extend(buckets.iter().filter_map(|b| agy_window(name, b)));
            }
            // Groups that all failed to read are not "no quota".
            if !groups.is_empty() && windows.is_empty() {
                return AgyUsage::Unreadable;
            }
            return AgyUsage::Windows(windows);
        }
    }
    let lower = out.to_ascii_lowercase();
    if SIGNED_OUT.iter().any(|p| lower.contains(p)) {
        return AgyUsage::SignedOut;
    }
    AgyUsage::Unreadable
}

/// agy's quota as read now.
pub fn from_agy(windows: Vec<QuotaWindow>, now: i64) -> QuotaState {
    QuotaState { agent: AgentKind::Agy, windows, exhausted: false, warning: false, plan: None, fetched_at: now, source: QuotaSource::Live }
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
    let status_of = |v: Option<&Value>| match v.and_then(Value::as_str) {
        Some("allowed_warning") => WindowStatus::Warning,
        Some("rejected") => WindowStatus::Rejected,
        _ => WindowStatus::Ok,
    };
    let window = |ty: Option<&str>, v: &Value| {
        let (kind, mins) = match ty {
            Some("five_hour") => (WindowKind::FiveHour, Some(300)),
            Some("seven_day") => (WindowKind::SevenDay, Some(10080)),
            Some("seven_day_opus") => (WindowKind::SevenDayOpus, Some(10080)),
            Some("seven_day_sonnet") => (WindowKind::SevenDaySonnet, Some(10080)),
            Some("overage") => (WindowKind::Overage, None),
            _ => (WindowKind::Duration, None),
        };
        QuotaWindow {
            id: ty.unwrap_or("other").to_string(),
            kind,
            window_mins: mins,
            bucket_name: None,
            used_percent: v.get("utilization").and_then(Value::as_f64).map(|u| (u.clamp(0.0, 1.0) * 100.0).round() as u32),
            resets_at: secs(v.get("resetsAt")),
            status: status_of(v.get("status")),
            expired: false,
        }
    };
    // Claude Code 2.1+ sends every window with its use in `unifiedWindows`; the top level is the
    // one window the event is about, often without a percentage.
    let mut fresh: Vec<QuotaWindow> = info
        .get("unifiedWindows")
        .and_then(Value::as_object)
        .map(|m| m.iter().filter(|(_, v)| v.is_object()).map(|(k, v)| window(Some(k.as_str()), v)).collect())
        .unwrap_or_default();
    let ty = info.get("rateLimitType").and_then(Value::as_str);
    let top = window(ty, info);
    let severity = |st: WindowStatus| match st {
        WindowStatus::Ok => 0,
        WindowStatus::Warning => 1,
        WindowStatus::Rejected => 2,
    };
    match fresh.iter().position(|w| Some(w.id.as_str()) == ty) {
        // The same window said twice: each fills what the other lacks; the graver status stands
        // (a rejection may only be said at the top level, or only in the list).
        Some(i) => {
            let w = &mut fresh[i];
            w.resets_at = w.resets_at.or(top.resets_at);
            w.used_percent = w.used_percent.or(top.used_percent);
            if severity(top.status) > severity(w.status) {
                w.status = top.status;
            }
        }
        // The top level is a window of its own only when it names one (or nothing else came).
        None if ty.is_some() || fresh.is_empty() => fresh.push(top),
        None => {}
    }
    for w in fresh {
        match s.windows.iter_mut().find(|o| o.id == w.id) {
            // A window the event names without a percentage keeps the one known for the same period.
            Some(old) => {
                let same_period = w.resets_at.is_some() && w.resets_at == old.resets_at;
                let used = w.used_percent.or(old.used_percent.filter(|_| same_period));
                *old = QuotaWindow { used_percent: used, ..w };
            }
            None => s.windows.push(w),
        }
    }
    s.agent = AgentKind::Claude;
    s.source = QuotaSource::Live;
    s.fetched_at = now;
    s.exhausted = s.windows.iter().any(|w| w.status == WindowStatus::Rejected);
    s.warning = s.effective(now).warning;
    s
}

/// The last quota state of each agent, kept in memory and in `quota.json` (Rust-only file: written
/// atomically, a failed write keeps memory, a corrupt file is ignored).
pub struct QuotaStore {
    path: PathBuf,
    map: Mutex<HashMap<AgentKind, QuotaState>>,
    /// Agents whose CLI cannot report quota (an old agy); `get` says so while nothing is stored.
    unsupported: Mutex<std::collections::HashSet<AgentKind>>,
    /// agy answered a usage read as a model turn: it is not asked again until the next start.
    agy_turned: std::sync::atomic::AtomicBool,
    /// Agents whose read runs now: a second trigger (timer, popover, turn end) joins nothing new.
    reading: Mutex<std::collections::HashSet<AgentKind>>,
    /// No read without `force` before this time (after an answer that may not have been free).
    paused_until: Mutex<HashMap<AgentKind, i64>>,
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
            .map(|mut s| {
                s.source = QuotaSource::Cache;
                for w in &mut s.windows {
                    w.expired = false;
                }
                (s.agent, s)
            })
            .collect();
        Self { path, map: Mutex::new(map), unsupported: Mutex::default(), agy_turned: Default::default(), reading: Mutex::default(), paused_until: Mutex::default(), last_read: Mutex::default(), generation: Mutex::default() }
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
    /// A CLI that cannot report says so even with old numbers on disk (they may be from before a
    /// downgrade and would keep an exhausted ring for good).
    pub fn get(&self, agent: AgentKind, now: i64) -> QuotaState {
        if self.is_unsupported(agent) {
            let mut s = QuotaState::empty(agent);
            s.source = QuotaSource::Unsupported;
            return s;
        }
        self.raw(agent).map_or_else(|| QuotaState::empty(agent), |s| s.effective(now))
    }

    /// Start a read of `agent` if none runs and one is due (60 s since the last, or `force`; a pause
    /// holds without `force`): taken under one lock, so two triggers never both run. The ticket's
    /// generation guards the store (`put_if_current`); dropping it ends the read.
    pub fn begin_read(&self, agent: AgentKind, now: i64, force: bool) -> Option<ReadTicket<'_>> {
        let mut reading = self.reading.lock().unwrap();
        if reading.contains(&agent) || (!force && self.paused_until.lock().unwrap().get(&agent).is_some_and(|&t| now < t)) || !self.due(agent, now, force) {
            return None;
        }
        reading.insert(agent);
        self.note_read(agent, now);
        Some(ReadTicket { store: self, agent, generation: self.generation(agent) })
    }

    /// No read of `agent` without `force` until `until`.
    pub fn pause(&self, agent: AgentKind, until: i64) {
        self.paused_until.lock().unwrap().insert(agent, until);
    }

    pub fn is_unsupported(&self, agent: AgentKind) -> bool {
        self.unsupported.lock().unwrap().contains(&agent)
    }

    /// Mark (or clear) that `agent`'s CLI cannot report quota; true when this changed it.
    pub fn set_unsupported(&self, agent: AgentKind, on: bool) -> bool {
        let mut u = self.unsupported.lock().unwrap();
        if on { u.insert(agent) } else { u.remove(&agent) }
    }

    /// agy answered a usage read as a model turn (it took `usage` for a prompt and spent quota).
    pub fn agy_turned(&self) -> bool {
        self.agy_turned.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn mark_agy_turned(&self) {
        self.agy_turned.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Agy, Codex, Claude, in that order.
    pub fn all(&self, now: i64) -> Vec<QuotaState> {
        [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude].into_iter().map(|a| self.get(a, now)).collect()
    }

    pub fn put(&self, state: QuotaState) {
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
        if self.generation(state.agent) != generation {
            return false;
        }
        m.insert(state.agent, state);
        self.save(&m);
        true
    }

    /// Forget the numbers of an agent that is signed out (the CLI says so; Edgemate did not sign it
    /// out). Returns the state to show when something was dropped.
    pub fn forget_signed_out(&self, agent: AgentKind, now: i64) -> Option<QuotaState> {
        self.raw(agent)?;
        self.clear(agent);
        Some(self.get(agent, now))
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

/// A read in progress (see `QuotaStore::begin_read`).
pub struct ReadTicket<'a> {
    store: &'a QuotaStore,
    agent: AgentKind,
    pub generation: u64,
}

impl Drop for ReadTicket<'_> {
    fn drop(&mut self) {
        self.store.reading.lock().unwrap().remove(&self.agent);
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
    fn claude_unified_windows_give_every_window_its_percentage() {
        // A real rate_limit_event from Claude Code 2.1.348: the top level has no utilization.
        let e = serde_json::json!({"status":"allowed","resetsAt":1797456600,"rateLimitType":"five_hour","overageStatus":"rejected","isUsingOverage":false,
            "unifiedWindows":{"five_hour":{"utilization":0.11,"resetsAt":1797456600,"status":"allowed"},"seven_day":{"utilization":0.52,"resetsAt":1797465600,"status":"allowed"}},
            "usageScopes":{"others":{"264d05e766ec":{"utilization":0,"resets_at":1797465600,"at_limit":false}}}});
        let s = apply_claude(None, &e, 10);
        let got: Vec<_> = s.windows.iter().map(|w| (w.id.as_str(), w.kind, w.used_percent, w.resets_at, w.window_mins)).collect();
        assert_eq!(got, [("five_hour", WindowKind::FiveHour, Some(11), Some(1797456600), Some(300)), ("seven_day", WindowKind::SevenDay, Some(52), Some(1797465600), Some(10080))]);
        assert!(!s.exhausted && !s.warning);
        // A later event about one window without numbers keeps the percentage of that period.
        let bare = serde_json::json!({"status":"allowed","resetsAt":1797456600,"rateLimitType":"five_hour"});
        let s2 = apply_claude(Some(s.clone()), &bare, 20);
        assert_eq!(s2.windows[0].used_percent, Some(11));
        // ...but not across a new period.
        let next = serde_json::json!({"status":"allowed","resetsAt":1797474600,"rateLimitType":"five_hour"});
        assert_eq!(apply_claude(Some(s), &next, 30).windows[0].used_percent, None);
        // A rejection said only at the top level marks the unified window.
        let rej = serde_json::json!({"status":"rejected","resetsAt":1797456600,"rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":1.0,"resetsAt":1797456600,"status":"allowed"}}});
        let s3 = apply_claude(None, &rej, 40);
        assert_eq!(s3.windows[0].status, WindowStatus::Rejected);
        assert!(s3.exhausted);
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
        // agy is stored like the others now that it reports quota.
        st.put(from_agy(vec![agy_w("gemini-5h", "Gemini Models", WindowKind::FiveHour, 40, Some(9999))], 1));
        assert_eq!(QuotaStore::new(d.path().to_path_buf()).raw(AgentKind::Agy).unwrap().windows.len(), 1);
    }

    fn agy_w(id: &str, group: &str, kind: WindowKind, used: u32, resets: Option<i64>) -> QuotaWindow {
        QuotaWindow { id: id.into(), kind, window_mins: Some(if kind == WindowKind::FiveHour { 300 } else { 10080 }), bucket_name: Some(group.into()), used_percent: Some(used), resets_at: resets, status: WindowStatus::Ok, expired: false }
    }

    /// What agy 1.5.31 printed for `agy usage --output-format json` (one line).
    const AGY_USAGE: &str = r#"{"conversation_id":"","status":"SUCCESS","response":"Gemini Models\tWeekly Limit Remaining\t95%\t2026-12-23T10:44:10Z\n","duration_seconds":0,"num_turns":0,"usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":0},"command":{"name":"usage","data":{"description":"Within each group, models share a weekly limit and a 5-hour limit.","groups":[{"name":"Gemini Models","description":"Models within this group: Gemini 4 Neon","buckets":[{"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.9506242871284485,"reset_time":"2026-12-23T10:44:10Z"},{"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":0.9278140664100647,"reset_time":"2026-12-16T22:08:09Z"}]},{"name":"Claude and GPT models","description":"Models within this group: Claude Opus 5.5","buckets":[{"id":"3p-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":1},{"id":"3p-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":1},{"id":"3p-off","window":"5h","remaining_fraction":0.1,"disabled":true}]}]}}}"#;

    #[test]
    fn agy_usage_becomes_windows_named_after_their_group() {
        let AgyUsage::Windows(w) = parse_agy_usage(AGY_USAGE) else { panic!("not read") };
        assert_eq!(w.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["gemini-weekly", "gemini-5h", "3p-weekly", "3p-5h"], "a disabled bucket is left out");
        assert_eq!((w[0].kind, w[0].window_mins, w[0].used_percent, w[0].bucket_name.as_deref()), (WindowKind::SevenDay, Some(10080), Some(5), Some("Gemini Models")));
        assert_eq!((w[1].kind, w[1].used_percent, w[1].resets_at), (WindowKind::FiveHour, Some(7), Some(1_797_458_889)));
        assert_eq!((w[2].used_percent, w[2].resets_at, w[2].bucket_name.as_deref()), (Some(0), None, Some("Claude and GPT models")));
        // Pretty-printed output and noise lines around it read the same.
        let pretty = serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(AGY_USAGE).unwrap()).unwrap();
        assert_eq!(parse_agy_usage(&pretty), parse_agy_usage(AGY_USAGE));
        assert_eq!(parse_agy_usage(&format!("Checking for updates...\n{AGY_USAGE}\n")), parse_agy_usage(AGY_USAGE));
    }

    #[test]
    fn an_agy_answer_that_is_a_model_turn_is_told_apart_and_garbage_is_unreadable() {
        let turn = r#"{"conversation_id":"abc","status":"SUCCESS","response":"Here is your usage...","num_turns":1}"#;
        assert_eq!(parse_agy_usage(turn), AgyUsage::ModelTurn);
        assert_eq!(parse_agy_usage(r#"{"status":"SUCCESS","num_turns":0,"denied_actions":["x"]}"#), AgyUsage::ModelTurn);
        assert_eq!(parse_agy_usage("not json"), AgyUsage::Unreadable);
        assert_eq!(parse_agy_usage(r#"{"status":"ERROR","error":"not logged in"}"#), AgyUsage::SignedOut);
        assert_eq!(parse_agy_usage(r#"{"status":"ERROR","error":"server busy"}"#), AgyUsage::Unreadable);
        // Groups that are all unreadable are not "no quota"; no groups at all is.
        assert_eq!(parse_agy_usage(r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"G","buckets":[{"id":"x"}]}]}}}"#), AgyUsage::Unreadable);
        assert_eq!(parse_agy_usage(r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[]}}}"#), AgyUsage::Windows(vec![]));
    }

    #[test]
    fn a_turn_anywhere_wins_over_a_usage_answer_in_either_order_and_amid_noise() {
        let turn = r#"{"status":"SUCCESS","num_turns":1,"conversation_id":"c"}"#;
        assert_eq!(parse_agy_usage(&format!("{AGY_USAGE}\n{turn}")), AgyUsage::ModelTurn);
        assert_eq!(parse_agy_usage(&format!("{turn}\n{AGY_USAGE}")), AgyUsage::ModelTurn);
        // The usage envelope itself saying a turn ran.
        assert_eq!(parse_agy_usage(&AGY_USAGE.replace(r#""num_turns":0"#, r#""num_turns":2"#)), AgyUsage::ModelTurn);
        // A diagnostic prefix and a pretty-printed model answer after it.
        let pretty = serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(turn).unwrap()).unwrap();
        assert_eq!(parse_agy_usage(&format!("AGY_ERROR: {{\"code\":\"x\"}}\n{pretty}")), AgyUsage::ModelTurn);
        let usage_pretty = serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(AGY_USAGE).unwrap()).unwrap();
        assert!(matches!(parse_agy_usage(&format!("AGY_WARN: {{\"note\":1}}\n{usage_pretty}")), AgyUsage::Windows(_)));
    }

    #[test]
    fn a_small_balance_left_is_not_out_of_quota() {
        let b = |f: f64| agy_window("Gemini Models", &serde_json::json!({"id":"g","window":"5h","remaining_fraction":f})).unwrap().used_percent;
        assert_eq!((b(0.004), b(0.0), b(1.0), b(0.5)), (Some(99), Some(100), Some(0), Some(50)));
        assert!(!from_agy(vec![agy_window("Gemini Models", &serde_json::json!({"id":"g","window":"5h","remaining_fraction":0.004})).unwrap()], 1).effective(2).exhausted);
    }

    #[test]
    fn claude_top_level_and_list_fill_each_other_and_the_graver_status_stands() {
        // The top level has the reset and the rejection; the list only the use.
        let e = serde_json::json!({"status":"rejected","resetsAt":5000,"rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":1.0}}});
        let s = apply_claude(None, &e, 1);
        assert_eq!((s.windows[0].status, s.windows[0].resets_at, s.windows[0].used_percent), (WindowStatus::Rejected, Some(5000), Some(100)));
        assert!(!s.effective(6000).exhausted, "the rejection ends with its reset");
        // An allowed top level does not hide a rejection in the list.
        let e = serde_json::json!({"status":"allowed","resetsAt":5000,"rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":1.0,"resetsAt":5000,"status":"rejected"}}});
        assert_eq!(apply_claude(None, &e, 1).windows[0].status, WindowStatus::Rejected);
        // No type named at the top level: no extra "other" row next to the list.
        let e = serde_json::json!({"status":"allowed","unifiedWindows":{"five_hour":{"utilization":0.2,"resetsAt":5000}}});
        assert_eq!(apply_claude(None, &e, 1).windows.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["five_hour"]);
        // A percentage is kept only for the same known period.
        let mut s = apply_claude(None, &serde_json::json!({"status":"allowed","rateLimitType":"five_hour","utilization":0.4}), 1);
        s = apply_claude(Some(s), &serde_json::json!({"status":"allowed","rateLimitType":"five_hour"}), 2);
        assert_eq!(s.windows[0].used_percent, None, "no reset time on either: not known to be the same period");
    }

    #[test]
    fn groups_that_reuse_an_id_still_count_by_group() {
        let q = from_agy(vec![agy_w("weekly", "Gemini Models", WindowKind::SevenDay, 10, None), agy_w("weekly", "Claude and GPT models", WindowKind::SevenDay, 100, None)], 1);
        assert!(!q.effective(2).exhausted);
    }

    #[test]
    fn cannot_report_wins_over_numbers_on_disk_and_reads_never_overlap() {
        let d = tempfile::tempdir().unwrap();
        let st = QuotaStore::new(d.path().to_path_buf());
        st.put(from_agy(vec![agy_w("gemini-5h", "Gemini Models", WindowKind::FiveHour, 100, None)], 1));
        st.set_unsupported(AgentKind::Agy, true);
        let q = st.get(AgentKind::Agy, 2);
        assert!(q.windows.is_empty() && !q.exhausted && q.source == QuotaSource::Unsupported);
        let t = st.begin_read(AgentKind::Codex, 100, true).unwrap();
        assert!(st.begin_read(AgentKind::Codex, 100, true).is_none(), "one at a time");
        drop(t);
        assert!(st.begin_read(AgentKind::Codex, 110, false).is_none(), "the 60 s rule");
        st.pause(AgentKind::Codex, 1000);
        assert!(st.begin_read(AgentKind::Codex, 500, false).is_none(), "paused");
        assert!(st.begin_read(AgentKind::Codex, 500, true).is_some(), "forced through a pause");
    }

    #[test]
    fn rfc3339_times_become_unix_seconds() {
        assert_eq!(rfc3339_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339_secs("2026-12-23T10:44:10Z"), Some(1_798_022_650));
        assert_eq!(rfc3339_secs("2026-12-23T10:44:10.123456Z"), Some(1_798_022_650));
        assert_eq!(rfc3339_secs("2026-12-23T17:44:10+07:00"), Some(1_798_022_650));
        assert_eq!(rfc3339_secs("2000-02-29T00:00:00Z"), Some(951_782_400));
        for bad in ["", "2026-12-23", "2026-13-01T00:00:00Z", "2026-12-23T10:44:10", "2026-12-23T10:44:10+0700", "garbage-xx-yyTaa:bb:ccZ"] {
            assert_eq!(rfc3339_secs(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_full_claude_group_in_agy_does_not_mark_it_out_of_quota_while_gemini_counts() {
        let q = from_agy(vec![agy_w("gemini-5h", "Gemini Models", WindowKind::FiveHour, 40, None), agy_w("3p-5h", "Claude and GPT models", WindowKind::FiveHour, 100, None)], 1);
        let e = q.effective(2);
        assert!(!e.exhausted && !e.warning);
        let q = from_agy(vec![agy_w("gemini-5h", "Gemini Models", WindowKind::FiveHour, 100, None), agy_w("3p-5h", "Claude and GPT models", WindowKind::FiveHour, 10, None)], 1);
        assert!(q.effective(2).exhausted);
        // Without a Gemini group every window counts.
        let q = from_agy(vec![agy_w("3p-5h", "Claude and GPT models", WindowKind::FiveHour, 95, None)], 1);
        assert!(q.effective(2).warning);
    }

    #[test]
    fn an_agy_that_cannot_report_says_so_until_a_read_stores_numbers() {
        let d = tempfile::tempdir().unwrap();
        let st = QuotaStore::new(d.path().to_path_buf());
        assert_eq!(st.get(AgentKind::Agy, 1).source, QuotaSource::None);
        assert!(st.set_unsupported(AgentKind::Agy, true));
        assert!(!st.set_unsupported(AgentKind::Agy, true), "no change the second time");
        assert_eq!(st.get(AgentKind::Agy, 1).source, QuotaSource::Unsupported);
        assert_eq!(st.get(AgentKind::Codex, 1).source, QuotaSource::None);
        assert!(st.set_unsupported(AgentKind::Agy, false));
        assert_eq!(st.get(AgentKind::Agy, 1).source, QuotaSource::None);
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
