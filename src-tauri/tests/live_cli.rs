//! Checks against the real CLIs installed on this machine. Ignored by default; run with
//! `cargo test --test live_cli -- --ignored --nocapture`. The catalog check sends no prompt.
use edgemate_lib::agent::catalog::{fetch, CatalogStatus};
use edgemate_lib::agent::launch::default_spec;
use edgemate_lib::config::AgentKind;
use std::time::Duration;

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
