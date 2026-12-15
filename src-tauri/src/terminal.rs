//! Open a system terminal that runs a CLI's sign-in command (the fallback when the CLI cannot
//! sign in without a terminal). Argument lists only: nothing goes through a shell.
use crate::platform::Os;
use std::path::Path;

/// The terminals to try for `os`, in order: program and arguments that run `bin args…` in a new window.
pub fn candidates_for(os: Os, bin: &Path, args: &[String], have: &dyn Fn(&str) -> bool) -> Vec<(String, Vec<String>)> {
    let bin = bin.display().to_string();
    let tail = |lead: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = lead.iter().map(|s| s.to_string()).collect();
        v.push(bin.clone());
        v.extend(args.iter().cloned());
        v
    };
    match os {
        Os::Linux => vec![
            ("gnome-terminal".into(), tail(&["--wait", "--"])),
            ("xfce4-terminal".into(), tail(&["--disable-server", "-x"])),
            ("konsole".into(), tail(&["--nofork", "-e"])),
            ("xterm".into(), tail(&["-e"])),
        ],
        Os::Windows => {
            let mut out = Vec::new();
            if have("wt") {
                out.push(("wt".into(), tail(&[])));
            }
            out.push(("cmd".into(), tail(&["/c", "start", "", "cmd", "/k"])));
            out
        }
        Os::MacOs => vec![],
    }
}

/// The terminals to try, in order, for the current operating system.
pub fn candidates(bin: &Path, args: &[String]) -> Vec<(String, Vec<String>)> {
    candidates_for(Os::current(), bin, args, &|p| crate::agent::launch::find_program(p).is_some())
}

/// Start the first terminal that exists, running `bin args…`. False when none could be started.
/// The terminal is not waited for: the caller reads the sign-in state instead.
pub fn launch(bin: &Path, args: &[String]) -> bool {
    for (program, argv) in candidates(bin, args) {
        let Some(path) = crate::agent::launch::find_program(&program) else { continue };
        let mut cmd = std::process::Command::new(path);
        cmd.args(argv).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0100_0000); // CREATE_BREAKAWAY_FROM_JOB
        }
        if let Ok(mut child) = cmd.spawn() {
            // Reap it when it ends, without holding anything up.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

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
        let c = candidates_for(Os::Windows, Path::new("C:\\bin\\claude.cmd"), &args, &|p| p == "wt");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0, "wt");
        assert_eq!(c[0].1, vec!["C:\\bin\\claude.cmd", "auth", "login"]);
        assert_eq!(c[1].0, "cmd");
        assert_eq!(c[1].1, vec!["/c", "start", "", "cmd", "/k", "C:\\bin\\claude.cmd", "auth", "login"]);
    }

    #[test]
    fn windows_without_wt_uses_cmd_start() {
        use crate::platform::Os;
        let args = vec!["login".to_string()];
        let c = candidates_for(Os::Windows, Path::new("C:\\bin\\codex.cmd"), &args, &|_| false);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "cmd");
        assert_eq!(c[0].1, vec!["/c", "start", "", "cmd", "/k", "C:\\bin\\codex.cmd", "login"]);
    }

    #[test]
    fn windows_terminal_path_with_spaces_stays_one_argument() {
        use crate::platform::Os;
        let bin = Path::new("C:\\Program Files\\x\\claude.cmd");
        let args = vec!["auth".to_string(), "login".to_string()];
        for (_, argv) in candidates_for(Os::Windows, bin, &args, &|_| true) {
            assert_eq!(argv.iter().filter(|a| a.as_str() == "C:\\Program Files\\x\\claude.cmd").count(), 1, "{argv:?}");
        }
    }

    #[test]
    fn windows_has_no_posix_shell_in_the_list() {
        use crate::platform::Os;
        let c = candidates_for(Os::Windows, Path::new("C:\\bin\\agy.exe"), &["login".into()], &|_| true);
        assert!(c.iter().all(|(p, _)| p != "sh" && p != "bash" && p != "zsh"));
    }
}
