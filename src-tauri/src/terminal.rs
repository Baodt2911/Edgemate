//! Open a system terminal that runs a CLI's sign-in command (the fallback when the CLI cannot
//! sign in without a terminal). Argument lists only: nothing goes through a shell.
use std::path::Path;

/// The terminals to try, in order: program and arguments that run `bin args…` in a new window and
/// stay until it ends. Linux only for now (other systems get none until phase 5).
pub fn candidates(bin: &Path, args: &[String]) -> Vec<(String, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        let bin = bin.display().to_string();
        let tail = |lead: &[&str]| -> Vec<String> {
            let mut v: Vec<String> = lead.iter().map(|s| s.to_string()).collect();
            v.push(bin.clone());
            v.extend(args.iter().cloned());
            v
        };
        vec![
            ("gnome-terminal".into(), tail(&["--wait", "--"])),
            ("xfce4-terminal".into(), tail(&["--disable-server", "-x"])),
            ("konsole".into(), tail(&["--nofork", "-e"])),
            ("xterm".into(), tail(&["-e"])),
        ]
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (bin, args);
        vec![]
    }
}

/// Start the first terminal that exists, running `bin args…`. False when none could be started.
/// The terminal is not waited for: the caller reads the sign-in state instead.
pub fn launch(bin: &Path, args: &[String]) -> bool {
    for (program, argv) in candidates(bin, args) {
        let Some(path) = crate::agent::launch::find_program(&program) else { continue };
        let mut cmd = std::process::Command::new(path);
        cmd.args(argv).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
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
        #[cfg(not(target_os = "linux"))]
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
}
