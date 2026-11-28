// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A sign-in to an MCP server, Claude Code's own (`claude mcp login
//! <name>`): it opens the browser (`xdg-open`) and waits on a local port
//! for the server's answer as long as the person takes. The CLI refuses to
//! wait without a terminal, so it gets a pseudo-terminal of its own; what
//! it prints there is read on a thread (the address to open, in case the
//! browser did not; its last words), and its end is the news. There is no
//! time limit: a person signing in may take minutes, and the CLI waits for
//! them; «Отменить» ends its process group, as the window's end does.
//!
//! The browser it opens must not be part of that: a browser started from
//! the CLI would hold the terminal (the sign-in would never end) and die
//! with «Отменить». So the CLI finds an `xdg-open` of ours first on its
//! `PATH` ([`opener`]), which starts the real one in a session of its own.

use std::io::Read;
use std::os::fd::OwnedFd;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

/// What a sign-in tells while it goes and when it ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// The address the browser was sent to.
    Address(String),
    /// It ended: by itself (with its last words; `ok` for exit 0) or cancelled.
    End { ok: bool, said: String },
}

/// A sign-in going on; dropping it does not stop it (the window's end does).
pub struct Login {
    pub name: String,
    group: i32,
    /// Whether its end was told, and what waits for it once it is
    /// cancelled (let go after the end is told; never kept past it).
    until_end: Arc<Mutex<(bool, Option<nova_jobs::Job>)>>,
}

/// The most of what the CLI printed kept to find its last words in: it
/// prints a few lines, but a terminal program may redraw a prompt for as
/// long as it runs; the newest part is what tells how it ended.
const KEPT: usize = 16 * 1024;

impl Login {
    /// Start `command` (already a process group of its own) on a new
    /// pseudo-terminal; `heard` is called on a thread of its own. The
    /// process is started by that thread, which lives as long as it does:
    /// the CLI dies with the thread that started it (`PR_SET_PDEATHSIG`,
    /// [`nova_child::bind_to_parent`]), so a thread that ends at once would
    /// end the sign-in with it.
    pub fn start(name: &str, mut command: Command, heard: impl Fn(Heard) + Send + 'static) -> std::io::Result<Login> {
        let (master, slave) = nova_keep::fds::open_pty()?;
        let io = |fd: &OwnedFd| fd.try_clone().map(Stdio::from);
        command.stdin(io(&slave)?).stdout(io(&slave)?).stderr(io(&slave)?);
        command.env("TERM", "xterm-256color");
        drop(slave);
        let (started, group) = std::sync::mpsc::channel();
        let until_end = Arc::new(Mutex::new((false, None::<nova_jobs::Job>)));
        let held = until_end.clone();
        std::thread::Builder::new().name("nova-brain-mcp-login".into()).spawn(move || {
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(err) => return drop(started.send(Err(err))),
            };
            // Only the child holds the terminal now: its end closes it, and the read below ends.
            drop(command);
            let group = child.id() as i32;
            let _ = started.send(Ok(group));
            // The CLI's end ends what it left in its group: a process it was
            // starting just as «Отменить» signalled the group missed the
            // signal (a shell blocks signals while it forks), lives on with
            // the terminal and the read below would never end (#2447).
            let leader_end = std::thread::Builder::new().name("nova-brain-mcp-login-end".into()).spawn(move || {
                ended(group);
                // SAFETY: a plain system call; the CLI is not reaped until this thread is joined, so the group is still ours.
                unsafe { libc::kill(-group, libc::SIGKILL) };
            });
            let mut pty = std::fs::File::from(master);
            let (mut seen, mut buf, mut told) = (Vec::new(), [0u8; 4096], false);
            // EIO when the last process holding the terminal is gone.
            while let Ok(n) = pty.read(&mut buf) {
                if n == 0 {
                    break;
                }
                seen.extend_from_slice(&buf[..n]);
                if seen.len() > KEPT {
                    seen.drain(..seen.len() - KEPT);
                }
                if !told {
                    if let Some(at) = address(&plain(&String::from_utf8_lossy(&seen))) {
                        told = true;
                        heard(Heard::Address(at));
                    }
                }
            }
            if let Ok(t) = leader_end {
                let _ = t.join();
            }
            let ok = child.wait().is_ok_and(|s| s.success());
            heard(Heard::End { ok, said: last_words(&plain(&String::from_utf8_lossy(&seen))) });
            drop(held.lock().map(|mut end| {
                end.0 = true;
                end.1.take()
            }));
        })?;
        // The spawn answers at once (fork and exec); the thread is gone only if it panicked.
        let group = group.recv().map_err(|_| std::io::Error::other("the sign-in's thread ended"))??;
        Ok(Login { name: name.to_string(), group, until_end })
    }

    /// «Отменить»: the CLI and what it started end; `until_end` (the
    /// press's job) is let go once that end is told.
    pub fn cancel(&self, until_end: Option<nova_jobs::Job>) {
        if let (Some(job), Ok(mut end)) = (until_end, self.until_end.lock()) {
            if !end.0 {
                end.1 = Some(job);
            }
        }
        // SAFETY: a signal to the process group this sign-in started.
        unsafe { libc::kill(-self.group, libc::SIGTERM) };
    }
}

