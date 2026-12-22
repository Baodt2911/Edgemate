//! Local conversation history (SQLite). Only Rust writes it; the webview reads through commands
//! that never carry tool titles or command output (those exist only for handoff).
use crate::agent::ToolKind;
use crate::config::AgentKind;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Command output kept per tool call (the end of it: verdicts are at the tail).
pub const TOOL_OUTPUT_MAX: usize = 64 * 1024;
/// What the dock gets of a tool call: a title of at most this many characters...
pub const UI_TITLE_MAX: usize = 300;
/// ...and the last this many bytes of its output.
pub const UI_OUTPUT_MAX: usize = 8 * 1024;

/// A title as the dock shows it.
pub fn bound_title(s: &str) -> String {
    s.chars().take(UI_TITLE_MAX).collect()
}

/// The end of an output as the dock shows it, and whether anything was cut.
pub fn bound_output(s: &str) -> (String, bool) {
    let t = tail(s, UI_OUTPUT_MAX);
    (t.to_string(), t.len() < s.len())
}
const TITLE_CHARS: usize = 60;
const MARK: char = '\u{200b}';

/// The agent, model and thinking level a conversation (or an answer) uses.
#[derive(Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ConvChoice {
    pub agent: AgentKind,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    Notice,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MsgStatus {
    Done,
    Running,
    Interrupted,
    Error,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ConvSummary {
    pub id: String,
    pub title: String,
    pub updated_at: i64,
    pub agent: AgentKind,
    pub running: bool,
    pub unread: bool,
    /// Grows with every rename: an entry with a lower one was read before it, and its title may be old.
    pub title_rev: u64,
    /// Grows with every entry read (and every delete): of two entries of a chat, or an entry and its
    /// delete, the one with the higher number is the newer, whichever arrives last.
    pub rev: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ToolSummary {
    /// Pairs a start with its end (queued writes use it; the dock does not need it).
    #[serde(skip)]
    pub call_id: String,
    pub kind: ToolKind,
    /// The command line or paths (at most `UI_TITLE_MAX` characters).
    pub title: String,
    /// The end of the output (at most `UI_OUTPUT_MAX` bytes); empty until the call ends.
    pub output: String,
    /// The output was longer than what is kept here.
    pub cut: bool,
    pub exit_code: Option<i32>,
    /// None while the call has no result.
    pub ok: Option<bool>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct StoredMessage {
    pub seq: i64,
    pub role: Role,
    pub text: String,
    pub agent: Option<AgentKind>,
    pub model: Option<String>,
    pub status: MsgStatus,
    pub images: Vec<String>,
    pub tools: Vec<ToolSummary>,
    /// How long an answer ran (None while it runs, or for an answer saved before this was kept).
    pub elapsed_ms: Option<i64>,
    /// When the row was created in ms (the dock counts a running answer from it; queued writes use
    /// it to work out the duration).
    pub started_at: i64,
    /// A message sent into the answer after it: the place it came in (None: not known).
    pub at: Option<Place>,
    /// The id the dock sent that message with.
    pub send_id: Option<String>,
}

/// A place inside an answer: how many characters (UTF-16 units, as the dock counts them) and tool
/// calls it had.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Place(pub i64, pub i64);

impl Place {
    /// After everything the answer has.
    pub const END: Place = Place(i32::MAX as i64, i32::MAX as i64);

    /// This place, or the earlier one the dock had on screen.
    pub fn seen(self, at: Option<(i64, i64)>) -> Place {
        at.map_or(self, |(text, calls)| Place(text.clamp(0, self.0), calls.clamp(0, self.1)))
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    /// See `ConvSummary::title_rev`.
    pub title_rev: u64,
    pub folder: String,
    /// A reply is being written into it right now.
    pub running: bool,
    pub choice: ConvChoice,
    pub messages: Vec<StoredMessage>,
    /// The turn writing into it now (filled in by the command; None when none runs).
    pub turn: Option<u64>,
    /// Some of it is not written to the history file yet (shown from memory; lost at a crash).
    pub unsaved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Question,
    Answer,
    Command,
    FileChange,
    Error,
}

/// One piece of history for a handoff (Rust only: it holds command lines and output).
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryItem {
    pub seq: i64,
    pub role: Role,
    pub agent: Option<AgentKind>,
    pub kind: ItemKind,
    /// Command line or changed path (Command / FileChange), else empty.
    pub title: String,
    /// Message text, or command output.
    pub text: String,
    pub exit_code: Option<i32>,
}

fn agent_str(a: AgentKind) -> &'static str {
    match a {
        AgentKind::Agy => "agy",
        AgentKind::Codex => "codex",
        AgentKind::Claude => "claude",
    }
}
fn agent_of(s: &str) -> AgentKind {
    match s {
        "codex" => AgentKind::Codex,
        "claude" => AgentKind::Claude,
        _ => AgentKind::Agy,
    }
}
fn role_of(s: &str) -> Role {
    match s {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        _ => Role::Notice,
    }
}
fn status_str(s: MsgStatus) -> &'static str {
    match s {
        MsgStatus::Done => "done",
        MsgStatus::Running => "running",
        MsgStatus::Interrupted => "interrupted",
        MsgStatus::Error => "error",
    }
}
fn status_of(s: &str) -> MsgStatus {
    match s {
        "running" => MsgStatus::Running,
        "interrupted" => MsgStatus::Interrupted,
        "error" => MsgStatus::Error,
        _ => MsgStatus::Done,
    }
}
fn kind_str(k: ToolKind) -> &'static str {
    match k {
        ToolKind::Command => "command",
        ToolKind::FileEdit => "file_edit",
        ToolKind::Other => "other",
    }
}
fn kind_of(s: &str) -> ToolKind {
    match s {
        "command" => ToolKind::Command,
        "file_edit" => ToolKind::FileEdit,
        _ => ToolKind::Other,
    }
}

/// Lowercase and without Vietnamese diacritics, char by char (so fold(a + b) == fold(a) + fold(b)).
pub fn fold(s: &str) -> String {
    // Combining marks (decomposed accents) are dropped, precomposed letters mapped to their base.
    s.chars().flat_map(char::to_lowercase).filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).map(base_letter).collect()
}

fn base_letter(c: char) -> char {
    const GROUPS: [(&str, char); 7] = [
        ("àáảãạăằắẳẵặâầấẩẫậ", 'a'),
        ("èéẻẽẹêềếểễệ", 'e'),
        ("ìíỉĩị", 'i'),
        ("òóỏõọôồốổỗộơờớởỡợ", 'o'),
        ("ùúủũụưừứửữự", 'u'),
        ("ỳýỷỹỵ", 'y'),
        ("đ", 'd'),
    ];
    if c.is_ascii() {
        return c;
    }
    GROUPS.iter().find(|(g, _)| g.contains(c)).map(|(_, b)| *b).unwrap_or(c)
}

/// The first question as a list title: image tokens dropped, spaces collapsed, at most 60 chars.
fn title_of(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("[Image #") {
        let tail = &rest[i..];
        match tail.find(']') {
            Some(j) if tail[..j].ends_with(MARK) => {
                plain.push_str(&rest[..i]);
                rest = &tail[j + 1..];
            }
            _ => {
                plain.push_str(&rest[..i + 1]);
                rest = &rest[i + 1..];
            }
        }
    }
    plain.push_str(rest);
    let words: Vec<&str> = plain.split_whitespace().collect();
    let joined = words.join(" ");
    if joined.chars().count() <= TITLE_CHARS {
        joined
    } else {
        joined.chars().take(TITLE_CHARS).collect::<String>() + "…"
    }
}

/// A name the user typed: one line, spaces collapsed, at most 60 chars.
fn name_of(text: &str) -> String {
    let line: String = text.chars().take(1000).map(|c| if c.is_control() { ' ' } else { c }).collect();
    line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE_CHARS).collect::<String>().trim_end().to_string()
}

