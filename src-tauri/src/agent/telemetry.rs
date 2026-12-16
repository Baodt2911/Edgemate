//! What an agent session reports besides the turn's events: how full its context is, that it
//! compacted, and rate-limit data. It has its own channel (one per process, living as long as the
//! process) and never passes through `ui_event`: the dock gets only what the recorder and the quota
//! store decide to show.
use crate::config::AgentKind;
use std::sync::Arc;
use tokio::sync::mpsc;

/// One reading of the context in use.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextSample {
    pub used: u64,
    pub window: Option<u64>,
    pub compact_threshold: Option<u64>,
    pub model: Option<String>,
}

/// Where rate-limit numbers came from (the quota store reads each its own way).
#[derive(Clone, Debug, PartialEq)]
pub enum RateSource {
    /// `rate_limit_info` of a Claude `rate_limit_event`.
    ClaudeEvent(serde_json::Value),
    /// The params of Codex's `account/rateLimits/updated`.
    CodexPush(serde_json::Value),
    /// Codex says limits changed: read them again.
    CodexReread,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Telemetry {
    Context(ContextSample),
    /// The agent compacted its context.
    Compacted,
    RateLimit(RateSource),
    /// An event that came while no turn runs (a background command or subagent ending later).
    Idle(super::AgentEvent),
}

/// A telemetry item tagged with the chat and agent whose process sent it.
#[derive(Clone, Debug, PartialEq)]
pub struct TelemetryMsg {
    pub conv_id: String,
    pub agent: AgentKind,
    pub item: Telemetry,
}

pub type TelemetryTx = mpsc::UnboundedSender<Telemetry>;
pub type TelemetrySink = Arc<dyn Fn(TelemetryMsg) + Send + Sync>;

/// A sender whose items go nowhere (probes, tests, direct `spawn`).
pub fn discard() -> TelemetryTx {
    let (tx, _rx) = mpsc::unbounded_channel();
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discard_accepts_and_drops() {
        let tx = discard();
        assert!(tx.send(Telemetry::Compacted).is_err(), "nobody listens");
    }
}