/// Until process `pid`, a child of ours, has ended; it is left unreaped
/// (`WNOWAIT`), so its id, and its group's, stay ours until it is.
fn ended(pid: i32) {
    // SAFETY: `info` is plain data the call fills.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: waits on our own child; WNOWAIT leaves it to be reaped by its `Child`.
    while unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) } != 0 {
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
    }
}

/// A folder with an `xdg-open` that hands the address to the real one in
/// a session of its own, with no terminal (`setsid -f`): put first on the
/// sign-in's `PATH`. Made in the runtime folder (gone at logout), again
/// each time. Blocks (the disk).
pub fn opener() -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let real = nova_agent::detect::find_program("xdg-open").ok_or_else(|| std::io::Error::other("xdg-open is not installed"))?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    let dir = runtime.join(format!("nova-brain-opener-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    let quoted = real.display().to_string().replace('\'', "'\\''");
    let script = format!(
        "#!/bin/sh\n# Claude Code's sign-in opens the browser here: out of its terminal and process group.\n\
         exec setsid -f '{quoted}' \"$@\" </dev/null >/dev/null 2>&1\n"
    );
    let shim = dir.join("xdg-open");
    nova_paths::file::write_atomic(&shim, script.as_bytes())?;
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

/// Terminal text without its escapes (colours, cursor moves, OSC 8 links).
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // OSC: up to BEL or ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                // CSI: up to its final byte.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// The address the CLI sent the browser to.
fn address(text: &str) -> Option<String> {
    let after = &text[text.find("visit:")? + 6..];
    let start = after.find("https://")?;
    let url: String = after[start..].chars().take_while(|c| !c.is_whitespace()).collect();
    (after[start + url.len()..].contains('\n')).then_some(url)
}

/// The last line it said that is not its prompt.
fn last_words(text: &str) -> String {
    let prompt = |l: &str| l.contains("paste the redirect URL") || l.starts_with("Waiting for authorization");
    text.lines().rev().map(str::trim).find(|l| !l.is_empty() && !prompt(l)).unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// How long a test waits for `sh` to answer on a loaded machine.
    const ANSWERS: Duration = Duration::from_secs(60);

    #[test]
    fn what_the_cli_prints_is_read_as_a_person_sees_it() {
        // As Claude Code 2.1.319 prints it on a terminal.
        let out = "Starting authentication for \"hu\"…\r\nIf the browser didn't open, visit:\r\n  \u{1b}]8;;https://x.dev/a?b=1\u{7}https://x.dev/a?b=1\u{1b}]8;;\u{7}\r\n\r\nWaiting for authorization… (^C to cancel)\r\n\u{1b}[1G\u{1b}[0JOr paste the redirect URL here: \u{1b}[33G";
        let text = plain(out);
        assert_eq!(address(&text).as_deref(), Some("https://x.dev/a?b=1"));
        assert_eq!(last_words(&text), "https://x.dev/a?b=1");
        assert_eq!(last_words(&plain("\u{1b}[31m\"x\" has a configuration problem: No URL\u{1b}[0m\r\n\u{1b}[?25h")), "\"x\" has a configuration problem: No URL");
    }

    #[test]
    fn it_runs_on_a_terminal_and_is_cancelled_with_its_group() {
        let (tx, rx) = channel();
        let sh = |script: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", script]);
            std::os::unix::process::CommandExt::process_group(&mut c, 0);
            c
        };
        let tx2 = tx.clone();
        Login::start("t", sh("test -t 0 && echo 'visit:'; echo ' https://a.dev/x'; echo done"), move |h| tx2.send(h).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(ANSWERS).unwrap(), Heard::Address("https://a.dev/x".into()), "a terminal it is");
        assert_eq!(rx.recv_timeout(ANSWERS).unwrap(), Heard::End { ok: true, said: "done".into() });
        // Started from a thread that ends at once, as the window starts it, and
        // bound to die with its starter: it lives on until cancelled.
        let mut c = sh("echo 'visit:'; echo ' https://a.dev/y'; sleep 600 & wait");
        nova_child::bind_to_parent(&mut c, libc::SIGTERM);
        let login = std::thread::spawn(move || Login::start("t", c, move |h| tx.send(h).unwrap()).unwrap()).join().unwrap();
        assert_eq!(rx.recv_timeout(ANSWERS).unwrap(), Heard::Address("https://a.dev/y".into()));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "not ended with the thread that started it");
        login.cancel(None);
        match rx.recv_timeout(ANSWERS).unwrap() {
            Heard::End { ok, .. } => assert!(!ok, "cancelled"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_cancel_ends_it_though_a_child_missed_the_signal() {
        // As when the group is signalled while the shell forks: one of its
        // processes never gets the signal and keeps the terminal (#2447).
        // Here it ignores it, which is the same to the sign-in.
        let (tx, rx) = channel();
        let mut c = Command::new("sh");
        c.args(["-c", "echo 'visit:'; echo ' https://a.dev/z'; (trap '' TERM; exec sleep 600)"]);
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let login = Login::start("t", c, move |h| tx.send(h).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(ANSWERS).unwrap(), Heard::Address("https://a.dev/z".into()));
        login.cancel(None);
        match rx.recv_timeout(ANSWERS) {
            Ok(Heard::End { ok, .. }) => assert!(!ok, "cancelled"),
            other => panic!("the sign-in did not end with its CLI: {other:?}"),
        }
    }
}

