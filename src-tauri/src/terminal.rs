//! Open a system terminal that runs a CLI's sign-in command (the fallback when the CLI cannot
//! sign in without a terminal). Argument lists only: nothing goes through a shell.
use crate::platform::Os;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOGIN_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static COMMAND_FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Configure where temporary macOS `.command` login launchers are written (`<app_data_dir>/login`).
pub fn set_login_dir(dir: PathBuf) {
    if let Ok(mut g) = LOGIN_DIR.lock() {
        *g = Some(dir);
    }
}

/// Remove any temporary `.command` files written for macOS Terminal login.
pub fn cleanup_command_files() {
    if let Ok(mut files) = COMMAND_FILES.lock() {
        for p in files.drain(..) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// POSIX single-quote escaping: `'…'` with inner `'` escaped as `'\''`.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Content of a macOS `.command` launcher file running `exec '<bin>' '<args>...'`.
pub fn command_file_text(bin: &Path, args: &[String]) -> String {
    command_file_text_in(bin, args, None)
}

/// Like `command_file_text`, first changing to `cwd` (the file stops if it cannot).
pub fn command_file_text_in(bin: &Path, args: &[String], cwd: Option<&Path>) -> String {
    let mut line = format!("exec {}", sh_quote(&bin.display().to_string()));
    for a in args {
        line.push(' ');
        line.push_str(&sh_quote(a));
    }
    let cd = cwd.map(|d| format!("cd {} || exit 1\n", sh_quote(&d.display().to_string()))).unwrap_or_default();
    format!("#!/bin/bash\n{cd}{line}\n")
}

/// Create a random `edgemate-login-<uuid>.command` file with mode `0o700` inside `dir`.
#[cfg(unix)]
pub fn write_command_file(dir: &Path, bin: &Path, args: &[String]) -> io::Result<PathBuf> {
    write_command_file_in(dir, bin, args, None)
}

/// Like `write_command_file`, the launcher first changing to `cwd`.
#[cfg(unix)]
pub fn write_command_file_in(dir: &Path, bin: &Path, args: &[String], cwd: Option<&Path>) -> io::Result<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("edgemate-login-{}.command", uuid::Uuid::new_v4()));
    let text = command_file_text_in(bin, args, cwd);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(&path)?;
    f.write_all(text.as_bytes())?;
    Ok(path)
}

/// The terminals to try for `os`, in order: program and arguments that run `bin args…` in a new window.
pub fn candidates_for(
    os: Os,
    bin: &Path,
    args: &[String],
    have: &dyn Fn(&str) -> bool,
    command_file: Option<&Path>,
) -> Vec<(String, Vec<String>)> {
    candidates_in(os, bin, args, have, command_file, None)
}

