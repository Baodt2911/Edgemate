//! How an agent CLI is launched (shared by every backend).
use super::acp::StartError;
use crate::config::AgentKind;
use std::path::PathBuf;

/// The CLI to start for an agent: program (looked up like a shell would), arguments, extra env.
#[derive(Clone, Debug, PartialEq)]
pub struct LaunchSpec {
    pub kind: AgentKind,
    pub program: String,
    pub args: Vec<String>,
    pub envs: Vec<(String, String)>,
}

/// The official CLI and protocol flags for each agent (permissions fully automatic).
pub fn default_spec(kind: AgentKind) -> LaunchSpec {
    let (program, args): (&str, &[&str]) = match kind {
        AgentKind::Agy => ("agy", &["acp", "--dangerously-skip-permissions"]),
        AgentKind::Codex => ("codex", &["app-server"]),
        AgentKind::Claude => (
            "claude",
            &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-mode", "bypassPermissions"],
        ),
    };
    LaunchSpec { kind, program: program.into(), args: args.iter().map(|s| s.to_string()).collect(), envs: vec![] }
}

/// Look in PATH plus the usual per-user bin dirs (apps started from the desktop menu
/// often get a PATH without ~/.local/bin).
pub fn find_program(p: &str) -> Option<PathBuf> {
    let path = PathBuf::from(p);
    if path.components().count() > 1 {
        return path.is_file().then_some(path);
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
    if let Some(h) = dirs::home_dir() {
        dirs.extend([h.join(".local/bin"), h.join(".cargo/bin"), h.join(".npm-global/bin"), h.join("bin")]);
    }
    dirs.extend([PathBuf::from("/usr/local/bin"), PathBuf::from("/opt/homebrew/bin")]);
    dirs.into_iter().map(|d| d.join(p)).find(|f| f.is_file())
}

/// Program and arguments to launch. On Linux the agent is started through `setpriv --pdeathsig KILL`
/// so it is killed by the kernel whenever Edgemate exits, however it exits (signal, crash, a
/// cleanup that ran out of time).
pub fn launch_parts(args: &[String], program: PathBuf, guard: Option<PathBuf>) -> (PathBuf, Vec<String>) {
    match guard {
        Some(g) => {
            let mut a: Vec<String> = vec!["--pdeathsig".into(), "KILL".into(), "--".into(), program.display().to_string()];
            a.extend(args.iter().cloned());
            (g, a)
        }
        None => (program, args.to_vec()),
    }
}

fn death_guard() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        find_program("setpriv")
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The program and arguments to actually exec for `spec`.
pub fn resolve(spec: &LaunchSpec) -> Result<(PathBuf, Vec<String>), StartError> {
    let program = find_program(&spec.program).ok_or(StartError::NotFound)?;
    Ok(launch_parts(&spec.args, program, death_guard()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_specs_use_official_clis() {
        let agy = default_spec(AgentKind::Agy);
        assert_eq!((agy.program.as_str(), agy.args.clone()), ("agy", vec!["acp".to_string(), "--dangerously-skip-permissions".into()]));
        let codex = default_spec(AgentKind::Codex);
        assert_eq!((codex.program.as_str(), codex.args.clone()), ("codex", vec!["app-server".to_string()]));
        let claude = default_spec(AgentKind::Claude);
        assert_eq!(claude.program, "claude");
        assert_eq!(
            claude.args,
            ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-mode", "bypassPermissions"]
        );
        assert_eq!((agy.kind, codex.kind, claude.kind), (AgentKind::Agy, AgentKind::Codex, AgentKind::Claude));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn agents_die_with_edgemate_on_linux() {
        let args = vec!["acp".to_string()];
        let (prog, args) = launch_parts(&args, PathBuf::from("/usr/bin/agy"), Some(PathBuf::from("/usr/bin/setpriv")));
        assert_eq!(prog, PathBuf::from("/usr/bin/setpriv"));
        assert_eq!(args, ["--pdeathsig", "KILL", "--", "/usr/bin/agy", "acp"]);
    }

    #[test]
    fn without_a_guard_the_agent_runs_directly() {
        let args = vec!["acp".to_string()];
        let (prog, args) = launch_parts(&args, PathBuf::from("/usr/bin/agy"), None);
        assert_eq!(prog, PathBuf::from("/usr/bin/agy"));
        assert_eq!(args, ["acp"]);
    }

    #[test]
    fn missing_program_is_not_found() {
        let spec = LaunchSpec { kind: AgentKind::Codex, program: "codex-does-not-exist".into(), args: vec![], envs: vec![] };
        assert_eq!(resolve(&spec).err(), Some(StartError::NotFound));
    }
}