/// The last `max` bytes of `s`, starting on a char boundary.
fn tail(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut start = s.len() - max;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

fn like_pattern(q: &str) -> String {
    let mut p = String::from("%");
    for c in fold(q.trim()).chars() {
        if matches!(c, '%' | '_' | '\\') {
            p.push('\\');
        }
        p.push(c);
    }
    p.push('%');
    p
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS conversations(
  id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', title_fold TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, folder TEXT NOT NULL,
  agent TEXT NOT NULL, model TEXT, effort TEXT,
  running INTEGER NOT NULL DEFAULT 0, unread INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS messages(
  conv TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, seq INTEGER NOT NULL,
  role TEXT NOT NULL, text TEXT NOT NULL DEFAULT '', text_fold TEXT NOT NULL DEFAULT '',
  agent TEXT, model TEXT, effort TEXT, status TEXT NOT NULL, created_at INTEGER NOT NULL,
  turn INTEGER,
  PRIMARY KEY(conv, seq));
CREATE TABLE IF NOT EXISTS message_images(
  conv TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, seq INTEGER NOT NULL,
  idx INTEGER NOT NULL, path TEXT NOT NULL, PRIMARY KEY(conv, seq, idx));
CREATE TABLE IF NOT EXISTS tool_calls(
  conv TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, seq INTEGER NOT NULL,
  call_id TEXT NOT NULL, ord INTEGER NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL,
  output TEXT, exit_code INTEGER, ok INTEGER, PRIMARY KEY(conv, seq, call_id));
CREATE TABLE IF NOT EXISTS pending_handoff(
  conv TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, agent TEXT NOT NULL,
  since INTEGER NOT NULL, until INTEGER NOT NULL DEFAULT 9223372036854775807, PRIMARY KEY(conv, agent, since));
CREATE TABLE IF NOT EXISTS sessions(
  conv TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, agent TEXT NOT NULL,
  native_id TEXT NOT NULL, seen INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(conv, agent));
CREATE TABLE IF NOT EXISTS leftover_files(path TEXT PRIMARY KEY);
CREATE INDEX IF NOT EXISTS conv_updated ON conversations(updated_at DESC);
CREATE INDEX IF NOT EXISTS image_path ON message_images(path);
INSERT OR IGNORE INTO meta(key, value) VALUES('schema_version', '0');
";

/// The answers of a chat whose end waits to be written, and whether the last one is unread.
#[derive(Default)]
struct Ended {
    seqs: Vec<i64>,
    unread: bool,
}

pub struct History {
    db: Mutex<Connection>,
    /// How many renames there were since the app started (changed and read under the `db` lock).
    renames: std::sync::atomic::AtomicU64,
    /// See `ConvSummary::rev` (taken under the `db` lock).
    revs: std::sync::atomic::AtomicU64,
    /// Answers that ended while their end could not be written yet, by chat: every list entry read
    /// here counts them as ended. Locked after `db`.
    ended: Mutex<std::collections::HashMap<String, Ended>>,
    /// Tests: make the recorder's writes fail, as a full disk would (all of them, or one kind).
    #[cfg(test)]
    fail: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    fail_on: Mutex<Option<&'static str>>,
}

/// What a send was recorded as, and what the agent has not seen yet (read in the same transaction).
pub struct SendPlan {
    pub question: i64,
    pub answer: i64,
    /// The conversation had rows before this send.
    pub had_history: bool,
    /// The agent's native session and the last row it saw.
    pub session: Option<(String, i64)>,
    /// What the agent missed (empty for a `/` command, which carries no handoff).
    pub missed: Vec<HistoryItem>,
}

/// Bring a history file written by an older build up to the current tables.
fn migrate(db: &Connection) -> R<()> {
    let has_col = |table: &str, col: &str| -> R<bool> {
        let mut st = db.prepare(&format!("PRAGMA table_info({table})"))?;
        let names = st.query_map([], |r| r.get::<_, String>(1))?.collect::<R<Vec<_>>>()?;
        Ok(names.iter().any(|n| n == col))
    };
    if !has_col("messages", "turn")? {
        db.execute_batch("ALTER TABLE messages ADD COLUMN turn INTEGER")?;
    }
    // Where in its answer (`turn`) a message was sent; NULL in older files and for other rows.
    for (col, kind) in [("at_text", "INTEGER"), ("at_tools", "INTEGER"), ("send_id", "TEXT")] {
        if !has_col("messages", col)? {
            db.execute_batch(&format!("ALTER TABLE messages ADD COLUMN {col} {kind}"))?;
        }
    }
    if !has_col("messages", "ended_at")? {
        db.execute_batch("ALTER TABLE messages ADD COLUMN ended_at INTEGER")?;
    }
    if !has_col("pending_handoff", "until")? {
        db.execute_batch("ALTER TABLE pending_handoff ADD COLUMN until INTEGER NOT NULL DEFAULT 9223372036854775807")?;
    }
    let psql: String = db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='pending_handoff'", [], |r| r.get(0))?;
    if !psql.replace(' ', "").contains("PRIMARYKEY(conv,agent,since)") {
        // Several gaps per agent (one per `/` command that skipped a handoff).
        db.execute_batch(
            "BEGIN;
             CREATE TABLE pending_new(
               conv TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, agent TEXT NOT NULL,
               since INTEGER NOT NULL, until INTEGER NOT NULL DEFAULT 9223372036854775807, PRIMARY KEY(conv, agent, since));
             INSERT OR IGNORE INTO pending_new SELECT conv, agent, since, until FROM pending_handoff;
             DROP TABLE pending_handoff;
             ALTER TABLE pending_new RENAME TO pending_handoff;
             COMMIT;",
        )?;
    }
    let sql: String = db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='tool_calls'", [], |r| r.get(0))?;
    if !sql.replace(' ', "").contains("PRIMARYKEY(conv,seq,call_id)") {
        // The same call id may come back in another answer: the key takes the answer row too.
        db.execute_batch(
            "BEGIN;
             CREATE TABLE tool_calls_new(
               conv TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, seq INTEGER NOT NULL,
               call_id TEXT NOT NULL, ord INTEGER NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL,
               output TEXT, exit_code INTEGER, ok INTEGER, PRIMARY KEY(conv, seq, call_id));
             INSERT OR IGNORE INTO tool_calls_new SELECT conv, seq, call_id, ord, kind, title, output, exit_code, ok FROM tool_calls;
             DROP TABLE tool_calls;
             ALTER TABLE tool_calls_new RENAME TO tool_calls;
             COMMIT;",
        )?;
    }
    // The agent's context in use, kept with its session.
    for (col, def) in [("ctx_used", "INTEGER NOT NULL DEFAULT 0"), ("ctx_window", "INTEGER NOT NULL DEFAULT 0"), ("ctx_compact_threshold", "INTEGER"), ("ctx_compacted", "INTEGER NOT NULL DEFAULT 0"), ("ctx_at", "INTEGER NOT NULL DEFAULT 0")] {
        if !has_col("sessions", col)? {
            db.execute_batch(&format!("ALTER TABLE sessions ADD COLUMN {col} {def}"))?;
        }
    }
    // Data upgrades run once, by version (a file with no version is an older one).
    let version: i64 = db.query_row("SELECT CAST(value AS INTEGER) FROM meta WHERE key='schema_version'", [], |r| r.get(0)).optional()?.unwrap_or(0);
    if version >= 4 {
        return Ok(());
    }
    // All at once (and done again from the start if it is interrupted).
    let tx = db.unchecked_transaction()?;
    let db = &*tx;
    if version < 2 {
        // Older Codex file changes kept the first path as title and every path as output: the title
        // now holds them all (the handoff reads only the title). A literal prefix test: a LIKE
        // pattern built from a path has wildcards and a length limit.
        db.execute(
            "UPDATE tool_calls SET title=output, output='' WHERE kind='file_edit' AND instr(output, title || char(10)) = 1
               AND EXISTS(SELECT 1 FROM messages m WHERE m.conv=tool_calls.conv AND m.seq=tool_calls.seq AND m.agent='codex')",
            [],
        )?;
    }
    if version < 3 {
        // Search folds of every row, from the current `fold` (older ones kept decomposed accents
        // or were empty).
        let rows: Vec<(String, i64, String)> = {
            let mut st = db.prepare("SELECT conv, seq, text FROM messages WHERE text!=''")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<R<_>>()?
        };
        for (conv, seq, text) in rows {
            db.execute("UPDATE messages SET text_fold=?3 WHERE conv=?1 AND seq=?2", params![conv, seq, fold(&text)])?;
        }
        let titles: Vec<(String, String)> = {
            let mut st = db.prepare("SELECT id, title FROM conversations WHERE title!=''")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<R<_>>()?
        };
        for (id, title) in titles {
            db.execute("UPDATE conversations SET title_fold=?2 WHERE id=?1", params![id, fold(&title)])?;
        }
    }
    db.execute("UPDATE meta SET value='4' WHERE key='schema_version'", [])?;
    tx.commit()
}

type R<T> = rusqlite::Result<T>;

impl History {
    /// Open (or create) the history file; answers left running by a crash become interrupted.
    pub fn open(path: &Path) -> R<History> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(db)
    }

    pub fn open_in_memory() -> R<History> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(db: Connection) -> R<History> {
        db.pragma_update(None, "foreign_keys", "ON")?;
        db.execute_batch(SCHEMA)?;
        migrate(&db)?;
        let h = History {
            db: Mutex::new(db),
            renames: Default::default(),
            revs: Default::default(),
            ended: Default::default(),
            #[cfg(test)]
            fail: Default::default(),
            #[cfg(test)]
            fail_on: Default::default(),
        };
        h.close_interrupted()?;
        Ok(h)
    }

    fn close_interrupted(&self) -> R<()> {
        let db = self.db.lock().unwrap();
        db.execute("UPDATE messages SET status='interrupted' WHERE status='running'", [])?;
        db.execute("UPDATE conversations SET running=0 WHERE running=1", [])?;
        Ok(())
    }

    pub fn ensure_conversation(&self, id: &str, folder: &str, c: &ConvChoice, now: i64) -> R<()> {
        self.db.lock().unwrap().execute(
            "INSERT OR IGNORE INTO conversations(id, created_at, updated_at, folder, agent, model, effort) VALUES(?1, ?2, ?2, ?3, ?4, ?5, ?6)",
            params![id, now, folder, agent_str(c.agent), c.model, c.effort],
        )?;
        Ok(())
    }

    fn next_seq(db: &Connection, conv: &str) -> R<i64> {
        db.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE conv=?1", [conv], |r| r.get(0))
    }

    fn touch(db: &Connection, conv: &str, now: i64) -> R<()> {
        db.execute("UPDATE conversations SET updated_at=MAX(updated_at, ?2) WHERE id=?1", params![conv, now])?;
        Ok(())
    }

    pub fn add_user(&self, conv: &str, text: &str, images: &[PathBuf], now: i64) -> R<i64> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let seq = Self::next_seq(&tx, conv)?;
        tx.execute(
            "INSERT INTO messages(conv, seq, role, text, text_fold, status, created_at) VALUES(?1, ?2, 'user', ?3, ?4, 'done', ?5)",
            params![conv, seq, text, fold(text), now],
        )?;
        for (i, p) in images.iter().enumerate() {
            tx.execute("INSERT INTO message_images(conv, seq, idx, path) VALUES(?1, ?2, ?3, ?4)", params![conv, seq, i as i64, p.display().to_string()])?;
        }
        let title = title_of(text);
        tx.execute(
            "UPDATE conversations SET title=?2, title_fold=?3 WHERE id=?1 AND title=''",
            params![conv, title, fold(&title)],
        )?;
        Self::touch(&tx, conv, now)?;
        tx.commit()?;
        Ok(seq)
    }

    /// The answer that made call `call_id` (the latest one using that id).
    pub fn tool_owner(&self, conv: &str, call_id: &str) -> R<Option<i64>> {
        self.db.lock().unwrap().query_row("SELECT MAX(seq) FROM tool_calls WHERE conv=?1 AND call_id=?2", params![conv, call_id], |r| r.get(0))
    }

    /// Which call `call_id` is, for the dock (it never sees call ids): its answer's place among the
    /// chat's answers and its place among that answer's calls, both from 0.
    pub fn call_place(&self, conv: &str, call_id: &str) -> R<Option<(i64, i64)>> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT (SELECT COUNT(*) FROM messages m WHERE m.conv=?1 AND m.role='assistant' AND m.seq<t.seq),
                        (SELECT COUNT(*) FROM tool_calls o WHERE o.conv=?1 AND o.seq=t.seq AND o.ord<t.ord)
                 FROM tool_calls t WHERE t.conv=?1 AND t.call_id=?2 ORDER BY t.seq DESC LIMIT 1",
                params![conv, call_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }

    /// The chat's latest answer row.
    pub fn last_answer(&self, conv: &str) -> R<Option<i64>> {
        self.db.lock().unwrap().query_row("SELECT MAX(seq) FROM messages WHERE conv=?1 AND role='assistant'", [conv], |r| r.get(0))
    }

    /// Chats whose answer is still running.
    pub fn running_count(&self) -> R<usize> {
        self.db.lock().unwrap().query_row("SELECT COUNT(DISTINCT conv) FROM messages WHERE role='assistant' AND status='running'", [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
    }

    /// A message the user sent while answer `turn` ran ("send now"): kept, and handed over, right
    /// after that turn's question (the answer that follows answers both), with the place `at` in
    /// that answer where the dock shows it.
    #[allow(clippy::too_many_arguments)]
    pub fn add_user_in_turn(&self, conv: &str, text: &str, images: &[PathBuf], turn: i64, at: Place, id: Option<&str>, now: i64) -> R<i64> {
        self.check_fail("steer")?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let seq = Self::next_seq(&tx, conv)?;
        tx.execute(
            "INSERT INTO messages(conv, seq, role, text, text_fold, status, created_at, turn, at_text, at_tools, send_id) VALUES(?1, ?2, 'user', ?3, ?4, 'done', ?5, ?6, ?7, ?8, ?9)",
            params![conv, seq, text, fold(text), now, turn, at.0, at.1, id],
        )?;
        for (i, p) in images.iter().enumerate() {
            tx.execute("INSERT INTO message_images(conv, seq, idx, path) VALUES(?1, ?2, ?3, ?4)", params![conv, seq, i as i64, p.display().to_string()])?;
        }
        // The session that already took this answer reads the message inside it: it has seen it.
        tx.execute(
            "UPDATE sessions SET seen=MAX(seen, ?2) WHERE conv=?1 AND seen>=?3 AND agent=(SELECT agent FROM messages WHERE conv=?1 AND seq=?3)",
            params![conv, seq, turn],
        )?;
        Self::touch(&tx, conv, now)?;
        tx.commit()?;
        Ok(seq)
    }

    pub fn begin_answer(&self, conv: &str, c: &ConvChoice, now: i64) -> R<i64> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let seq = Self::next_seq(&tx, conv)?;
        tx.execute(
            "INSERT INTO messages(conv, seq, role, agent, model, effort, status, created_at) VALUES(?1, ?2, 'assistant', ?3, ?4, ?5, 'running', ?6)",
            params![conv, seq, agent_str(c.agent), c.model, c.effort, now],
        )?;
        // The list reads this flag; the end of the answer clears it.
        tx.execute("UPDATE conversations SET running=1 WHERE id=?1", [conv])?;
        Self::touch(&tx, conv, now)?;
        tx.commit()?;
        Ok(seq)
    }

    pub fn append_answer(&self, conv: &str, seq: i64, text: &str) -> R<()> {
        self.check_fail("text")?;
        self.db.lock().unwrap().execute(
            "UPDATE messages SET text = text || ?3, text_fold = text_fold || ?4 WHERE conv=?1 AND seq=?2",
            params![conv, seq, text, fold(text)],
        )?;
        Ok(())
    }

    pub fn end_answer(&self, conv: &str, seq: i64, status: MsgStatus) -> R<()> {
        self.db.lock().unwrap().execute("UPDATE messages SET status=?3 WHERE conv=?1 AND seq=?2", params![conv, seq, status_str(status)])?;
        Ok(())
    }

    pub fn add_tool(&self, conv: &str, seq: i64, call_id: &str, kind: ToolKind, title: &str) -> R<()> {
        self.check_fail("tool")?;
        self.db.lock().unwrap().execute(
            "INSERT INTO tool_calls(conv, seq, call_id, ord, kind, title) VALUES(?1, ?2, ?3, (SELECT COUNT(*) FROM tool_calls WHERE conv=?1), ?4, ?5)
             ON CONFLICT(conv, seq, call_id) DO UPDATE SET kind=excluded.kind, title=excluded.title",
            params![conv, seq, call_id, kind_str(kind), title],
        )?;
        Ok(())
    }

    pub fn finish_tool(&self, conv: &str, seq: i64, call_id: &str, output: &str, exit_code: Option<i32>, ok: bool) -> R<()> {
        self.check_fail("tool_done")?;
        // A call whose start was never seen is still kept (as "other", with no title).
        self.db.lock().unwrap().execute(
            "INSERT INTO tool_calls(conv, seq, call_id, ord, kind, title, output, exit_code, ok) VALUES(?1, ?2, ?3, (SELECT COUNT(*) FROM tool_calls WHERE conv=?1), 'other', '', ?4, ?5, ?6)
             ON CONFLICT(conv, seq, call_id) DO UPDATE SET output=excluded.output, exit_code=excluded.exit_code, ok=excluded.ok",
            params![conv, seq, call_id, tail(output, TOOL_OUTPUT_MAX), exit_code, ok],
        )?;
        Ok(())
    }

    /// Stored output size of a tool call (tests and diagnostics).
    pub fn tool_output_len(&self, conv: &str, seq: i64, call_id: &str) -> R<usize> {
        self.db.lock().unwrap().query_row(
            "SELECT COALESCE(length(CAST(output AS BLOB)), 0) FROM tool_calls WHERE conv=?1 AND seq=?2 AND call_id=?3",
            params![conv, seq, call_id],
            |r| r.get::<_, i64>(0).map(|n| n as usize),
        )
    }

    /// A notice; `turn` (an answer's seq) places it before that answer, as the dock shows it live.
    pub fn add_notice(&self, conv: &str, code: &str, agent: Option<AgentKind>, now: i64, turn: Option<i64>) -> R<i64> {
        self.check_fail("notice")?;
        let db = self.db.lock().unwrap();
        let seq = Self::next_seq(&db, conv)?;
        db.execute(
            "INSERT INTO messages(conv, seq, role, text, agent, status, created_at, turn) VALUES(?1, ?2, 'notice', ?3, ?4, 'done', ?5, ?6)",
            params![conv, seq, code, agent.map(agent_str), now, turn],
        )?;
        Self::touch(&db, conv, now)?;
        Ok(seq)
    }

    /// Move a saved conversation to another agent. Only its choice changes: the switch line is
    /// written with the next question (`insert_send`), so switching without sending leaves no
    /// trace in the transcript. Returns false when there is no such conversation.
    pub fn switch_choice(&self, conv: &str, c: &ConvChoice) -> R<bool> {
        let db = self.db.lock().unwrap();
        let n = db.execute("UPDATE conversations SET agent=?2, model=?3, effort=?4 WHERE id=?1", params![conv, agent_str(c.agent), c.model, c.effort])?;
        Ok(n > 0)
    }

    /// A send, all at once: the conversation (created on its first message), its choice, the
    /// question with its images and an empty running answer. Returns (question seq, answer seq).
    pub fn begin_send(&self, conv: &str, folder: &str, c: &ConvChoice, raw: &str, images: &[PathBuf], now: i64) -> R<(i64, i64)> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let qa = Self::insert_send(&tx, conv, folder, c, raw, images, now)?;
        tx.commit()?;
        Ok(qa)
    }

    /// Record a send and read, in the same transaction, what `c.agent` has not seen: a returning
    /// agent gets the gap it still owes (`pending`) and what came after the last row it saw. A `/`
    /// command gets nothing; when something was missed, the gap is kept for the next question.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_send_plan(&self, conv: &str, folder: &str, c: &ConvChoice, raw: &str, images: &[PathBuf], now: i64, slash: bool) -> R<SendPlan> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let a = agent_str(c.agent);
        let had_history: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1)", [conv], |r| r.get(0))?;
        let session: Option<(String, i64)> =
            tx.query_row("SELECT native_id, seen FROM sessions WHERE conv=?1 AND agent=?2", params![conv, a], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let pending = Self::pending_in(&tx, conv, c.agent)?;
        let (question, answer) = Self::insert_send(&tx, conv, folder, c, raw, images, now)?;
        // The gaps owed (oldest first), then what came after the last of them or the last row seen.
        // An agent with no session has seen nothing: it owes the whole chat, whatever gaps are left.
        let (tail, mut ranges) = match &session {
            None => ((0, question), vec![]),
            Some((_, seen)) => {
                let last_until = pending.last().map_or(0, |p| p.1.min(question));
                ((*seen.max(&(last_until - 1)), question), pending.iter().map(|&(s, u)| (s, u.min(question))).collect::<Vec<_>>())
            }
        };
        ranges.push(tail);
        let mut missed = vec![];
        if had_history {
            if slash {
                // A `/` command carries no handoff: what it skipped is owed as one more gap.
                let any: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE conv=?1 AND seq>?2 AND seq<?3 AND role!='notice')", params![conv, tail.0, tail.1], |r| r.get(0))?;
                if any {
                    // With no session the agent owes the whole chat: one gap replaces the others.
                    // A gap starting at the same row grows (never shrinks) to the later end.
                    if session.is_none() {
                        tx.execute("DELETE FROM pending_handoff WHERE conv=?1 AND agent=?2", params![conv, a])?;
                    }
                    tx.execute(
                        "INSERT INTO pending_handoff(conv, agent, since, until) VALUES(?1, ?2, ?3, ?4)
                         ON CONFLICT(conv, agent, since) DO UPDATE SET until=MAX(until, excluded.until)",
                        params![conv, a, tail.0, tail.1],
                    )?;
                }
            } else {
                for (after, before) in ranges {
                    missed.extend(Self::items_in(&tx, conv, after, before)?);
                }
            }
        }
        tx.commit()?;
        Ok(SendPlan { question, answer, had_history, session, missed })
    }

    fn insert_send(tx: &Connection, conv: &str, folder: &str, c: &ConvChoice, raw: &str, images: &[PathBuf], now: i64) -> R<(i64, i64)> {
        tx.execute(
            "INSERT OR IGNORE INTO conversations(id, created_at, updated_at, folder, agent, model, effort) VALUES(?1, ?2, ?2, ?3, ?4, ?5, ?6)",
            params![conv, now, folder, agent_str(c.agent), c.model, c.effort],
        )?;
        tx.execute("UPDATE conversations SET agent=?2, model=?3, effort=?4, running=1 WHERE id=?1", params![conv, agent_str(c.agent), c.model, c.effort])?;
        // The first question to another agent than the one that answered last brings the switch
        // line ("Claude → Codex"), just before it. The dock draws the same (`userMessage`).
        let last: Option<Option<String>> =
            tx.query_row("SELECT agent FROM messages WHERE conv=?1 AND role='assistant' ORDER BY seq DESC LIMIT 1", [conv], |r| r.get(0)).optional()?;
        if let Some(Some(prev)) = last {
            if prev != agent_str(c.agent) {
                let n = Self::next_seq(tx, conv)?;
                tx.execute(
                    "INSERT INTO messages(conv, seq, role, text, agent, status, created_at) VALUES(?1, ?2, 'notice', ?3, ?4, 'done', ?5)",
                    params![conv, n, format!("switched:{}", agent_str(c.agent)), agent_str(c.agent), now],
                )?;
            }
        }
        let q = Self::next_seq(&tx, conv)?;
        tx.execute(
            "INSERT INTO messages(conv, seq, role, text, text_fold, status, created_at) VALUES(?1, ?2, 'user', ?3, ?4, 'done', ?5)",
            params![conv, q, raw, fold(raw), now],
        )?;
        for (i, p) in images.iter().enumerate() {
            tx.execute("INSERT INTO message_images(conv, seq, idx, path) VALUES(?1, ?2, ?3, ?4)", params![conv, q, i as i64, p.display().to_string()])?;
        }
        let title = title_of(raw);
        tx.execute("UPDATE conversations SET title=?2, title_fold=?3 WHERE id=?1 AND title=''", params![conv, title, fold(&title)])?;
        let a = q + 1;
        tx.execute(
            "INSERT INTO messages(conv, seq, role, agent, model, effort, status, created_at) VALUES(?1, ?2, 'assistant', ?3, ?4, ?5, 'running', ?6)",
            params![conv, a, agent_str(c.agent), c.model, c.effort, now],
        )?;
        Self::touch(tx, conv, now)?;
        Ok((q, a))
    }

    /// The end of a turn in one write: the last streamed text, the answer's status, the
    /// conversation no longer running (unless another answer is) and unread unless shown.
    pub fn finish_with_text(&self, conv: &str, seq: i64, text: &str, status: MsgStatus, unread: bool, now: i64) -> R<()> {
        self.check_fail("finish")?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute(
            "UPDATE messages SET text = text || ?3, text_fold = text_fold || ?4, status=?5, ended_at=?6 WHERE conv=?1 AND seq=?2 AND role='assistant' AND status='running'",
            params![conv, seq, text, fold(text), status_str(status), now],
        )?;
        tx.execute(
            "UPDATE conversations SET running=EXISTS(SELECT 1 FROM messages WHERE conv=?1 AND status='running'), unread=?2 WHERE id=?1",
            params![conv, unread],
        )?;
        Self::touch(&tx, conv, now)?;
        tx.commit()?;
        let mut ended = self.ended.lock().unwrap();
        if let Some(e) = ended.get_mut(conv) {
            e.seqs.retain(|x| *x != seq);
            if e.seqs.is_empty() {
                ended.remove(conv);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn fail_writes(&self, on: bool) {
        self.fail.store(on, std::sync::atomic::Ordering::SeqCst);
    }

    /// Tests: only writes of kind `op` fail from now on (None: back to normal).
    #[cfg(test)]
    pub fn fail_only(&self, op: Option<&'static str>) {
        *self.fail_on.lock().unwrap() = op;
    }

    #[cfg_attr(not(test), allow(unused_variables))]
    fn check_fail(&self, op: &str) -> R<()> {
        #[cfg(test)]
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) || *self.fail_on.lock().unwrap() == Some(op) {
            return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(13), Some("disk full (test)".into())));
        }
        Ok(())
    }

    /// A turn ends: the answer's status, not running, unread unless shown, moved up the list.
    pub fn finish_answer(&self, conv: &str, seq: i64, status: MsgStatus, unread: bool, now: i64) -> R<()> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute("UPDATE messages SET status=?3, ended_at=?4 WHERE conv=?1 AND seq=?2", params![conv, seq, status_str(status), now])?;
        tx.execute("UPDATE conversations SET running=0, unread=?2 WHERE id=?1", params![conv, unread])?;
        Self::touch(&tx, conv, now)?;
        tx.commit()
    }

    /// A gap of the handoff an agent still owes: the rows with `since < seq < until`.
    pub fn add_pending(&self, conv: &str, agent: AgentKind, since: i64, until: i64) -> R<()> {
        self.db.lock().unwrap().execute("INSERT OR IGNORE INTO pending_handoff(conv, agent, since, until) VALUES(?1, ?2, ?3, ?4)", params![conv, agent_str(agent), since, until])?;
        Ok(())
    }

    fn pending_in(db: &Connection, conv: &str, agent: AgentKind) -> R<Vec<(i64, i64)>> {
        let mut st = db.prepare("SELECT since, until FROM pending_handoff WHERE conv=?1 AND agent=?2 ORDER BY since")?;
        let rows = st.query_map(params![conv, agent_str(agent)], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// The agent took the answer row `seq` in session `native`: what it has seen moves up and, for
    /// a question that carried the handoff, nothing is owed any more (one write). Another session
    /// (a stale id) changes nothing.
    pub fn accept(&self, conv: &str, agent: AgentKind, seq: i64, native: &str, settles: bool) -> R<()> {
        self.check_fail("accept")?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let n = tx.execute(
            // Messages sent into this answer ("send now") were read with it.
            "UPDATE sessions SET seen=MAX(seen, ?3, COALESCE((SELECT MAX(seq) FROM messages WHERE conv=?1 AND turn=?3 AND role='user'), 0)) WHERE conv=?1 AND agent=?2 AND native_id=?4",
            params![conv, agent_str(agent), seq, native],
        )?;
        if settles && n > 0 {
            tx.execute("DELETE FROM pending_handoff WHERE conv=?1 AND agent=?2", params![conv, agent_str(agent)])?;
        }
        tx.commit()
    }

    /// The agent's session was lost: it is forgotten and the agent owes everything before
    /// `until` (one write).
    pub fn reset_session(&self, conv: &str, agent: AgentKind, until: i64) -> R<()> {
        self.check_fail("reset")?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM sessions WHERE conv=?1 AND agent=?2", params![conv, agent_str(agent)])?;
        tx.execute("DELETE FROM pending_handoff WHERE conv=?1 AND agent=?2", params![conv, agent_str(agent)])?;
        tx.execute("INSERT INTO pending_handoff(conv, agent, since, until) VALUES(?1, ?2, 0, ?3)", params![conv, agent_str(agent), until])?;
        tx.commit()
    }

    /// Replace the gaps an agent owes with one (its session was lost: it owes everything before `until`).
    pub fn force_pending(&self, conv: &str, agent: AgentKind, since: i64, until: i64) -> R<()> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM pending_handoff WHERE conv=?1 AND agent=?2", params![conv, agent_str(agent)])?;
        tx.execute("INSERT INTO pending_handoff(conv, agent, since, until) VALUES(?1, ?2, ?3, ?4)", params![conv, agent_str(agent), since, until])?;
        tx.commit()
    }

    pub fn pending(&self, conv: &str, agent: AgentKind) -> R<Vec<(i64, i64)>> {
        Self::pending_in(&self.db.lock().unwrap(), conv, agent)
    }

    pub fn clear_pending(&self, conv: &str, agent: AgentKind) -> R<()> {
        self.db.lock().unwrap().execute("DELETE FROM pending_handoff WHERE conv=?1 AND agent=?2", params![conv, agent_str(agent)])?;
        Ok(())
    }

    /// The agent, model and level a saved conversation is set to.
    pub fn choice(&self, conv: &str) -> R<Option<ConvChoice>> {
        self.db
            .lock()
            .unwrap()
            .query_row("SELECT agent, model, effort FROM conversations WHERE id=?1", [conv], |r| Ok(ConvChoice { agent: agent_of(&r.get::<_, String>(0)?), model: r.get(1)?, effort: r.get(2)? }))
            .optional()
    }

    /// The folder a saved conversation runs in.
    pub fn folder(&self, conv: &str) -> R<Option<String>> {
        self.db.lock().unwrap().query_row("SELECT folder FROM conversations WHERE id=?1", [conv], |r| r.get(0)).optional()
    }

    /// Model and level of a saved chat still set to `c.agent`; the rows changed (0: missing or another agent).
    pub fn set_choice_if_agent(&self, conv: &str, c: &ConvChoice) -> R<usize> {
        self.db.lock().unwrap().execute(
            "UPDATE conversations SET model=?3, effort=?4 WHERE id=?1 AND agent=?2",
            params![conv, agent_str(c.agent), c.model, c.effort],
        )
    }

    pub fn set_choice(&self, conv: &str, c: &ConvChoice) -> R<()> {
        self.db.lock().unwrap().execute(
            "UPDATE conversations SET agent=?2, model=?3, effort=?4 WHERE id=?1",
            params![conv, agent_str(c.agent), c.model, c.effort],
        )?;
        Ok(())
    }

    pub fn set_running(&self, conv: &str, v: bool) -> R<()> {
        self.db.lock().unwrap().execute("UPDATE conversations SET running=?2 WHERE id=?1", params![conv, v])?;
        Ok(())
    }

    pub fn set_unread(&self, conv: &str, v: bool) -> R<()> {
        if let Some(e) = self.ended.lock().unwrap().get_mut(conv) {
            e.unread = v;
        }
        self.db.lock().unwrap().execute("UPDATE conversations SET unread=?2 WHERE id=?1", params![conv, v])?;
        Ok(())
    }

    /// Store the agent's native session id; a changed id keeps what the agent has seen.
    pub fn set_session(&self, conv: &str, agent: AgentKind, native_id: &str) -> R<()> {
        self.check_fail("session")?;
        self.db.lock().unwrap().execute(
            "INSERT INTO sessions(conv, agent, native_id) VALUES(?1, ?2, ?3) ON CONFLICT(conv, agent) DO UPDATE SET native_id=excluded.native_id",
            params![conv, agent_str(agent), native_id],
        )?;
        Ok(())
    }

    /// Store the context reading of a session; false when the session has no row yet.
    pub fn set_context(&self, conv: &str, agent: AgentKind, s: &crate::agent::telemetry::ContextSample, compacted: bool, at: i64) -> R<bool> {
        self.check_fail("context")?;
        let n = self.db.lock().unwrap().execute(
            "UPDATE sessions SET ctx_used=?3, ctx_window=COALESCE(?4, 0), ctx_compact_threshold=?5,
               ctx_compacted=?6, ctx_at=?7 WHERE conv=?1 AND agent=?2",
            params![conv, agent_str(agent), s.used as i64, s.window.map(|w| w as i64), s.compact_threshold.map(|w| w as i64), compacted, at],
        )?;
        Ok(n > 0)
    }

    /// The agent compacted its context (or a new turn began and the mark is cleared). A session
    /// with no row yet is left alone.
    pub fn set_compacted(&self, conv: &str, agent: AgentKind, compacted: bool) -> R<()> {
        self.check_fail("context")?;
        self.db.lock().unwrap().execute("UPDATE sessions SET ctx_compacted=?3 WHERE conv=?1 AND agent=?2", params![conv, agent_str(agent), compacted])?;
        Ok(())
    }

    pub fn context(&self, conv: &str, agent: AgentKind) -> R<Option<crate::context::ContextState>> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT ctx_used, ctx_window, ctx_compact_threshold, ctx_compacted, ctx_at FROM sessions WHERE conv=?1 AND agent=?2",
                params![conv, agent_str(agent)],
                |r| {
                    Ok(crate::context::ContextState {
                        conv_id: conv.to_string(),
                        agent,
                        used: r.get::<_, i64>(0)?.max(0) as u64,
                        window: r.get::<_, i64>(1)?.max(0) as u64,
                        compact_threshold: r.get::<_, Option<i64>>(2)?.map(|v| v.max(0) as u64),
                        compacted: r.get(3)?,
                        at: r.get(4)?,
                    })
                },
            )
            .optional()
    }

    pub fn drop_session(&self, conv: &str, agent: AgentKind) -> R<()> {
        self.db.lock().unwrap().execute("DELETE FROM sessions WHERE conv=?1 AND agent=?2", params![conv, agent_str(agent)])?;
        Ok(())
    }

    pub fn set_seen(&self, conv: &str, agent: AgentKind, seq: i64) -> R<()> {
        self.db.lock().unwrap().execute(
            "UPDATE sessions SET seen=MAX(seen, ?3) WHERE conv=?1 AND agent=?2",
            params![conv, agent_str(agent), seq],
        )?;
        Ok(())
    }

    pub fn session(&self, conv: &str, agent: AgentKind) -> R<Option<(String, i64)>> {
        self.db
            .lock()
            .unwrap()
            .query_row("SELECT native_id, seen FROM sessions WHERE conv=?1 AND agent=?2", params![conv, agent_str(agent)], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
    }

    fn summary_row(&self, db: &Connection, r: &rusqlite::Row) -> R<ConvSummary> {
        let id: String = r.get(0)?;
        let (mut running, mut unread) = (r.get(4)?, r.get(5)?);
        if let Some(e) = self.ended.lock().unwrap().get(&id) {
            // Only an answer that has not ended (a newer one) still runs.
            let mut st = db.prepare("SELECT seq FROM messages WHERE conv=?1 AND status='running'")?;
            let open: Vec<i64> = st.query_map([&id], |r| r.get(0))?.collect::<R<_>>()?;
            running = open.iter().any(|seq| !e.seqs.contains(seq));
            unread = e.unread;
        }
        Ok(ConvSummary {
            id,
            title: r.get(1)?,
            updated_at: r.get(2)?,
            agent: agent_of(&r.get::<_, String>(3)?),
            running,
            unread,
            title_rev: self.title_rev(),
            rev: self.stamp(),
        })
    }

    /// The number of what happens now (a delete), see `ConvSummary::rev`.
    pub fn stamp(&self) -> u64 {
        self.revs.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
    }

    /// Answer `seq` ended but its end is not written yet (`finish_with_text` comes later).
    pub fn end_waits(&self, conv: &str, seq: i64, unread: bool) {
        let mut ended = self.ended.lock().unwrap();
        let e = ended.entry(conv.to_string()).or_default();
        e.seqs.push(seq);
        e.unread = unread;
    }

    /// Conversations, newest first; `query` matches title and question/answer text (not tool output).
    pub fn list(&self, query: &str, offset: u32, limit: u32) -> R<Vec<ConvSummary>> {
        let db = self.db.lock().unwrap();
        let cols = "SELECT id, title, updated_at, COALESCE((SELECT m.agent FROM messages m WHERE m.conv=c.id AND m.role='assistant' ORDER BY m.seq DESC LIMIT 1), agent), running, unread FROM conversations c";
        let order = "ORDER BY updated_at DESC, id DESC LIMIT ?1 OFFSET ?2";
        if query.trim().is_empty() {
            let mut st = db.prepare(&format!("{cols} {order}"))?;
            let rows = st.query_map(params![limit, offset], |r| self.summary_row(&db, r))?;
            return rows.collect();
        }
        let mut st = db.prepare(&format!(
            "{cols} WHERE c.title_fold LIKE ?3 ESCAPE '\\' OR EXISTS(SELECT 1 FROM messages m WHERE m.conv=c.id AND m.role!='notice' AND m.text_fold LIKE ?3 ESCAPE '\\') {order}"
        ))?;
        let rows = st.query_map(params![limit, offset, like_pattern(query)], |r| self.summary_row(&db, r))?;
        rows.collect()
    }

    /// The list entry of one conversation.
    pub fn summary(&self, conv: &str) -> R<Option<ConvSummary>> {
        let db = self.db.lock().unwrap();
        db.query_row("SELECT id, title, updated_at, COALESCE((SELECT m.agent FROM messages m WHERE m.conv=c.id AND m.role='assistant' ORDER BY m.seq DESC LIMIT 1), agent), running, unread FROM conversations c WHERE id=?1", [conv], |r| self.summary_row(&db, r))
            .optional()
    }

    /// Give a conversation the user's name; an empty one brings back the automatic title. Its
    /// place in the list stays. None: no such conversation.
    pub fn rename(&self, conv: &str, name: &str) -> R<Option<ConvSummary>> {
        let mut title = name_of(name);
        {
            let db = self.db.lock().unwrap();
            if title.is_empty() {
                // Only questions name a chat, never a message sent into a running answer (`turn`).
                let mut st = db.prepare("SELECT text FROM messages WHERE conv=?1 AND role='user' AND turn IS NULL ORDER BY seq")?;
                for text in st.query_map([conv], |r| r.get::<_, String>(0))? {
                    title = title_of(&text?);
                    if !title.is_empty() {
                        break;
                    }
                }
            }
            db.execute("UPDATE conversations SET title=?2, title_fold=?3 WHERE id=?1", params![conv, title, fold(&title)])?;
            self.renames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.summary(conv)
    }

    /// Read while the `db` lock is held, so it belongs to the titles read with it.
    fn title_rev(&self) -> u64 {
        self.renames.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn exists(&self, conv: &str) -> R<bool> {
        Ok(self.summary(conv)?.is_some())
    }

    pub fn load(&self, conv: &str) -> R<Option<Conversation>> {
        let db = self.db.lock().unwrap();
        let head = db
            .query_row("SELECT folder, agent, model, effort, running, title FROM conversations WHERE id=?1", [conv], |r| {
                Ok((r.get::<_, String>(0)?, ConvChoice { agent: agent_of(&r.get::<_, String>(1)?), model: r.get(2)?, effort: r.get(3)? }, r.get::<_, bool>(4)?, r.get::<_, String>(5)?))
            })
            .optional()?;
        let Some((folder, choice, running, title)) = head else { return Ok(None) };
        // A notice raised during a turn sits just before that turn's answer.
        let mut st = db.prepare("SELECT seq, role, text, agent, model, status, CASE WHEN ended_at IS NULL THEN NULL ELSE MAX(0, ended_at - created_at) END, created_at, at_text, at_tools, send_id FROM messages WHERE conv=?1 ORDER BY COALESCE(turn, seq), CASE WHEN turn IS NULL THEN 1 ELSE 0 END, seq")?;
        let mut messages: Vec<StoredMessage> = st
            .query_map([conv], |r| {
                Ok(StoredMessage {
                    seq: r.get(0)?,
                    role: role_of(&r.get::<_, String>(1)?),
                    text: r.get(2)?,
                    agent: r.get::<_, Option<String>>(3)?.as_deref().map(agent_of),
                    model: r.get(4)?,
                    status: status_of(&r.get::<_, String>(5)?),
                    images: vec![],
                    tools: vec![],
                    elapsed_ms: r.get(6)?,
                    started_at: r.get(7)?,
                    at: r.get::<_, Option<i64>>(8)?.zip(r.get(9)?).map(|(x, n)| Place(x, n)),
                    send_id: r.get(10)?,
                })
            })?
            .collect::<R<_>>()?;
        let at: std::collections::HashMap<i64, usize> = messages.iter().enumerate().map(|(i, m)| (m.seq, i)).collect();
        let mut st = db.prepare("SELECT seq, path FROM message_images WHERE conv=?1 ORDER BY seq, idx")?;
        for row in st.query_map([conv], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (seq, path) = row?;
            if let Some(&i) = at.get(&seq) {
                messages[i].images.push(path);
            }
        }
        let mut st = db.prepare("SELECT seq, kind, title, output, exit_code, ok, call_id FROM tool_calls WHERE conv=?1 ORDER BY ord")?;
        let rows = st.query_map([conv], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<i32>>(4)?, r.get::<_, Option<bool>>(5)?, r.get::<_, String>(6)?)))?;
        for row in rows {
            let (seq, kind, title, output, exit_code, ok, call_id) = row?;
            if let Some(&i) = at.get(&seq) {
                let (output, cut) = bound_output(output.as_deref().unwrap_or(""));
                messages[i].tools.push(ToolSummary { call_id, kind: kind_of(&kind), title: bound_title(&title), output, cut, exit_code, ok });
            }
        }
        Ok(Some(Conversation { id: conv.to_string(), title, title_rev: self.title_rev(), folder, running, choice, messages, turn: None, unsaved: false }))
    }

    /// Everything a handoff may use, in order: each answer's tool calls come before its text.
    pub fn items(&self, conv: &str) -> R<Vec<HistoryItem>> {
        self.items_since(conv, 0)
    }

    /// The handoff items after message `after` (0: all). Tool output is read as its last 2 001
    /// characters only (the handoff keeps 2 000 and marks the cut).
    pub fn items_since(&self, conv: &str, after: i64) -> R<Vec<HistoryItem>> {
        self.items_between(conv, after, i64::MAX)
    }

    /// Items with `after < seq < before`.
    pub fn items_between(&self, conv: &str, after: i64, before: i64) -> R<Vec<HistoryItem>> {
        Self::items_in(&self.db.lock().unwrap(), conv, after, before)
    }

    fn items_in(db: &Connection, conv: &str, after: i64, before: i64) -> R<Vec<HistoryItem>> {
        let mut tools: std::collections::HashMap<i64, Vec<HistoryItem>> = std::collections::HashMap::new();
        let mut st = db.prepare(
            "SELECT t.seq, t.kind, t.title, substr(COALESCE(t.output, ''), -2001), t.exit_code, m.agent FROM tool_calls t JOIN messages m ON m.conv=t.conv AND m.seq=t.seq WHERE t.conv=?1 AND t.seq>?2 AND t.seq<?3 ORDER BY t.ord",
        )?;
        for row in st.query_map(params![conv, after, before], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<i32>>(4)?, r.get::<_, Option<String>>(5)?))
        })? {
            let (seq, kind, title, output, exit_code, agent) = row?;
            let kind = match kind_of(&kind) {
                ToolKind::Command => ItemKind::Command,
                ToolKind::FileEdit => ItemKind::FileChange,
                ToolKind::Other => continue,
            };
            tools.entry(seq).or_default().push(HistoryItem { seq, role: Role::Assistant, agent: agent.as_deref().map(agent_of), kind, title, text: output, exit_code });
        }
        let mut out = vec![];
        let mut st = db.prepare("SELECT seq, role, text, agent, status FROM messages WHERE conv=?1 AND seq>?2 AND seq<?3 AND role!='notice' ORDER BY COALESCE(turn, seq), CASE WHEN turn IS NULL THEN 1 ELSE 0 END, seq")?;
        for row in st.query_map(params![conv, after, before], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, String>(4)?)))? {
            let (seq, role, text, agent, status) = row?;
            let role = role_of(&role);
            let agent = agent.as_deref().map(agent_of);
            out.extend(tools.remove(&seq).unwrap_or_default());
            let kind = if role == Role::User { ItemKind::Question } else { ItemKind::Answer };
            if !text.is_empty() || role == Role::User {
                out.push(HistoryItem { seq, role, agent, kind, title: String::new(), text, exit_code: None });
            }
            if role == Role::Assistant && status_of(&status) == MsgStatus::Error {
                out.push(HistoryItem { seq, role, agent, kind: ItemKind::Error, title: String::new(), text: "The answer ended with an error.".into(), exit_code: None });
            }
        }
        Ok(out)
    }

    pub fn folders(&self) -> R<HashSet<PathBuf>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare("SELECT DISTINCT folder FROM conversations")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| r.map(PathBuf::from)).collect()
    }

    /// Image files of deleted chats not removed yet.
    pub fn leftovers(&self) -> R<Vec<PathBuf>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare("SELECT path FROM leftover_files ORDER BY path")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0).map(PathBuf::from))?;
        rows.collect()
    }

    /// These left-over files are dealt with (removed, gone, or used by a chat again).
    pub fn drop_leftovers(&self, done: &[PathBuf]) -> R<()> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        for p in done {
            tx.execute("DELETE FROM leftover_files WHERE path=?1", [p.display().to_string()])?;
        }
        tx.commit()
    }

    pub fn images_in_use(&self) -> R<HashSet<PathBuf>> {
        self.check_fail("in_use")?;
        let db = self.db.lock().unwrap();
        let mut st = db.prepare("SELECT DISTINCT path FROM message_images")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| r.map(PathBuf::from)).collect()
    }

    /// Delete a conversation; returns its image files that no other conversation uses.
    /// None when there was no such conversation (deleted already).
    pub fn delete(&self, conv: &str) -> R<Option<Vec<PathBuf>>> {
        self.check_fail("delete")?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let paths: Vec<String> = {
            let mut st = tx.prepare("SELECT DISTINCT path FROM message_images WHERE conv=?1 ORDER BY path")?;
            let rows = st.query_map([conv], |r| r.get(0))?;
            rows.collect::<R<_>>()?
        };
        if tx.execute("DELETE FROM conversations WHERE id=?1", [conv])? == 0 {
            return Ok(None);
        }
        let mut free = vec![];
        for p in paths {
            let used: i64 = tx.query_row("SELECT COUNT(*) FROM message_images WHERE path=?1", [&p], |r| r.get(0))?;
            if used == 0 {
                // Remembered with the delete: removed by the cleanup, even after a crash.
                tx.execute("INSERT OR IGNORE INTO leftover_files(path) VALUES(?1)", [&p])?;
                free.push(PathBuf::from(p));
            }
        }
        tx.commit()?;
        self.ended.lock().unwrap().remove(conv);
        Ok(Some(free))
    }

    pub fn delete_all(&self) -> R<Vec<PathBuf>> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let paths: Vec<String> = {
            let mut st = tx.prepare("SELECT DISTINCT path FROM message_images ORDER BY path")?;
            let rows = st.query_map([], |r| r.get(0))?;
            rows.collect::<R<_>>()?
        };
        tx.execute("DELETE FROM conversations", [])?;
        for p in &paths {
            tx.execute("INSERT OR IGNORE INTO leftover_files(path) VALUES(?1)", [p])?;
        }
        tx.commit()?;
        Ok(paths.into_iter().map(PathBuf::from).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::ToolKind;
    use crate::config::AgentKind;

    const MARK: char = '\u{200b}';
    fn tok(n: u32) -> String {
        format!("[Image #{n}{MARK}]")
    }
    fn choice(agent: AgentKind) -> ConvChoice {
        ConvChoice { agent, model: Some("m1".into()), effort: Some("high".into()) }
    }
    fn mem() -> History {
        History::open_in_memory().unwrap()
    }

    #[test]
    fn with_no_session_the_whole_history_is_owed() {
        let h = History::open_in_memory().unwrap();
        let c = ConvChoice { agent: AgentKind::Claude, model: None, effort: None };
        h.begin_send("c", "/w", &c, "ROW-ONE", &[], 1).unwrap();
        h.begin_send("c", "/w", &c, "ROW-THREE", &[], 1).unwrap();
        // The old session saw rows 1-2 and owed (2,5); it is gone now.
        h.add_pending("c", AgentKind::Claude, 2, 5).unwrap();
        let p = h.begin_send_plan("c", "/w", &c, "q", &[], 2, false).unwrap();
        assert!(p.missed.iter().any(|i| i.text == "ROW-ONE"), "{:?}", p.missed);
    }

    #[test]
    fn an_accept_for_another_session_settles_nothing() {
        let h = History::open_in_memory().unwrap();
        let c = ConvChoice { agent: AgentKind::Claude, model: None, effort: None };
        h.begin_send("c", "/w", &c, "q", &[], 1).unwrap();
        h.set_session("c", AgentKind::Claude, "s-2").unwrap();
        h.add_pending("c", AgentKind::Claude, 0, 5).unwrap();
        h.accept("c", AgentKind::Claude, 2, "s-1", true).unwrap();
        assert_eq!(h.pending("c", AgentKind::Claude).unwrap(), vec![(0, 5)]);
        assert_eq!(h.session("c", AgentKind::Claude).unwrap(), Some(("s-2".into(), 0)));
    }

    #[test]
    fn a_later_entry_or_delete_has_a_higher_number() {
        let h = History::open_in_memory().unwrap();
        for id in ["a", "b"] {
            h.begin_send(id, "/w", &choice(AgentKind::Codex), "q", &[], 1).unwrap();
        }
        let first = h.summary("a").unwrap().unwrap().rev;
        let list = h.list("", 0, 9).unwrap();
        assert!(list.iter().all(|s| s.rev > first), "{first} {list:?}");
        let renamed = h.rename("a", "x").unwrap().unwrap().rev;
        assert!(list.iter().all(|s| s.rev < renamed));
        h.delete("a").unwrap().unwrap();
        let gone = h.stamp();
        assert!(gone > renamed);
        h.begin_send("a", "/w", &choice(AgentKind::Codex), "again", &[], 2).unwrap();
        assert!(h.summary("a").unwrap().unwrap().rev > gone, "the id used again");
    }

    #[test]
    fn running_chats_are_counted() {
        let h = mem();
        assert_eq!(h.running_count().unwrap(), 0);
        for id in ["a", "b"] {
            h.ensure_conversation(id, "/w", &choice(AgentKind::Codex), 1).unwrap();
            h.add_user(id, "q", &[], 2).unwrap();
            h.begin_answer(id, &choice(AgentKind::Codex), 3).unwrap();
        }
        assert_eq!(h.running_count().unwrap(), 2);
        let a = h.load("a").unwrap().unwrap().messages[1].seq;
        h.finish_answer("a", a, MsgStatus::Done, false, 4).unwrap();
        assert_eq!(h.running_count().unwrap(), 1);
    }

    #[test]
    fn a_call_is_found_by_its_answer_and_its_place_there() {
        let h = mem();
        let c = choice(AgentKind::Agy);
        let (_, a) = h.begin_send("c", "/w", &c, "q1", &[], 1).unwrap();
        h.add_tool("c", a, "x", ToolKind::Command, "one").unwrap();
        h.add_tool("c", a, "y", ToolKind::Command, "two").unwrap();
        let (_, b) = h.begin_send("c", "/w", &c, "q2", &[], 2).unwrap();
        h.add_tool("c", b, "z", ToolKind::Command, "three").unwrap();
        assert_eq!(["x", "y", "z", "gone"].map(|id| h.call_place("c", id).unwrap()), [Some((0, 0)), Some((0, 1)), Some((1, 0)), None]);
    }

    #[test]
    fn a_message_sent_during_an_answer_sits_after_its_question() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        h.add_user("c", "first question", &[], 2).unwrap();
        let a = h.begin_answer("c", &choice(AgentKind::Codex), 3).unwrap();
        h.append_answer("c", a, "the answer").unwrap();
        h.add_user_in_turn("c", "also this", &[PathBuf::from("/d/x.png")], a, Place(4, 1), Some("s-1"), 4).unwrap();
        h.end_answer("c", a, MsgStatus::Done).unwrap();
        let c = h.load("c").unwrap().unwrap();
        let shown: Vec<(&str, Role)> = c.messages.iter().map(|m| (m.text.as_str(), m.role)).collect();
        assert_eq!(shown, vec![("first question", Role::User), ("also this", Role::User), ("the answer", Role::Assistant)]);
        assert_eq!(c.messages[1].images, vec!["/d/x.png".to_string()]);
        assert_eq!(c.messages.iter().map(|m| m.at).collect::<Vec<_>>(), vec![None, Some(Place(4, 1)), None], "with its place in the answer");
        assert_eq!(c.messages[1].send_id.as_deref(), Some("s-1"));
        // The handoff reads the same order: the answer answers both.
        let items = h.items("c").unwrap();
        let texts: Vec<String> = items.iter().map(|i| format!("{i:?}")).collect();
        let at = |s: &str| texts.iter().position(|t| t.contains(s)).unwrap();
        assert!(at("first question") < at("also this") && at("also this") < at("the answer"), "{texts:?}");
    }

    #[test]
    fn an_answer_keeps_how_long_it_ran() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 10).unwrap();
        h.add_user("c", "q", &[], 11).unwrap();
        let a = h.begin_answer("c", &choice(AgentKind::Codex), 1000).unwrap();
        let running = h.load("c").unwrap().unwrap();
        assert_eq!(running.messages[1].elapsed_ms, None, "a running answer has no duration yet");
        h.finish_answer("c", a, MsgStatus::Done, false, 6500).unwrap();
        assert_eq!(h.load("c").unwrap().unwrap().messages[1].elapsed_ms, Some(5500));
        // The same through the one-write ending used by the recorder.
        h.add_user("c", "q2", &[], 7000).unwrap();
        let b = h.begin_answer("c", &choice(AgentKind::Codex), 7000).unwrap();
        h.finish_with_text("c", b, "x", MsgStatus::Interrupted, false, 7250).unwrap();
        assert_eq!(h.load("c").unwrap().unwrap().messages[3].elapsed_ms, Some(250));
    }

    #[test]
    fn loaded_tool_calls_carry_bounded_details() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 10).unwrap();
        h.add_user("c", "q", &[], 11).unwrap();
        let a = h.begin_answer("c", &choice(AgentKind::Codex), 12).unwrap();
        h.add_tool("c", a, "t1", ToolKind::Command, "ls -la").unwrap();
        h.finish_tool("c", a, "t1", "a\nb", Some(0), true).unwrap();
        let long_title = "x".repeat(UI_TITLE_MAX + 50);
        h.add_tool("c", a, "t2", ToolKind::Command, &long_title).unwrap();
        let long_out = format!("HEAD{}TAIL", "y".repeat(UI_OUTPUT_MAX));
        h.finish_tool("c", a, "t2", &long_out, Some(2), false).unwrap();
        h.add_tool("c", a, "t3", ToolKind::FileEdit, "src/a.rs").unwrap();
        let tools = h.load("c").unwrap().unwrap().messages[1].tools.clone();
        assert_eq!((tools[0].title.as_str(), tools[0].output.as_str(), tools[0].exit_code, tools[0].ok), ("ls -la", "a\nb", Some(0), Some(true)));
        assert!(!tools[0].cut);
        assert_eq!(tools[1].title.chars().count(), UI_TITLE_MAX);
        assert!(tools[1].output.ends_with("TAIL") && !tools[1].output.contains("HEAD") && tools[1].output.len() <= UI_OUTPUT_MAX);
        assert!(tools[1].cut);
        assert_eq!((tools[1].exit_code, tools[1].ok), (Some(2), Some(false)));
        assert_eq!((tools[2].output.as_str(), tools[2].ok), ("", None), "a call with no result yet");
    }

    #[test]
    fn roundtrip_conversation() {
        let h = mem();
        h.ensure_conversation("c1", "/w", &choice(AgentKind::Codex), 10).unwrap();
        let q = h.add_user("c1", &format!("look {}", tok(1)), &[PathBuf::from("/d/a.png")], 11).unwrap();
        let a = h.begin_answer("c1", &choice(AgentKind::Codex), 12).unwrap();
        h.append_answer("c1", a, "Hel").unwrap();
        h.append_answer("c1", a, "lo").unwrap();
        h.add_tool("c1", a, "t1", ToolKind::Command, "ls -la").unwrap();
        h.end_answer("c1", a, MsgStatus::Done).unwrap();
        let n = h.add_notice("c1", "switched:claude", Some(AgentKind::Claude), 13, None).unwrap();
        assert!(q < a && a < n);
        let c = h.load("c1").unwrap().unwrap();
        assert_eq!(c.folder, "/w");
        assert_eq!(c.choice, choice(AgentKind::Codex));
        let roles: Vec<Role> = c.messages.iter().map(|m| m.role).collect();
        assert_eq!(roles, vec![Role::User, Role::Assistant, Role::Notice]);
        assert_eq!(c.messages[0].images, vec!["/d/a.png".to_string()]);
        assert_eq!(c.messages[1].text, "Hello");
        assert_eq!(c.messages[1].agent, Some(AgentKind::Codex));
        assert_eq!(c.messages[1].model.as_deref(), Some("m1"));
        assert_eq!(c.messages[1].status, MsgStatus::Done);
        assert_eq!(c.messages[1].tools.len(), 1);
        assert_eq!(c.messages[2].text, "switched:claude");
    }

    #[test]
    fn a_switch_line_is_written_with_the_first_question_to_the_new_agent() {
        let h = mem();
        let texts = |h: &History| h.load("c").unwrap().unwrap().messages.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
        let (_, a) = h.begin_send("c", "/w", &choice(AgentKind::Claude), "one", &[], 1).unwrap();
        h.end_answer("c", a, MsgStatus::Done).unwrap();
        // Switching (even back and forth) writes nothing to the transcript.
        assert!(h.switch_choice("c", &choice(AgentKind::Agy)).unwrap());
        assert!(h.switch_choice("c", &choice(AgentKind::Codex)).unwrap());
        assert_eq!(texts(&h), vec!["one", ""]);
        assert!(!h.switch_choice("gone", &choice(AgentKind::Codex)).unwrap());
        // The question to the new agent brings the line, just before it.
        let (_, a) = h.begin_send("c", "/w", &choice(AgentKind::Codex), "two", &[], 2).unwrap();
        h.end_answer("c", a, MsgStatus::Done).unwrap();
        assert_eq!(texts(&h), vec!["one", "", "switched:codex", "two", ""]);
        // The same agent again, or back to the one that answered last: no line.
        h.begin_send("c", "/w", &choice(AgentKind::Codex), "three", &[], 3).unwrap();
        assert_eq!(texts(&h).iter().filter(|t| t.starts_with("switched:")).count(), 1);
    }

    #[test]
    fn rename_keeps_the_place_is_searchable_and_survives_a_new_question() {
        let h = mem();
        h.begin_send("a", "/w", &choice(AgentKind::Codex), "first question", &[], 1).unwrap();
        h.begin_send("b", "/w", &choice(AgentKind::Codex), "other", &[], 2).unwrap();
        let s = h.rename("a", "  Kế hoạch\n  mới\u{7}  ").unwrap().unwrap();
        assert_eq!((s.title.as_str(), s.updated_at), ("Kế hoạch mới", 1));
        assert_eq!(h.list("", 0, 9).unwrap().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["b", "a"], "a rename does not move the chat up");
        assert_eq!(h.list("ke hoach", 0, 9).unwrap().len(), 1);
        h.add_user("a", "second question", &[], 3).unwrap();
        assert_eq!(h.load("a").unwrap().unwrap().title, "Kế hoạch mới");
        assert_eq!(h.rename("a", &"é".repeat(80)).unwrap().unwrap().title.chars().count(), 60);
    }

    #[test]
    fn titles_read_before_a_rename_have_a_lower_revision() {
        let h = mem();
        h.begin_send("a", "/w", &choice(AgentKind::Codex), "old", &[], 1).unwrap();
        let before = h.summary("a").unwrap().unwrap();
        let after = h.rename("a", "new").unwrap().unwrap();
        assert!(after.title_rev > before.title_rev);
        assert_eq!(h.load("a").unwrap().unwrap().title_rev, after.title_rev);
        assert_eq!(h.list("", 0, 9).unwrap()[0].title_rev, after.title_rev);
    }

    #[test]
    fn an_empty_name_brings_back_the_automatic_title() {
        let h = mem();
        h.ensure_conversation("a", "/w", &choice(AgentKind::Agy), 1).unwrap();
        h.add_user("a", &tok(1), &[], 2).unwrap(); // an image only: no title from it
        h.add_user("a", "the question", &[], 3).unwrap();
        h.rename("a", "mine").unwrap();
        assert_eq!(h.rename("a", " \n ").unwrap().unwrap().title, "the question");
        assert_eq!(h.rename("gone", "x").unwrap(), None);
        // Sent into the running answer of an image-only question: it never named the chat.
        let (_, a) = h.begin_send("s", "/w", &choice(AgentKind::Codex), &tok(1), &[], 1).unwrap();
        h.add_user_in_turn("s", "steered", &[], a, Place::END, None, 2).unwrap();
        h.begin_send("s", "/w", &choice(AgentKind::Codex), "asked", &[], 3).unwrap();
        assert_eq!(h.summary("s").unwrap().unwrap().title, "asked");
        h.rename("s", "mine").unwrap();
        assert_eq!(h.rename("s", "").unwrap().unwrap().title, "asked");
    }

    #[test]
    fn title_from_first_question() {
        let h = mem();
        h.ensure_conversation("c1", "/w", &choice(AgentKind::Agy), 1).unwrap();
        let long = format!("{}  why   is this {}", tok(1), "x".repeat(80));
        h.add_user("c1", &long, &[], 2).unwrap();
        h.add_user("c1", "second question", &[], 3).unwrap();
        let t = &h.list("", 0, 10).unwrap()[0].title;
        assert!(t.starts_with("why is this xxx"), "{t}");
        assert!(t.ends_with('…'));
        assert_eq!(t.chars().count(), 61);
        assert!(!t.contains(MARK));
    }

    #[test]
    fn list_newest_first_and_pages() {
        let h = mem();
        for (i, id) in ["a", "b", "c"].iter().enumerate() {
            h.ensure_conversation(id, "/w", &choice(AgentKind::Agy), i as i64).unwrap();
            h.add_user(id, id, &[], 100 + i as i64).unwrap();
        }
        let ids: Vec<String> = h.list("", 0, 10).unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec!["c", "b", "a"]);
        let page: Vec<String> = h.list("", 1, 1).unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(page, vec!["b"]);
    }

    #[test]
    fn search_ignores_diacritics_and_case() {
        let h = mem();
        h.ensure_conversation("a", "/w", &choice(AgentKind::Agy), 1).unwrap();
        h.add_user("a", "Hội thoại về Đà Lạt", &[], 2).unwrap();
        h.ensure_conversation("b", "/w", &choice(AgentKind::Agy), 3).unwrap();
        h.add_user("b", "something else", &[], 4).unwrap();
        let a = h.begin_answer("b", &choice(AgentKind::Agy), 5).unwrap();
        h.append_answer("b", a, "Câu trả lời có chữ KIWI").unwrap();
        h.add_tool("b", a, "t", ToolKind::Command, "echo secretword").unwrap();
        h.finish_tool("b", a, "t", "secretword", Some(0), true).unwrap();
        let ids = |q: &str| h.list(q, 0, 10).unwrap().into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids("hoi THOAI"), vec!["a"]);
        assert_eq!(ids("da lat"), vec!["a"]);
        assert_eq!(ids("kiwi"), vec!["b"]);
        assert_eq!(ids("cau tra loi"), vec!["b"]);
        assert!(ids("secretword").is_empty(), "tool output is not searched");
    }

    #[test]
    fn search_wildcards_are_literal() {
        let h = mem();
        h.ensure_conversation("a", "/w", &choice(AgentKind::Agy), 1).unwrap();
        h.add_user("a", "rate 50%_x here", &[], 2).unwrap();
        h.ensure_conversation("b", "/w", &choice(AgentKind::Agy), 3).unwrap();
        h.add_user("b", "rate 50abx here", &[], 4).unwrap();
        let ids: Vec<String> = h.list("50%_x", 0, 10).unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec!["a"]);
    }

    #[test]
    fn tool_output_keeps_last_64k() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        let a = h.begin_answer("c", &choice(AgentKind::Codex), 2).unwrap();
        h.add_tool("c", a, "t", ToolKind::Command, "cat big").unwrap();
        let out = format!("{}END", "é".repeat(40_000));
        h.finish_tool("c", a, "t", &out, Some(0), true).unwrap();
        assert!(h.tool_output_len("c", a, "t").unwrap() <= 64 * 1024);
        let items = h.items("c").unwrap();
        let cmd = items.iter().find(|i| i.kind == ItemKind::Command).unwrap();
        assert!(cmd.text.ends_with("END"));
        assert_eq!(cmd.title, "cat big");
        assert_eq!(cmd.exit_code, Some(0));
    }

    #[test]
    fn a_loaded_conversation_never_carries_session_ids_or_call_ids() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        let a = h.begin_answer("c", &choice(AgentKind::Codex), 2).unwrap();
        h.set_session("c", AgentKind::Codex, "native-secret-id").unwrap();
        h.add_tool("c", a, "call-secret-id", ToolKind::Command, "ls").unwrap();
        h.finish_tool("c", a, "call-secret-id", "out", Some(0), true).unwrap();
        let json = serde_json::to_string(&h.load("c").unwrap().unwrap()).unwrap();
        assert!(!json.contains("native-secret-id") && !json.contains("call-secret-id"), "{json}");
    }

    #[test]
    fn interrupted_turns_are_closed_on_open() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("history.sqlite");
        {
            let h = History::open(&p).unwrap();
            h.ensure_conversation("c", "/w", &choice(AgentKind::Claude), 1).unwrap();
            h.add_user("c", "q", &[], 2).unwrap();
            let a = h.begin_answer("c", &choice(AgentKind::Claude), 3).unwrap();
            h.append_answer("c", a, "partial").unwrap();
            h.set_running("c", true).unwrap();
        }
        let h = History::open(&p).unwrap();
        let c = h.load("c").unwrap().unwrap();
        assert_eq!(c.messages[1].status, MsgStatus::Interrupted);
        assert_eq!(c.messages[1].text, "partial");
        assert!(!h.list("", 0, 10).unwrap()[0].running);
    }

    #[test]
    fn delete_returns_only_unshared_images() {
        let h = mem();
        h.ensure_conversation("a", "/w", &choice(AgentKind::Agy), 1).unwrap();
        h.add_user("a", "x", &[PathBuf::from("/d/shared.png"), PathBuf::from("/d/own.png")], 2).unwrap();
        h.ensure_conversation("b", "/w", &choice(AgentKind::Agy), 3).unwrap();
        h.add_user("b", "y", &[PathBuf::from("/d/shared.png")], 4).unwrap();
        assert_eq!(h.delete("a").unwrap(), Some(vec![PathBuf::from("/d/own.png")]));
        assert_eq!(h.delete("a").unwrap(), None, "already gone: nothing was deleted this time");
        assert!(h.load("a").unwrap().is_none());
        assert!(h.load("b").unwrap().is_some());
        assert_eq!(h.delete_all().unwrap(), vec![PathBuf::from("/d/shared.png")]);
        assert!(h.list("", 0, 10).unwrap().is_empty());
    }

    #[test]
    fn folders_and_images_in_use() {
        let h = mem();
        h.ensure_conversation("a", "/w1", &choice(AgentKind::Agy), 1).unwrap();
        h.ensure_conversation("b", "/w2", &choice(AgentKind::Agy), 2).unwrap();
        h.add_user("b", "y", &[PathBuf::from("/d/i.png")], 3).unwrap();
        assert_eq!(h.folders().unwrap(), [PathBuf::from("/w1"), PathBuf::from("/w2")].into_iter().collect());
        assert_eq!(h.images_in_use().unwrap(), [PathBuf::from("/d/i.png")].into_iter().collect());
    }

    #[test]
    fn sessions_per_agent() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        h.set_session("c", AgentKind::Codex, "th-1").unwrap();
        h.set_session("c", AgentKind::Claude, "s-9").unwrap();
        h.set_seen("c", AgentKind::Codex, 4).unwrap();
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("th-1".into(), 4)));
        assert_eq!(h.session("c", AgentKind::Claude).unwrap(), Some(("s-9".into(), 0)));
        h.set_session("c", AgentKind::Codex, "th-2").unwrap(); // same logical session, new id
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("th-2".into(), 4)));
        h.drop_session("c", AgentKind::Codex).unwrap();
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), None);
        assert_eq!(h.session("c", AgentKind::Agy).unwrap(), None);
    }


    #[test]
    fn tool_ids_are_per_answer() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        let a = h.begin_answer("c", &choice(AgentKind::Codex), 2).unwrap();
        h.add_tool("c", a, "t1", ToolKind::Command, "first").unwrap();
        h.finish_tool("c", a, "t1", "out-1", Some(0), true).unwrap();
        let b = h.begin_answer("c", &choice(AgentKind::Claude), 3).unwrap();
        h.add_tool("c", b, "t1", ToolKind::Command, "second").unwrap();
        h.finish_tool("c", b, "t1", "out-2", Some(1), false).unwrap();
        let cmds: Vec<(String, String)> = h.items("c").unwrap().into_iter().filter(|i| i.kind == ItemKind::Command).map(|i| (i.title, i.text)).collect();
        assert_eq!(cmds, vec![("first".into(), "out-1".into()), ("second".into(), "out-2".into())]);
    }

    #[test]
    fn notices_of_a_turn_come_before_its_answer() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        h.add_user("c", "q", &[], 2).unwrap();
        let a = h.begin_answer("c", &choice(AgentKind::Codex), 3).unwrap();
        h.add_notice("c", "context_moved", None, 4, Some(a)).unwrap();
        h.add_notice("c", "switched:claude", Some(AgentKind::Claude), 5, None).unwrap();
        let roles: Vec<(Role, String)> = h.load("c").unwrap().unwrap().messages.into_iter().map(|m| (m.role, m.text)).collect();
        assert_eq!(roles.iter().map(|r| r.0).collect::<Vec<_>>(), vec![Role::User, Role::Notice, Role::Assistant, Role::Notice]);
        assert_eq!(roles[1].1, "context_moved");
    }

    #[test]
    fn begin_send_writes_question_and_answer_together() {
        let h = mem();
        let (q, a) = h.begin_send("c", "/w", &choice(AgentKind::Codex), "hello", &[PathBuf::from("/d/a.png")], 5).unwrap();
        assert!(q < a);
        let c = h.load("c").unwrap().unwrap();
        assert!(c.running);
        assert_eq!(c.messages[0].text, "hello");
        assert_eq!(c.messages[1].status, MsgStatus::Running);
        assert_eq!(h.list("", 0, 9).unwrap()[0].title, "hello");
    }

    #[test]
    fn finish_answer_closes_the_turn_and_moves_the_chat_up() {
        let h = mem();
        let (_, a) = h.begin_send("old", "/w", &choice(AgentKind::Codex), "first", &[], 1).unwrap();
        h.begin_send("new", "/w", &choice(AgentKind::Codex), "second", &[], 2).unwrap();
        h.finish_answer("old", a, MsgStatus::Done, true, 10).unwrap();
        let l = h.list("", 0, 9).unwrap();
        assert_eq!(l[0].id, "old", "a reply finishing later moves its chat to the top");
        assert!(!l[0].running && l[0].unread);
        assert_eq!(h.load("old").unwrap().unwrap().messages[1].status, MsgStatus::Done);
    }

    #[test]
    fn list_icon_is_the_last_answering_agent() {
        let h = mem();
        let (_, a) = h.begin_send("c", "/w", &choice(AgentKind::Codex), "q", &[], 1).unwrap();
        h.finish_answer("c", a, MsgStatus::Done, false, 2).unwrap();
        h.set_choice("c", &choice(AgentKind::Claude)).unwrap();
        assert_eq!(h.list("", 0, 9).unwrap()[0].agent, AgentKind::Codex, "switching without asking keeps the icon");
    }

    #[test]
    fn items_since_reads_only_missed_items_and_output_tails() {
        let h = mem();
        let (_, a) = h.begin_send("c", "/w", &choice(AgentKind::Codex), "q1", &[], 1).unwrap();
        h.add_tool("c", a, "t", ToolKind::Command, "big").unwrap();
        h.finish_tool("c", a, "t", &format!("{}END", "x".repeat(50_000)), Some(0), true).unwrap();
        let (q2, _) = h.begin_send("c", "/w", &choice(AgentKind::Codex), "q2", &[], 2).unwrap();
        let since = h.items_since("c", a).unwrap();
        assert_eq!(since.iter().map(|i| i.seq).collect::<Vec<_>>(), vec![q2]);
        let all = h.items_since("c", 0).unwrap();
        let cmd = all.iter().find(|i| i.kind == ItemKind::Command).unwrap();
        assert!(cmd.text.chars().count() <= 2_001 && cmd.text.ends_with("END"), "only the tail is read");
    }

    #[test]
    fn search_ignores_decomposed_accents() {
        let h = mem();
        h.ensure_conversation("a", "/w", &choice(AgentKind::Agy), 1).unwrap();
        let a = h.begin_answer("a", &choice(AgentKind::Agy), 2).unwrap();
        h.append_answer("a", a, "ho\u{0302}\u{0323}").unwrap();
        h.append_answer("a", a, "i thoa\u{0323}i").unwrap();
        assert_eq!(h.list("hoi thoai", 0, 9).unwrap().len(), 1);
    }

    #[test]
    fn pending_handoff_per_agent() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        assert_eq!(h.pending("c", AgentKind::Claude).unwrap(), vec![]);
        h.add_pending("c", AgentKind::Claude, 9, 11).unwrap();
        h.add_pending("c", AgentKind::Claude, 3, 5).unwrap();
        assert_eq!(h.pending("c", AgentKind::Claude).unwrap(), vec![(3, 5), (9, 11)], "every gap is kept, oldest first");
        h.force_pending("c", AgentKind::Claude, 0, 5).unwrap();
        assert_eq!(h.pending("c", AgentKind::Claude).unwrap(), vec![(0, 5)]);
        h.clear_pending("c", AgentKind::Claude).unwrap();
        assert_eq!(h.pending("c", AgentKind::Claude).unwrap(), vec![]);
    }

    #[test]
    fn a_tool_seen_again_takes_its_new_title_and_kind() {
        let h = mem();
        let (_, a) = h.begin_send("c", "/w", &choice(AgentKind::Agy), "q", &[], 1).unwrap();
        h.add_tool("c", a, "t1", ToolKind::Other, "Working").unwrap();
        h.add_tool("c", a, "t1", ToolKind::Command, "make").unwrap();
        h.finish_tool("c", a, "t1", "BUILD-OK", None, true).unwrap();
        let cmds: Vec<_> = h.items("c").unwrap().into_iter().filter(|i| i.kind == ItemKind::Command).collect();
        assert_eq!(cmds.len(), 1);
        assert_eq!((cmds[0].title.as_str(), cmds[0].text.as_str()), ("make", "BUILD-OK"));
    }

    #[test]
    fn an_older_history_file_is_migrated() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("h.sqlite");
        {
            let db = Connection::open(&p).unwrap();
            db.execute_batch(
                "CREATE TABLE conversations(id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', title_fold TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, folder TEXT NOT NULL, agent TEXT NOT NULL, model TEXT, effort TEXT, running INTEGER NOT NULL DEFAULT 0, unread INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE messages(conv TEXT NOT NULL, seq INTEGER NOT NULL, role TEXT NOT NULL, text TEXT NOT NULL DEFAULT '', text_fold TEXT NOT NULL DEFAULT '', agent TEXT, model TEXT, effort TEXT, status TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY(conv, seq));
                 CREATE TABLE tool_calls(conv TEXT NOT NULL, seq INTEGER NOT NULL, call_id TEXT NOT NULL, ord INTEGER NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, output TEXT, exit_code INTEGER, ok INTEGER, PRIMARY KEY(conv, call_id));
                 INSERT INTO conversations(id, created_at, updated_at, folder, agent) VALUES('c', 1, 1, '/w', 'codex');
                 INSERT INTO messages(conv, seq, role, text, status, created_at) VALUES('c', 1, 'user', 'Old Câu hỏi', 'done', 1);
                 INSERT INTO messages(conv, seq, role, text, agent, status, created_at) VALUES('c', 2, 'assistant', 'old a', 'codex', 'done', 1);
                 INSERT INTO tool_calls(conv, seq, call_id, ord, kind, title, output) VALUES('c', 1, 't1', 0, 'command', 'ls', 'x');
                 INSERT INTO tool_calls(conv, seq, call_id, ord, kind, title, output) VALUES('c', 2, 'f1', 1, 'file_edit', '/w/a.md', '/w/a.md\n/w/b.md');
                 INSERT INTO tool_calls(conv, seq, call_id, ord, kind, title, output) VALUES('c', 2, 'f2', 2, 'file_edit', '/w/x_%', '/w/xYZ\n/w/q');",
            )
            .unwrap();
        }
        drop(History::open(&p).unwrap()); // opened twice: the upgrade runs once and changes nothing more
        let h = History::open(&p).unwrap();
        assert_eq!(h.load("c").unwrap().unwrap().messages[0].text, "Old Câu hỏi");
        assert_eq!(h.list("cau hoi", 0, 10).unwrap().len(), 1, "older text is searchable");
        let edit = h.items("c").unwrap().into_iter().find(|i| i.kind == ItemKind::FileChange).unwrap();
        assert_eq!((edit.title.as_str(), edit.text.as_str()), ("/w/a.md\n/w/b.md", ""), "an older Codex edit names every path");
        assert!(h.items("c").unwrap().iter().any(|i| i.title == "/w/x_%"), "a path is matched literally (no LIKE wildcards)");
        let a = h.begin_answer("c", &choice(AgentKind::Codex), 2).unwrap();
        h.add_tool("c", a, "t1", ToolKind::Command, "pwd").unwrap();
        assert_eq!(h.items("c").unwrap().iter().filter(|i| i.kind == ItemKind::Command).count(), 2, "same call id, two answers");
        h.add_notice("c", "n", None, 3, Some(a)).unwrap();
    }

    #[test]
    fn a_long_edit_title_never_stops_the_history_opening() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("h.sqlite");
        {
            let h = History::open(&p).unwrap();
            h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
            let a = h.begin_answer("c", &choice(AgentKind::Codex), 1).unwrap();
            let title = "/w/".to_string() + &"p".repeat(60_000);
            h.add_tool("c", a, "f1", ToolKind::FileEdit, &title).unwrap();
            h.finish_tool("c", a, "f1", "", Some(0), true).unwrap();
        }
        drop(History::open(&p).unwrap());
        assert!(History::open(&p).is_ok(), "opened twice");
    }

    #[test]
    fn folds_written_by_an_older_build_are_rebuilt_once() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("h.sqlite");
        {
            let h = History::open(&p).unwrap();
            h.begin_send("c", "/w", &choice(AgentKind::Codex), "Cau hoi", &[], 1).unwrap();
        }
        {
            // An older fold kept the decomposed accents, and the file says version 2.
            let db = Connection::open(&p).unwrap();
            db.execute_batch("UPDATE messages SET text='Câu hỏi', text_fold='ca\u{0302}u ho\u{0309}i'; UPDATE conversations SET title='x', title_fold='x'; UPDATE meta SET value='2' WHERE key='schema_version';").unwrap();
            db.execute("UPDATE messages SET text=?1, text_fold=?2", params!["Ca\u{0302}u ho\u{0309}i", "ca\u{0302}u ho\u{0309}i"]).unwrap();
        }
        let h = History::open(&p).unwrap();
        assert_eq!(h.list("cau hoi", 0, 10).unwrap().len(), 1);
    }

    #[test]
    fn finish_with_text_writes_everything_or_nothing() {
        let h = mem();
        let (_, a) = h.begin_send("c", "/w", &choice(AgentKind::Codex), "q", &[], 1).unwrap();
        h.fail_writes(true);
        assert!(h.finish_with_text("c", a, " end", MsgStatus::Done, true, 5).is_err());
        h.fail_writes(false);
        let c = h.load("c").unwrap().unwrap();
        assert_eq!(c.messages[1].status, MsgStatus::Running);
        assert!(c.running);
        h.finish_with_text("c", a, " end", MsgStatus::Done, true, 5).unwrap();
        let c = h.load("c").unwrap().unwrap();
        assert_eq!((c.messages[1].text.as_str(), c.messages[1].status, c.running), (" end", MsgStatus::Done, false));
    }

    #[test]
    fn choice_running_unread() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        h.set_choice("c", &choice(AgentKind::Claude)).unwrap();
        h.set_running("c", true).unwrap();
        h.set_unread("c", true).unwrap();
        let s = &h.list("", 0, 10).unwrap()[0];
        assert!(s.running && s.unread);
        assert_eq!(s.agent, AgentKind::Claude);
        assert_eq!(h.load("c").unwrap().unwrap().choice.agent, AgentKind::Claude);
    }

    fn sample(used: u64, window: Option<u64>) -> crate::agent::telemetry::ContextSample {
        crate::agent::telemetry::ContextSample { used, window, compact_threshold: Some(150), model: Some("m".into()) }
    }

    #[test]
    fn sessions_v3_migrates_to_v4_keeping_rows() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("h.sqlite");
        {
            let h = History::open(&p).unwrap();
            h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
            h.set_session("c", AgentKind::Codex, "th-1").unwrap();
            h.set_seen("c", AgentKind::Codex, 7).unwrap();
        }
        {
            // A phase 3 file: no context columns, version 3.
            let db = Connection::open(&p).unwrap();
            db.execute_batch(
                "ALTER TABLE sessions RENAME TO s_old;
                 CREATE TABLE sessions(conv TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, agent TEXT NOT NULL,
                   native_id TEXT NOT NULL, seen INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(conv, agent));
                 INSERT INTO sessions(conv, agent, native_id, seen) SELECT conv, agent, native_id, seen FROM s_old;
                 DROP TABLE s_old;
                 UPDATE meta SET value='3' WHERE key='schema_version';",
            )
            .unwrap();
        }
        let h = History::open(&p).unwrap();
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("th-1".into(), 7)));
        assert_eq!(h.context("c", AgentKind::Codex).unwrap().map(|c| (c.used, c.window, c.at)), Some((0, 0, 0)));
        assert!(h.set_context("c", AgentKind::Codex, &sample(10, Some(100)), false, 5).unwrap());
        drop(h);
        let db = Connection::open(&p).unwrap();
        let v: String = db.query_row("SELECT value FROM meta WHERE key='schema_version'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "4");
    }

    #[test]
    fn context_roundtrip_per_agent() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        h.set_session("c", AgentKind::Codex, "a").unwrap();
        h.set_session("c", AgentKind::Claude, "b").unwrap();
        assert!(h.set_context("c", AgentKind::Codex, &sample(40, Some(200)), false, 9).unwrap());
        assert!(h.set_context("c", AgentKind::Claude, &sample(900, None), true, 11).unwrap());
        let x = h.context("c", AgentKind::Codex).unwrap().unwrap();
        assert_eq!((x.used, x.window, x.compact_threshold, x.compacted, x.at), (40, 200, Some(150), false, 9));
        let y = h.context("c", AgentKind::Claude).unwrap().unwrap();
        assert_eq!((y.used, y.window, y.compacted, y.at, y.agent), (900, 0, true, 11, AgentKind::Claude));
        h.set_compacted("c", AgentKind::Claude, false).unwrap();
        assert!(!h.context("c", AgentKind::Claude).unwrap().unwrap().compacted);
        assert_eq!(h.context("c", AgentKind::Agy).unwrap(), None);
    }

    #[test]
    fn a_new_reading_replaces_window_and_threshold_even_when_they_are_gone() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        h.set_session("c", AgentKind::Codex, "a").unwrap();
        assert!(h.set_context("c", AgentKind::Codex, &sample(40, Some(200)), false, 9).unwrap());
        let before = h.context("c", AgentKind::Codex).unwrap().unwrap();
        assert_eq!((before.window, before.compact_threshold), (200, Some(150)));
        // Auto-compaction switched off, and a model whose window is not known: both are unknown now.
        let mut none = sample(50, None);
        none.compact_threshold = None;
        assert!(h.set_context("c", AgentKind::Codex, &none, false, 10).unwrap());
        let after = h.context("c", AgentKind::Codex).unwrap().unwrap();
        assert_eq!((after.used, after.window, after.compact_threshold), (50, 0, None));
    }

    #[test]
    fn set_context_without_session_row_returns_false() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        assert!(!h.set_context("c", AgentKind::Codex, &sample(1, None), false, 1).unwrap());
        assert_eq!(h.context("c", AgentKind::Codex).unwrap(), None);
    }

    #[test]
    fn reset_session_clears_context() {
        let h = mem();
        h.ensure_conversation("c", "/w", &choice(AgentKind::Codex), 1).unwrap();
        h.set_session("c", AgentKind::Codex, "a").unwrap();
        h.set_context("c", AgentKind::Codex, &sample(40, Some(200)), true, 9).unwrap();
        h.reset_session("c", AgentKind::Codex, 3).unwrap();
        assert_eq!(h.context("c", AgentKind::Codex).unwrap(), None);
        // A new session starts from an empty context, not the old numbers.
        h.set_session("c", AgentKind::Codex, "b").unwrap();
        assert_eq!(h.context("c", AgentKind::Codex).unwrap().map(|c| (c.used, c.compacted)), Some((0, false)));
    }
}