/// Like `candidates_for`, the terminal starting in `cwd` where it has a flag for it (`wt -d`,
/// the Linux terminals' working-directory options). The others (Windows `cmd`, xterm) inherit it
/// from the spawn's `current_dir`; on macOS the `.command` file changes to it.
pub fn candidates_in(
    os: Os,
    bin: &Path,
    args: &[String],
    have: &dyn Fn(&str) -> bool,
    command_file: Option<&Path>,
    cwd: Option<&Path>,
) -> Vec<(String, Vec<String>)> {
    let dir = cwd.map(|d| d.display().to_string());
    let bin = bin.display().to_string();
    let tail = |lead: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = lead.iter().map(|s| s.to_string()).collect();
        v.push(bin.clone());
        v.extend(args.iter().cloned());
        v
    };
    match os {
        Os::Linux => {
            let with = |flags: Vec<String>, lead: &[&str]| -> Vec<String> { flags.into_iter().chain(tail(lead)).collect() };
            let (gnome, xfce, konsole) = match &dir {
                Some(d) => (vec![format!("--working-directory={d}")], vec!["--working-directory".to_string(), d.clone()], vec!["--workdir".to_string(), d.clone()]),
                None => (vec![], vec![], vec![]),
            };
            vec![
                ("gnome-terminal".into(), with(gnome, &["--wait", "--"])),
                ("xfce4-terminal".into(), with(xfce, &["--disable-server", "-x"])),
                ("konsole".into(), with(konsole, &["--nofork", "-e"])),
                ("xterm".into(), tail(&["-e"])),
            ]
        }
        Os::Windows => {
            let mut out = Vec::new();
            // cmd.exe re-parses its command line: a path or argument with one of its special
            // characters would be split or expanded there, so such a command never goes through cmd.
            let cmd_safe = !std::iter::once(&bin).chain(args.iter()).any(|s| s.contains(['&', '|', '<', '>', '^', '%', '!', '"']));
            let shim = Path::new(&bin).extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
            // wt splits its own command line on ';' (a new tab per part): never hand it one.
            let wt_safe = !dir.iter().chain(std::iter::once(&bin)).chain(args.iter()).any(|s| s.contains(';'));
            if have("wt") && wt_safe && (cmd_safe || !shim) {
                // Windows Terminal starts programs, not batch files: an npm `.cmd` shim goes through cmd.
                let lead: Vec<String> = dir.iter().flat_map(|d| ["-d".to_string(), d.clone()]).collect();
                let cmd_exe = comspec();
                let run = if shim { tail(&[cmd_exe.as_str(), "/k"]) } else { tail(&[]) };
                out.push(("wt".into(), lead.into_iter().chain(run).collect()));
            }
            if cmd_safe {
                let cmd_exe = comspec();
                out.push(("cmd".into(), tail(&["/c", "start", "", cmd_exe.as_str(), "/k"])));
            }
            out
        }
        Os::MacOs => match command_file {
            Some(f) => vec![("open".into(), vec!["-a".into(), "Terminal".into(), f.display().to_string()])],
            None => vec![],
        },
    }
}

/// The terminals to try, in order, for the current operating system.
pub fn candidates(bin: &Path, args: &[String]) -> Vec<(String, Vec<String>)> {
    candidates_for(Os::current(), bin, args, &|p| crate::agent::launch::find_program(p).is_some(), None)
}

/// cmd.exe by its absolute path (`%ComSpec%`), so the nested shell is never looked up in the
/// folder the terminal starts in; plain `cmd` when that variable is unusable.
fn comspec() -> String {
    std::env::var("ComSpec").ok().filter(|p| Path::new(p).is_absolute() && !p.contains(['"', ';'])).unwrap_or_else(|| "cmd".into())
}

/// Build an outer-quoted command payload for Windows `cmd /k`, so `cmd.exe` strips only the
/// outer quote pair and preserves spaces/parentheses inside `bin` and `args`.
pub fn win_cmd_k_raw_arg(bin: &Path, args: &[String]) -> String {
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut parts = vec![quote(&bin.display().to_string())];
    for a in args {
        parts.push(quote(a));
    }
    format!("\"{}\"", parts.join(" "))
}

/// Start the first terminal that exists, running `bin args…`. False when none could be started.
/// The terminal is not waited for: the caller reads the sign-in state instead.
pub fn launch(bin: &Path, args: &[String]) -> bool {
    launch_in(bin, args, None)
}

