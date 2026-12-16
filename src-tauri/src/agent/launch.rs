//! How an agent CLI is launched (shared by every backend).
use super::acp::StartError;
use crate::config::{AgentKind, PermissionMode};
use crate::platform::Os;
use std::path::{Path, PathBuf};

/// The CLI to start for an agent: program (looked up like a shell would), arguments, extra env.
#[derive(Clone, Debug, PartialEq)]
pub struct LaunchSpec {
    pub kind: AgentKind,
    pub program: String,
    pub args: Vec<String>,
    pub envs: Vec<(String, String)>,
    /// The session's permission mode: in its flags (Claude, agy), its `thread/start` (Codex), and
    /// whether a permission request is answered by itself or waits for the user.
    pub permission: PermissionMode,
}

/// The official CLI and protocol flags for each agent, with Full access (what Edgemate always ran).
/// Probes (catalog, quota) and anything that runs no tool use it; chats start with `spec_for`.
pub fn default_spec(kind: AgentKind) -> LaunchSpec {
    full_spec(kind)
}

/// The CLI and flags for `kind` in permission mode `mode`. Checked against Claude 2.1.348
/// (`--permission-mode manual|acceptEdits|auto|bypassPermissions`; `--permission-prompt-tool stdio`
/// sends what would prompt to this host as `can_use_tool` control requests — verified live;
/// `--permission-prompts host` alone denies them), agy 1.5.31 (without
/// `--dangerously-skip-permissions` it asks with ACP `session/request_permission`) and Codex
/// 0.178.0 (its mode goes in `thread/start`: `codex_permission_params`).
pub fn spec_for(kind: AgentKind, mode: PermissionMode) -> LaunchSpec {
    let mut spec = full_spec(kind);
    spec.permission = mode;
    match kind {
        // Every Claude session can change mode while it lives (`set_permission_mode`, Full access
        // included thanks to `--allow-dangerously-skip-permissions`) and sends what would prompt
        // here (`--permission-prompt-tool stdio`); it starts in `mode`.
        AgentKind::Claude => {
            let at = spec.args.iter().position(|a| a == "bypassPermissions").expect("claude's mode flag");
            spec.args[at] = claude_mode_name(mode).into();
            spec.args.extend(["--permission-prompt-tool", "stdio", "--allow-dangerously-skip-permissions"].map(String::from));
        }
        // agy always asks; in Full access Edgemate answers for the user, so a live session can
        // change mode without a restart.
        AgentKind::Agy => spec.args.retain(|a| a != "--dangerously-skip-permissions"),
        AgentKind::Codex => {}
    }
    spec
}

/// Claude's `--permission-mode` / `set_permission_mode` name for a mode (verified live, 2.1.348).
pub fn claude_mode_name(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Ask => "manual",
        PermissionMode::AcceptEdits => "acceptEdits",
        PermissionMode::ApproveForMe => "auto",
        PermissionMode::Full => "bypassPermissions",
    }
}

/// agy's ACP `mode` config option for a mode (1.5.31: `default`, `accept-edits`, `plan`).
pub fn agy_mode_id(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::AcceptEdits => "accept-edits",
        _ => "default",
    }
}

/// Codex `turn/start` overrides for a mode (`TurnStartParams` at rust-v0.178.0: approval policy,
/// reviewer and `SandboxPolicy` objects), so a live thread changes mode from its next turn.
pub fn codex_turn_params(mode: PermissionMode) -> serde_json::Value {
    let t = codex_permission_params(mode);
    let sandbox = match t["sandbox"].as_str() {
        Some("read-only") => "readOnly",
        Some("workspace-write") => "workspaceWrite",
        _ => "dangerFullAccess",
    };
    let mut v = serde_json::json!({ "approvalPolicy": t["approvalPolicy"], "sandboxPolicy": { "type": sandbox } });
    if let Some(r) = t.get("approvalsReviewer") {
        v["approvalsReviewer"] = r.clone();
    }
    v
}

