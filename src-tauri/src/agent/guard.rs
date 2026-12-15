#![cfg(unix)]
//! Guard process for macOS (and Linux without `setpriv`): watches a stdin pipe and SIGKILLs
//! registered process groups on unexpected EOF.

use std::io::Read;

/// Maximum length (in bytes) of one protocol line, including its trailing newline.
const MAX_LINE_BYTES: usize = 64;
/// Maximum number of process groups tracked simultaneously.
const MAX_GROUPS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Add(i32),
    Remove(i32),
    Quit,
}

/// Parse one ASCII protocol line: `+ <pgid>`, `- <pgid>`, or `Q`.
pub fn parse_line(line: &str) -> Option<Cmd> {
    if line.len() > MAX_LINE_BYTES {
        return None;
    }
    let s = line.trim_end_matches(&['\r', '\n'][..]);
    if s == "Q" {
        return Some(Cmd::Quit);
    }
    let (op, rest) = if let Some(r) = s.strip_prefix("+ ") {
        ('+', r)
    } else if let Some(r) = s.strip_prefix("- ") {
        ('-', r)
    } else {
        return None;
    };
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i32 = rest.parse().ok()?;
    Some(if op == '+' { Cmd::Add(n) } else { Cmd::Remove(n) })
}

/// Only allow killing real child groups: never 0, 1, negative, our own group, or our parent.
pub fn accepts(pgid: i32, own_pgid: i32, parent: i32) -> bool {
    pgid > 1 && pgid != own_pgid && pgid != parent
}

#[derive(Default, Debug)]
pub struct Registry {
    groups: Vec<i32>,
}

impl Registry {
    pub fn apply(&mut self, c: Cmd, own_pgid: i32, parent: i32) -> bool {
        match c {
            Cmd::Add(pgid) => {
                if !accepts(pgid, own_pgid, parent) {
                    return false;
                }
                if self.groups.contains(&pgid) {
                    return true;
                }
                if self.groups.len() >= MAX_GROUPS {
                    return false;
                }
                self.groups.push(pgid);
                true
            }
            Cmd::Remove(pgid) => {
                self.groups.retain(|&x| x != pgid);
                true
            }
            Cmd::Quit => true,
        }
    }

    pub fn groups(&self) -> Vec<i32> {
        self.groups.clone()
    }
}

/// Entry point for `edgemate --guard`. Never returns.
pub fn run() -> ! {
    // Stay alive through Ctrl+C / SIGTERM / SIGHUP so we only act on stdin EOF or `Q`.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGTERM, libc::SIG_IGN);
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
    let own_pgid = unsafe { libc::getpgrp() };
    let parent = unsafe { libc::getppid() };
    let mut reg = Registry::default();

    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    let mut buf = Vec::with_capacity(MAX_LINE_BYTES + 1);
    let mut byte = [0u8; 1];
    let mut over_long = false;

    loop {
        match reader.read(&mut byte) {
            Ok(0) => {
                // Handle any final line without trailing newline before EOF.
                if !buf.is_empty() && !over_long {
                    if let Ok(s) = std::str::from_utf8(&buf) {
                        if let Some(cmd) = parse_line(s) {
                            if cmd == Cmd::Quit {
                                std::process::exit(0);
                            }
                            reg.apply(cmd, own_pgid, parent);
                        }
                    }
                }
                break;
            }
            Ok(_) => {
                let b = byte[0];
                if b == b'\n' {
                    if !over_long {
                        if let Ok(s) = std::str::from_utf8(&buf) {
                            if let Some(cmd) = parse_line(s) {
                                if cmd == Cmd::Quit {
                                    std::process::exit(0);
                                }
                                reg.apply(cmd, own_pgid, parent);
                            }
                        }
                    }
                    buf.clear();
                    over_long = false;
                } else if !over_long {
                    if buf.len() < MAX_LINE_BYTES {
                        buf.push(b);
                    } else {
                        over_long = true;
                        buf.clear();
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }

    // Unexpected EOF without `Q`: kill every registered process group.
    for pgid in reg.groups() {
        if accepts(pgid, own_pgid, parent) {
            unsafe {
                libc::kill(-pgid, libc::SIGKILL);
            }
        }
    }
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_register_unregister_quit() {
        assert_eq!(parse_line("+ 12345\n"), Some(Cmd::Add(12345)));
        assert_eq!(parse_line("- 12345\n"), Some(Cmd::Remove(12345)));
        assert_eq!(parse_line("Q\n"), Some(Cmd::Quit));
        assert_eq!(parse_line("Q"), Some(Cmd::Quit));
    }

    #[test]
    fn rejects_long_or_malformed_lines() {
        let long = format!("+ {}\n", "1".repeat(65));
        for bad in [long.as_str(), "+ abc", "+ -5", "+", "x", "+ 99999999999", "", "- ", "Q extra", "+ 1 2"] {
            assert_eq!(parse_line(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn refuses_pgid_zero_one_self_parent() {
        assert!(!accepts(0, 500, 400));
        assert!(!accepts(1, 500, 400));
        assert!(!accepts(-10, 500, 400));
        assert!(!accepts(500, 500, 400));
        assert!(!accepts(400, 500, 400));
        assert!(accepts(600, 500, 400));

        let mut reg = Registry::default();
        for bad in [0, 1, 500, 400] {
            assert!(!reg.apply(Cmd::Add(bad), 500, 400));
        }
        assert!(reg.groups().is_empty());
    }

    #[test]
    fn caps_at_64_groups() {
        let mut reg = Registry::default();
        for i in 1000..1064 {
            assert!(reg.apply(Cmd::Add(i), 500, 400), "{i}");
        }
        assert!(!reg.apply(Cmd::Add(2000), 500, 400), "65th group must be refused");
        assert!(reg.apply(Cmd::Remove(1000), 500, 400));
        assert!(reg.apply(Cmd::Add(2000), 500, 400), "room freed after remove");
    }

    #[test]
    fn remove_forgets_the_group() {
        let mut reg = Registry::default();
        assert!(reg.apply(Cmd::Add(1234), 500, 400));
        assert_eq!(reg.groups(), vec![1234]);
        assert!(reg.apply(Cmd::Remove(1234), 500, 400));
        assert!(reg.groups().is_empty());
    }
}