/// Like `launch`, the terminal starting in `cwd`.
pub fn launch_in(bin: &Path, args: &[String], cwd: Option<&Path>) -> bool {
    #[cfg(target_os = "macos")]
    let command_file: Option<PathBuf> = {
        let dir = LOGIN_DIR
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .or_else(|| crate::private_dir::neutral_dir().map(|d| d.join("edgemate-login")));
        // No private folder: no launcher file (never one in a shared temp folder).
        match dir.map(|dir| write_command_file_in(&dir, bin, args, cwd)) {
            Some(Ok(p)) => {
                if let Ok(mut files) = COMMAND_FILES.lock() {
                    files.push(p.clone());
                }
                Some(p)
            }
            _ => None,
        }
    };
    #[cfg(not(target_os = "macos"))]
    let command_file: Option<PathBuf> = None;

    let list = candidates_in(
        Os::current(),
        bin,
        args,
        &|p| crate::agent::launch::find_program(p).is_some(),
        command_file.as_deref(),
        cwd,
    );
    for (program, argv) in list {
        let Some(path) = crate::agent::launch::find_program(&program) else { continue };
        #[cfg(windows)]
        let spawned = {
            use std::os::windows::process::CommandExt;
            let build_cmd = |breakaway: bool| {
                let mut cmd = std::process::Command::new(&path);
                if program == "cmd" {
                    cmd.args(["/c", "start", "", &comspec(), "/k"]).raw_arg(win_cmd_k_raw_arg(bin, args));
                } else {
                    cmd.args(&argv);
                }
                cmd.stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                if let Some(d) = cwd {
                    cmd.current_dir(d);
                }
                // The terminal starts in the chat folder: nothing is looked up there.
                cmd.env("PATH", crate::agent::process::child_path(&[])).env("NoDefaultCurrentDirectoryInExePath", "1");
                if breakaway {
                    cmd.creation_flags(0x0100_0000); // CREATE_BREAKAWAY_FROM_JOB
                }
                cmd
            };
            match build_cmd(true).spawn() {
                Ok(c) => Ok(c),
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => build_cmd(false).spawn(),
                Err(e) => Err(e),
            }
        };
        #[cfg(not(windows))]
        let spawned = {
            let mut cmd = std::process::Command::new(path);
            if let Some(d) = cwd {
                cmd.current_dir(d);
            }
            // The terminal starts in the chat folder: its PATH has no relative or empty entry.
            cmd.env("PATH", crate::agent::process::child_path(&[]));
            cmd.args(argv)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            cmd.spawn()
        };
        if let Ok(mut child) = spawned {
            // A launcher that fails at once (`wt` or `cmd start` refusing, a terminal without a
            // display) exits non-zero within moments: try the next one. One still running, or
            // done with success (wt hands the window over and exits 0), counts as opened.
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
            let failed = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break !status.success(),
                    Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(50)),
                    _ => break false,
                }
            };
            if failed {
                continue;
            }
            // Reap it when it ends, without holding anything up.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return true;
        }
    }
    if let Some(p) = command_file {
        let _ = std::fs::remove_file(p);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_never_routes_cmd_special_characters_through_cmd() {
        let args = vec!["login".to_string()];
        let bad = Path::new(r"C:\Users\a&b\AppData\Roaming\npm\codex.cmd");
        assert!(candidates_for(Os::Windows, bad, &args, &|_| true, None).is_empty());
        let pct = Path::new(r"C:\Users\x%PATH%\codex.exe");
        let c = candidates_for(Os::Windows, pct, &args, &|_| true, None);
        assert_eq!(c.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), vec!["wt"]);
        let ok = Path::new(r"C:\Users\me\AppData\Roaming\npm\codex.cmd");
        assert_eq!(candidates_for(Os::Windows, ok, &args, &|_| true, None).len(), 2);
        // A ';' would start another wt tab: wt is skipped, cmd (which quotes it) stays.
        let semi = candidates_in(Os::Windows, ok, &args, &|_| true, None, Some(Path::new("D:/a;b")));
        assert_eq!(semi.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), vec!["cmd"]);
    }
    use std::path::Path;

    #[test]
    fn windows_wt_starts_in_the_folder() {
        let c = candidates_in(Os::Windows, Path::new("C:\\bin\\claude.cmd"), &[], &|p| p == "wt", None, Some(Path::new("D:\\w s")));
        assert_eq!(c[0], ("wt".to_string(), vec!["-d".to_string(), "D:\\w s".into(), comspec(), "/k".into(), "C:\\bin\\claude.cmd".into()]));
        // The cmd fallback inherits the folder from the spawn's current_dir (no `cd` in its payload).
        assert_eq!(c[1], candidates_for(Os::Windows, Path::new("C:\\bin\\claude.cmd"), &[], &|p| p == "wt", None)[1]);
    }

    #[test]
    fn windows_runs_a_cmd_shim_through_cmd() {
        // npm installs `claude.cmd`: Windows Terminal cannot start a batch file by itself.
        let c = candidates_in(Os::Windows, Path::new("C:\\npm\\claude.cmd"), &[], &|p| p == "wt", None, Some(Path::new("D:\\w")));
        assert_eq!(c[0].1, vec!["-d", "D:\\w", &comspec(), "/k", "C:\\npm\\claude.cmd"]);
        let exe = candidates_in(Os::Windows, Path::new("C:\\bin\\agy.exe"), &[], &|p| p == "wt", None, None);
        assert_eq!(exe[0].1, vec!["C:\\bin\\agy.exe"]);
    }

    #[test]
    fn linux_terminals_get_the_folder() {
        let c = candidates_in(Os::Linux, Path::new("/usr/bin/claude"), &[], &|_| true, None, Some(Path::new("/w/p")));
        let argv = |name: &str| c.iter().find(|(p, _)| p == name).unwrap().1.clone();
        assert!(argv("gnome-terminal").contains(&"--working-directory=/w/p".to_string()));
        assert_eq!(&argv("xfce4-terminal")[..2], &["--working-directory".to_string(), "/w/p".into()]);
        assert_eq!(&argv("konsole")[..2], &["--workdir".to_string(), "/w/p".into()]);
        assert_eq!(argv("xterm"), vec!["-e".to_string(), "/usr/bin/claude".into()], "xterm relies on current_dir");
    }

    #[test]
    fn macos_command_file_cds() {
        let text = command_file_text_in(Path::new("/usr/local/bin/claude"), &[], Some(Path::new("/Users/u/it's")));
        assert_eq!(text, "#!/bin/bash\ncd '/Users/u/it'\\''s' || exit 1\nexec '/usr/local/bin/claude'\n");
    }

    #[test]
    fn no_cwd_is_unchanged() {
        let a = vec!["login".to_string()];
        for os in [Os::Linux, Os::Windows] {
            assert_eq!(candidates_in(os, Path::new("/b/agy"), &a, &|_| true, None, None), candidates_for(os, Path::new("/b/agy"), &a, &|_| true, None));
        }
        assert_eq!(command_file_text_in(Path::new("/b/agy"), &a, None), command_file_text(Path::new("/b/agy"), &a));
    }

    #[test]
    fn terminal_candidates_use_argv_without_a_shell() {
        let args = vec!["auth".to_string(), "login".to_string()];
        let c = candidates(Path::new("/usr/bin/claude"), &args);
        let v = |p: &str, a: &[&str]| (p.to_string(), a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        #[cfg(target_os = "linux")]
        assert_eq!(c, vec![
            v("gnome-terminal", &["--wait", "--", "/usr/bin/claude", "auth", "login"]),
            v("xfce4-terminal", &["--disable-server", "-x", "/usr/bin/claude", "auth", "login"]),
            v("konsole", &["--nofork", "-e", "/usr/bin/claude", "auth", "login"]),
            v("xterm", &["-e", "/usr/bin/claude", "auth", "login"]),
        ]);
        #[cfg(windows)]
        assert!(c.iter().any(|(p, _)| p == "cmd"));
        #[cfg(target_os = "macos")]
        assert!(c.is_empty());
        assert!(c.iter().all(|(p, _)| p != "sh" && p != "bash"), "no shell in between");
    }

    #[test]
    fn an_argument_with_spaces_stays_one_argument() {
        let c = candidates(Path::new("/opt/my tools/agy"), &["a b".to_string()]);
        for (_, a) in c {
            assert!(a.iter().any(|x| x == "/opt/my tools/agy") && a.iter().any(|x| x == "a b"), "{a:?}");
        }
    }

    #[test]
    fn windows_prefers_wt_then_cmd() {
        use crate::platform::Os;
        let args = vec!["auth".to_string(), "login".to_string()];
        let c = candidates_for(Os::Windows, Path::new("C:\\bin\\claude.cmd"), &args, &|p| p == "wt", None);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0, "wt");
        assert_eq!(c[0].1, vec![comspec().as_str(), "/k", "C:\\bin\\claude.cmd", "auth", "login"]);
        assert_eq!(c[1].0, "cmd");
        assert_eq!(c[1].1, vec!["/c", "start", "", comspec().as_str(), "/k", "C:\\bin\\claude.cmd", "auth", "login"]);
    }

    #[test]
    fn windows_without_wt_uses_cmd_start() {
        use crate::platform::Os;
        let args = vec!["login".to_string()];
        let c = candidates_for(Os::Windows, Path::new("C:\\bin\\codex.cmd"), &args, &|_| false, None);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "cmd");
        assert_eq!(c[0].1, vec!["/c", "start", "", comspec().as_str(), "/k", "C:\\bin\\codex.cmd", "login"]);
    }

    #[test]
    fn windows_terminal_path_with_spaces_stays_one_argument() {
        use crate::platform::Os;
        let bin = Path::new("C:\\Program Files\\x\\claude.cmd");
        let args = vec!["auth".to_string(), "login".to_string()];
        for (_, argv) in candidates_for(Os::Windows, bin, &args, &|_| true, None) {
            assert_eq!(argv.iter().filter(|a| a.as_str() == "C:\\Program Files\\x\\claude.cmd").count(), 1, "{argv:?}");
        }
    }

    #[test]
    fn windows_has_no_posix_shell_in_the_list() {
        use crate::platform::Os;
        let c = candidates_for(Os::Windows, Path::new("C:\\bin\\agy.exe"), &["login".into()], &|_| true, None);
        assert!(c.iter().all(|(p, _)| p != "sh" && p != "bash" && p != "zsh"));
    }

    #[test]
    fn sh_quote_escapes_single_quotes() {
        assert_eq!(sh_quote("a'b"), "'a'\\''b'");
        assert_eq!(sh_quote("/opt/my tools/agy"), "'/opt/my tools/agy'");
    }

    #[test]
    fn command_file_runs_exactly_one_exec_line() {
        let text = command_file_text(Path::new("/usr/local/bin/claude"), &["auth".into(), "login".into()]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text:?}");
        assert_eq!(lines[0], "#!/bin/bash");
        assert_eq!(lines[1], "exec '/usr/local/bin/claude' 'auth' 'login'");
    }

    #[cfg(unix)]
    #[test]
    fn command_file_has_mode_0700_and_a_random_name() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let f1 = write_command_file(d.path(), Path::new("/usr/bin/agy"), &["login".into()]).unwrap();
        let f2 = write_command_file(d.path(), Path::new("/usr/bin/agy"), &["login".into()]).unwrap();
        assert_ne!(f1, f2);
        assert!(f1.to_string_lossy().ends_with(".command"));
        let mode = std::fs::metadata(&f1).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn macos_candidate_is_open_a_terminal() {
        use crate::platform::Os;
        let file = Path::new("/tmp/edgemate-login-123.command");
        let c = candidates_for(Os::MacOs, Path::new("/usr/bin/agy"), &["login".into()], &|_| true, Some(file));
        assert_eq!(c, vec![("open".into(), vec!["-a".into(), "Terminal".into(), "/tmp/edgemate-login-123.command".into()])]);
    }

    #[test]
    fn macos_without_a_file_has_no_candidate() {
        use crate::platform::Os;
        let c = candidates_for(Os::MacOs, Path::new("/usr/bin/agy"), &["login".into()], &|_| true, None);
        assert!(c.is_empty());
    }

    #[test]
    fn win_cmd_k_quotes_path_with_spaces_and_parens() {
        let raw = win_cmd_k_raw_arg(Path::new("C:\\Program Files (x86)\\Claude\\claude.cmd"), &["auth".into(), "login".into()]);
        assert_eq!(raw, "\"\"C:\\Program Files (x86)\\Claude\\claude.cmd\" \"auth\" \"login\"\"");
    }
}