/// Codex app-server `thread/start` fields for a mode (`app-server-protocol` v2 at rust-v0.178.0:
/// `SandboxMode`, `AskForApproval`, `ApprovalsReviewer`).
pub fn codex_permission_params(mode: PermissionMode) -> serde_json::Value {
    match mode {
        PermissionMode::Full => serde_json::json!({ "sandbox": "danger-full-access", "approvalPolicy": "never" }),
        // `approvalsReviewer: user`: eligible accounts would otherwise default to automatic review.
        PermissionMode::Ask => serde_json::json!({ "sandbox": "read-only", "approvalPolicy": "untrusted", "approvalsReviewer": "user" }),
        // Edits inside the workspace go ahead (workspace-write); any command not known safe asks.
        PermissionMode::AcceptEdits => serde_json::json!({ "sandbox": "workspace-write", "approvalPolicy": "untrusted", "approvalsReviewer": "user" }),
        PermissionMode::ApproveForMe => serde_json::json!({ "sandbox": "workspace-write", "approvalPolicy": "on-request", "approvalsReviewer": "auto_review" }),
    }
}

fn full_spec(kind: AgentKind) -> LaunchSpec {
    let (program, args): (&str, &[&str]) = match kind {
        AgentKind::Agy => ("agy", &["acp", "--dangerously-skip-permissions"]),
        AgentKind::Codex => ("codex", &["app-server"]),
        AgentKind::Claude => (
            "claude",
            &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-mode", "bypassPermissions"],
        ),
    };
    LaunchSpec { permission: Default::default(), kind, program: program.into(), args: args.iter().map(|s| s.to_string()).collect(), envs: vec![] }
}

/// The CLI started only to read its catalog (models, commands, skills): it never gets a prompt,
/// so it is started without the automatic-permission flags a chat uses.
pub fn probe_spec(kind: AgentKind) -> LaunchSpec {
    let mut s = default_spec(kind);
    let mut out = Vec::with_capacity(s.args.len());
    let mut it = s.args.drain(..);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dangerously-skip-permissions" => {}
            "--permission-mode" => {
                it.next();
            }
            _ => out.push(a),
        }
    }
    drop(it);
    s.args = out;
    s
}

/// Candidate file names for a CLI on `os` (Windows checks `.exe`, `.cmd`, `.bat` in order).
pub fn program_names(os: Os, name: &str) -> Vec<String> {
    match os {
        Os::Windows => {
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".exe") || lower.ends_with(".cmd") || lower.ends_with(".bat") {
                vec![name.to_string()]
            } else {
                vec![format!("{name}.exe"), format!("{name}.cmd"), format!("{name}.bat")]
            }
        }
        Os::Linux | Os::MacOs => vec![name.to_string()],
    }
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// First executable match across `dirs` (in order) and `names` (in order).
pub fn find_in(dirs: &[PathBuf], names: &[String]) -> Option<PathBuf> {
    for d in dirs {
        for n in names {
            let cand = d.join(n);
            if is_executable(&cand) {
                return Some(cand);
            }
        }
    }
    None
}

fn parse_node_version(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Sort nvm version folder names numerically by `(major, minor, patch)` descending; unparsable names are dropped.
pub fn sort_node_versions(names: &[String]) -> Vec<String> {
    let mut parsed: Vec<((u32, u32, u32), String)> = names
        .iter()
        .filter_map(|n| parse_node_version(n).map(|v| (v, n.clone())))
        .collect();
    parsed.sort_by(|a, b| b.0.cmp(&a.0));
    parsed.into_iter().map(|(_, n)| n).collect()
}

/// Extra directories searched after `PATH` for `name` on `os`.
/// Where Node version managers put globally installed CLIs (`npm install -g`): nvm (the default
/// alias first, then newest), fnm, Volta, Bun and pnpm.
fn node_manager_dirs(h: &Path, list: &dyn Fn(&Path) -> Vec<String>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let nvm_root = h.join(".nvm/versions/node");
    let mut versions = sort_node_versions(&list(&nvm_root));
    if let Ok(raw) = std::fs::read_to_string(h.join(".nvm/alias/default")) {
        let alias = raw.trim();
        if !alias.is_empty() {
            let with_v = if alias.starts_with('v') { alias.to_string() } else { format!("v{alias}") };
            let prefix = format!("{with_v}.");
            if let Some(pos) = versions.iter().position(|v| v == alias || v == &with_v || v.starts_with(&prefix)) {
                let def = versions.remove(pos);
                versions.insert(0, def);
            }
        }
    }
    for v in versions {
        dirs.push(nvm_root.join(v).join("bin"));
    }
    dirs.extend([
        h.join(".local/share/fnm/aliases/default/bin"),
        h.join(".fnm/aliases/default/bin"),
        h.join(".volta/bin"),
        h.join(".bun/bin"),
        h.join(".local/share/pnpm"),
    ]);
    dirs
}

pub fn extra_dirs(
    os: Os,
    env: &dyn Fn(&str) -> Option<String>,
    home: Option<PathBuf>,
    name: &str,
    list: &dyn Fn(&Path) -> Vec<String>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    match os {
        Os::Linux => {
            if let Some(h) = home {
                dirs.extend([h.join(".local/bin"), h.join(".cargo/bin"), h.join(".npm-global/bin"), h.join("bin")]);
                // A desktop launch often has a PATH without the version manager's Node (nvm, fnm, ...).
                dirs.extend(node_manager_dirs(&h, list));
            }
            dirs.extend([PathBuf::from("/usr/local/bin"), PathBuf::from("/opt/homebrew/bin")]);
        }
        Os::Windows => {
            if let Some(v) = env("APPDATA").filter(|s| !s.is_empty()) {
                dirs.push(PathBuf::from(v).join("npm"));
            }
            if let Some(v) = env("USERPROFILE").filter(|s| !s.is_empty()) {
                dirs.push(PathBuf::from(&v).join(".local").join("bin"));
                dirs.push(PathBuf::from(v).join("scoop").join("shims"));
            }
            if let Some(v) = env("LOCALAPPDATA").filter(|s| !s.is_empty()) {
                dirs.push(PathBuf::from(&v).join("Microsoft").join("WinGet").join("Links"));
                let programs = PathBuf::from(v).join("Programs");
                let needle = name.to_ascii_lowercase();
                for sub in list(&programs) {
                    let low = sub.to_ascii_lowercase();
                    if (!needle.is_empty() && low.contains(&needle)) || low.contains("antigravity") {
                        dirs.push(programs.join(sub).join("bin"));
                    }
                }
            }
        }
        Os::MacOs => {
            if let Some(h) = home {
                dirs.extend([h.join(".local/bin"), h.join(".cargo/bin"), h.join(".npm-global/bin"), h.join("bin")]);
                dirs.extend(node_manager_dirs(&h, list));
                dirs.extend([h.join("Library/Application Support/fnm/aliases/default/bin"), h.join("Library/pnpm")]);
            }
            dirs.extend([PathBuf::from("/usr/local/bin"), PathBuf::from("/opt/homebrew/bin")]);
        }
    }
    dirs
}

fn list_dir_names(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
}

/// Look in PATH plus the usual per-user bin dirs (apps started from the desktop menu
/// often get a PATH without ~/.local/bin).
/// Always returns an absolute path: relative or empty PATH entries are skipped, because the
/// child starts in another folder (the chat folder, or the temp dir for sign-in) and a relative
/// name would resolve there instead of where it was checked.
pub fn find_program(p: &str) -> Option<PathBuf> {
    let path = PathBuf::from(p);
    if path.components().count() > 1 {
        return (path.is_absolute() && is_executable(&path)).then_some(path);
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    if let Some(cached) = super::login_path::cached() {
        dirs.extend(absolute_dirs(&cached));
    }
    if let Some(v) = std::env::var_os("PATH") {
        dirs.extend(absolute_dirs(&v));
    }
    let os = Os::current();
    dirs.extend(extra_dirs(os, &|k| std::env::var(k).ok(), dirs::home_dir(), p, &list_dir_names).into_iter().filter(|d| d.is_absolute()));
    find_in(&dirs, &program_names(os, p))
}

/// The absolute entries of a PATH-style list, in order (relative and empty entries dropped).
pub fn absolute_dirs(list: &std::ffi::OsStr) -> Vec<PathBuf> {
    std::env::split_paths(list).filter(|d| d.is_absolute()).collect()
}

/// `list` without its relative and empty entries, for the PATH a child inherits. Never empty
/// (an empty PATH means "search the current folder" to a Unix shell): when nothing absolute is
/// left, the system folders.
pub fn absolute_path_list(list: &std::ffi::OsStr) -> std::ffi::OsString {
    let dirs: Vec<PathBuf> = absolute_dirs(list).into_iter().filter(|d| std::env::join_paths([d]).is_ok()).collect();
    match std::env::join_paths(&dirs) {
        Ok(p) if !dirs.is_empty() => p,
        _ => fallback_path(),
    }
}

fn fallback_path() -> std::ffi::OsString {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).filter(|r| r.is_absolute()).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        std::env::join_paths([root.join("System32"), root.clone()]).unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        std::ffi::OsString::from("/usr/local/bin:/usr/bin:/bin")
    }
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
    fn probes_start_without_automatic_permissions() {
        for k in [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude] {
            let p = probe_spec(k);
            assert!(!p.args.iter().any(|a| a.contains("permission")), "{k:?}: {:?}", p.args);
            assert_eq!(p.program, default_spec(k).program);
        }
        assert_eq!(probe_spec(AgentKind::Agy).args, vec!["acp".to_string()]);
        assert!(probe_spec(AgentKind::Claude).args.contains(&"stream-json".to_string()));
    }

    #[test]
    fn each_permission_mode_gives_its_flags() {
        use crate::config::PermissionMode::*;
        for k in [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy] {
            assert_eq!(spec_for(k, Full).permission, Full);
        }
        let claude = |m| spec_for(AgentKind::Claude, m).args;
        let mode = |m| {
            let a = claude(m);
            let i = a.iter().position(|x| x == "--permission-mode").unwrap();
            a[i + 1].clone()
        };
        assert_eq!((mode(Ask), mode(AcceptEdits), mode(ApproveForMe), mode(Full)), ("manual".into(), "acceptEdits".into(), "auto".into(), "bypassPermissions".into()));
        // Verified live with claude 2.1.348: `--permission-prompt-tool stdio` sends `can_use_tool`
        // here (`--permission-prompts host` alone denies silently), and
        // `--allow-dangerously-skip-permissions` lets a live session switch to bypassPermissions.
        for m in [Ask, AcceptEdits, ApproveForMe, Full] {
            let a = claude(m);
            assert!(a.windows(2).any(|w| w[0] == "--permission-prompt-tool" && w[1] == "stdio"), "{a:?}");
            assert!(a.contains(&"--allow-dangerously-skip-permissions".to_string()));
            assert!(!spec_for(AgentKind::Agy, m).args.contains(&"--dangerously-skip-permissions".to_string()), "agy always asks; Edgemate answers in Full");
        }
        assert_eq!(spec_for(AgentKind::Codex, Ask).args, default_spec(AgentKind::Codex).args, "codex takes its mode in thread/turn params");
        assert_eq!((agy_mode_id(Ask), agy_mode_id(AcceptEdits), agy_mode_id(Full)), ("default", "accept-edits", "default"));
        assert_eq!(codex_turn_params(Full), serde_json::json!({ "approvalPolicy": "never", "sandboxPolicy": { "type": "dangerFullAccess" } }));
        assert_eq!(codex_turn_params(Ask), serde_json::json!({ "approvalPolicy": "untrusted", "sandboxPolicy": { "type": "readOnly" }, "approvalsReviewer": "user" }));
    }

    #[test]
    fn codex_thread_params_per_mode() {
        use crate::config::PermissionMode::*;
        let p = |m| codex_permission_params(m);
        assert_eq!(p(Full), serde_json::json!({ "sandbox": "danger-full-access", "approvalPolicy": "never" }));
        // The user answers (eligible accounts would otherwise default to Codex's automatic review).
        assert_eq!(p(Ask), serde_json::json!({ "sandbox": "read-only", "approvalPolicy": "untrusted", "approvalsReviewer": "user" }));
        assert_eq!(p(AcceptEdits), serde_json::json!({ "sandbox": "workspace-write", "approvalPolicy": "untrusted", "approvalsReviewer": "user" }));
        assert_eq!(p(ApproveForMe), serde_json::json!({ "sandbox": "workspace-write", "approvalPolicy": "on-request", "approvalsReviewer": "auto_review" }));
    }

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
        let spec = LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "codex-does-not-exist".into(), args: vec![], envs: vec![] };
        assert_eq!(resolve(&spec).err(), Some(StartError::NotFound));
    }

    #[test]
    fn windows_tries_exe_cmd_bat_in_order() {
        use crate::platform::Os;
        assert_eq!(program_names(Os::Windows, "claude"), vec!["claude.exe", "claude.cmd", "claude.bat"]);
    }

    #[test]
    fn unix_tries_the_bare_name() {
        use crate::platform::Os;
        assert_eq!(program_names(Os::Linux, "claude"), vec!["claude"]);
        assert_eq!(program_names(Os::MacOs, "claude"), vec!["claude"]);
    }

    #[test]
    fn absolute_dirs_drops_relative_and_empty_entries() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let abs = std::env::temp_dir();
        let list = format!("{sep}node_modules/.bin{sep}{}{sep}.{sep}", abs.display());
        assert_eq!(absolute_dirs(std::ffi::OsStr::new(&list)), vec![abs.clone()]);
        assert_eq!(absolute_path_list(std::ffi::OsStr::new(&list)), abs.into_os_string());
        // Nothing absolute left: the system folders, never an empty PATH.
        let only_relative = format!("{sep}.{sep}bin");
        let p = absolute_path_list(std::ffi::OsStr::new(&only_relative));
        assert!(!p.is_empty() && absolute_dirs(&p).len() == std::env::split_paths(&p).count());
    }

    #[test]
    fn find_program_never_returns_a_relative_path() {
        assert_eq!(find_program("node_modules/.bin/claude"), None);
        assert_eq!(find_program("./claude"), None);
        if let Some(p) = find_program("sh") {
            assert!(p.is_absolute(), "{p:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn find_in_skips_non_executable_files() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let first = d.path().join("first");
        let second = d.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let a = first.join("claude");
        let b = second.join("claude");
        std::fs::write(&a, "not exec").unwrap();
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(&b, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_in(&[first, second], &["claude".to_string()]), Some(b));
    }

    #[test]
    fn find_in_prefers_earlier_dir_when_both_executable() {
        let d = tempfile::tempdir().unwrap();
        let first = d.path().join("first");
        let second = d.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let a = first.join("claude");
        let b = second.join("claude");
        std::fs::write(&a, "#!/bin/sh\n").unwrap();
        std::fs::write(&b, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(find_in(&[first, second], &["claude".to_string()]), Some(a));
    }

    #[test]
    fn windows_extra_dirs_follow_the_spec() {
        use crate::platform::Os;
        let env = |k: &str| match k {
            "APPDATA" => Some("C:\\Users\\u\\AppData\\Roaming".to_string()),
            "USERPROFILE" => Some("C:\\Users\\u".to_string()),
            "LOCALAPPDATA" => Some("C:\\Users\\u\\AppData\\Local".to_string()),
            _ => None,
        };
        let list = |p: &std::path::Path| {
            if p.to_string_lossy().ends_with("Programs") {
                vec!["Antigravity".to_string(), "Other".to_string()]
            } else {
                vec![]
            }
        };
        let dirs = extra_dirs(Os::Windows, &env, None, "agy", &list);
        let strs: Vec<String> = dirs.iter().map(|d| d.to_string_lossy().replace('\\', "/")).collect();
        assert!(strs.iter().any(|s| s.ends_with("Roaming/npm")), "{strs:?}");
        assert!(strs.iter().any(|s| s.ends_with("Users/u/.local/bin")), "{strs:?}");
        assert!(strs.iter().any(|s| s.ends_with("Microsoft/WinGet/Links")), "{strs:?}");
        assert!(strs.iter().any(|s| s.ends_with("scoop/shims")), "{strs:?}");
        assert!(strs.iter().any(|s| s.ends_with("Programs/Antigravity/bin")), "{strs:?}");
        assert!(!strs.iter().any(|s| s.contains("Programs/Other")), "{strs:?}");
    }

    #[test]
    fn macos_extra_dirs_put_default_alias_first() {
        use crate::platform::Os;
        let d = tempfile::tempdir().unwrap();
        let alias_dir = d.path().join(".nvm/alias");
        std::fs::create_dir_all(&alias_dir).unwrap();
        std::fs::write(alias_dir.join("default"), "v20.0.0\n").unwrap();
        let list = |p: &std::path::Path| {
            if p.ends_with(".nvm/versions/node") {
                vec!["v22.12.0".into(), "v20.0.0".into(), "v18.19.0".into()]
            } else {
                vec![]
            }
        };
        let dirs = extra_dirs(Os::MacOs, &|_| None, Some(d.path().to_path_buf()), "claude", &list);
        let nvm_dirs: Vec<String> = dirs
            .iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .filter(|s| s.contains(".nvm/versions/node/"))
            .collect();
        assert_eq!(nvm_dirs.len(), 3, "{nvm_dirs:?}");
        assert!(nvm_dirs[0].ends_with("v20.0.0/bin"), "{nvm_dirs:?}");
        assert!(nvm_dirs[1].ends_with("v22.12.0/bin"), "{nvm_dirs:?}");
        assert!(nvm_dirs[2].ends_with("v18.19.0/bin"), "{nvm_dirs:?}");
    }

    #[test]
    fn node_versions_sort_numerically_descending() {
        let input: Vec<String> = ["v9.11.2", "v22.3.0", "v22.12.0", "v20.0.0", "not-a-ver"].iter().map(|s| s.to_string()).collect();
        assert_eq!(sort_node_versions(&input), vec!["v22.12.0", "v22.3.0", "v20.0.0", "v9.11.2"]);
    }

    #[test]
    fn linux_finds_a_cli_installed_with_an_nvm_node_the_desktop_path_lacks() {
        use crate::platform::Os;
        let h = PathBuf::from("/home/tester");
        let list = |p: &Path| if p.ends_with(".nvm/versions/node") { vec!["v20.1.0".to_string(), "v22.3.0".to_string()] } else { vec![] };
        let dirs = extra_dirs(Os::Linux, &|_| None, Some(h.clone()), "claude", &list);
        let nvm: Vec<_> = dirs.iter().filter(|d| d.starts_with(h.join(".nvm"))).collect();
        assert_eq!(nvm, vec![&h.join(".nvm/versions/node/v22.3.0/bin"), &h.join(".nvm/versions/node/v20.1.0/bin")]);
        assert!(dirs.contains(&h.join(".volta/bin")) && dirs.contains(&h.join(".local/share/fnm/aliases/default/bin")));
    }

    #[test]
    fn linux_extra_dirs_are_the_current_list() {
        use crate::platform::Os;
        let h = PathBuf::from("/home/tester");
        let dirs = extra_dirs(Os::Linux, &|_| None, Some(h.clone()), "claude", &|_| vec![]);
        assert_eq!(
            dirs,
            vec![
                h.join(".local/bin"),
                h.join(".cargo/bin"),
                h.join(".npm-global/bin"),
                h.join("bin"),
                h.join(".local/share/fnm/aliases/default/bin"),
                h.join(".fnm/aliases/default/bin"),
                h.join(".volta/bin"),
                h.join(".bun/bin"),
                h.join(".local/share/pnpm"),
                PathBuf::from("/usr/local/bin"),
                PathBuf::from("/opt/homebrew/bin"),
            ]
        );
    }
}
