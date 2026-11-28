// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-hold LOG RESTART_CODE COMMAND [ARG]...` — holds the NovaOS
//! session (started by `scripts/nova-session`): the Wayland socket stays
//! open all session long, and the compositor (COMMAND) is started again
//! when it asks to restart or crashes.
//!
//! The socket (`NOVA_WAYLAND_SOCKET`, else `wayland-nova`, in
//! `XDG_RUNTIME_DIR`) is made here once and handed to each compositor as a
//! listening descriptor (`NOVA_WAYLAND_FD`, with `NOVA_HOLD_PID` so that
//! only our own child takes it). Between one compositor and the next,
//! clients that connect — NovaOS's apps and Qt 6 apps coming back
//! (`QT_WAYLAND_RECONNECT`) — wait in the kernel's queue instead of being
//! refused. It costs nothing while the desktop runs: this process sleeps
//! in `waitpid`, and no byte of any client passes through it.
//!
//! The rest is what `scripts/nova-supervise` (the shell loop it replaces) did: COMMAND's output goes to
//! LOG (the runs before are kept as `*.prev.log`, `*.prev.2.log`… ([`rotate`]), a crashed run's as
//! `*.crash.log`); the restart code starts
//! it again, 0 and SIGHUP/SIGINT/SIGTERM (once the compositor has ended)
//! stop; NOVA_CRASH_LIMIT crashes within NOVA_CRASH_WINDOW seconds (3 in
//! 60) or more than NOVA_RESTART_LIMIT restarts (10) give up ([`policy`]).
//! While it runs, the mark `<socket>.alive` is there: NovaOS's apps wait
//! through restarts while it is, and exit when it goes — on a deliberate
//! stop; giving up on crashes keeps it, for the spare build nova-session
//! starts. The last exit status is ours.
//!
//! With keep-mode on — the default; `~/.config/nova/keep-mode-off` or
//! `NOVA_KEEP_MODE=0` turns it off, read before each start — this process
//! also holds the seat ([`seat`]):
//! it is logind's controller of the session and hands the compositor its
//! GPU and input devices, so that the monitor stays lit across a restart.
//! A compositor that crashes on the held seat gets logind back for the rest
//! of the session.

mod note;
mod policy;
mod rotate;
mod seat;
mod socket;

use policy::{Limits, Next, Policy};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    os::unix::process::{CommandExt, ExitStatusExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

/// After a crash, before starting again: logind takes the seat back from
/// the dead process once it is reaped, and a compositor started at once may
/// find the seat still busy. This delays only a restart after a crash; the
/// second is what `nova-supervise` waited.
const CRASH_PAUSE: Duration = Duration::from_secs(1);
/// How much of the end of LOG is read for its last lines after an error
/// stop: twenty lines fit in far less, and a long session's log can be
/// large.
const TAIL_BYTES: u64 = 64 * 1024;
const TAIL_LINES: usize = 20;

fn main() -> ExitCode {
    nova_panic::install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(log), Some(Ok(restart_code)), true) = (args.first(), args.get(1).map(|c| c.parse::<i32>()), args.len() >= 3) else {
        eprintln!("usage: nova-hold LOG RESTART_CODE COMMAND [ARG]...");
        return ExitCode::from(2);
    };
    let limits = Limits {
        restart_code,
        crashes: env_number("NOVA_CRASH_LIMIT", 3),
        restarts: env_number("NOVA_RESTART_LIMIT", 10),
        window: Duration::from_secs(env_number("NOVA_CRASH_WINDOW", 60) as u64),
    };
    let status = run(Path::new(log), &args[2..], limits);
    ExitCode::from(status.clamp(0, 255) as u8)
}

fn env_number(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// The session: COMMAND started until it stops or the policy gives up.
fn run(log: &Path, command: &[String], limits: Limits) -> i32 {
    note::open(&log.with_file_name("nova-hold.log"));
    // A signal waits for the compositor it runs to end, as the shell's trap did.
    let signal = Arc::new(AtomicUsize::new(0));
    for sig in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
        if let Err(err) = signal_hook::flag::register_usize(sig, signal.clone(), sig as usize) {
            note::note!("nova-hold: cannot catch signal {sig}: {err}");
        }
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let name = std::env::var("NOVA_WAYLAND_SOCKET").unwrap_or_else(|_| "wayland-nova".into());
    let alive = runtime.as_ref().map(|d| d.join(format!("{name}.alive"))).filter(|mark| File::create(mark).is_ok());
    let over = || {
        if let Some(mark) = &alive {
            let _ = std::fs::remove_file(mark);
        }
    };
    // Without it the compositor binds the socket itself, as before.
    let held = runtime.as_deref().and_then(|d| socket::Held::new(d, &name).inspect_err(|err| note::note!("nova-hold: the compositor binds its own socket: {err}")).ok());
    let crash_log = crash_log_of(log);
    let mut policy = Policy::new(limits);
    let mut seat: Option<seat::server::Holder> = None;
    // A compositor crashed on the held seat: logind serves the rest of the session.
    let mut seat_failed = false;
    let status = loop {
        note::note!("NovaOS is starting; log: {}", log.display());
        if !seat_failed {
            hold_seat(&mut seat, runtime.as_deref(), &name);
        }
        let status = start(log, command, held.as_ref(), seat.as_ref());
        let sig = signal.load(Ordering::Relaxed);
        if sig != 0 {
            over();
            break 128 + sig as i32;
        }
        let crash = !matches!(status, 0 | 129 | 130 | 143) && status != limits.restart_code;
        if crash {
            let _ = std::fs::copy(log, &crash_log);
            if seat.take().is_some() {
                note::note!("nova-hold: the compositor crashed on the held seat; logind gives it its devices from now on");
                seat_failed = true;
            }
        }
        match policy.ended(status, Instant::now()) {
            Next::Again => continue,
            Next::Stop => {
                over();
                break status;
            }
            Next::GiveUp(why) if crash => {
                note::note!("{why}. Log of the last crash: {}", crash_log.display());
                break status;
            }
            Next::GiveUp(why) => {
                note::note!("{why}");
                break status;
            }
            Next::AgainAfterCrash => {
                note::note!("NovaOS crashed (code {status}) and starts again; log of the crash: {}", crash_log.display());
                std::thread::sleep(CRASH_PAUSE);
                let sig = signal.load(Ordering::Relaxed);
                if sig != 0 {
                    over();
                    break 128 + sig as i32;
                }
            }
        }
    };
    if status != 0 {
        note::note!("NovaOS stopped with an error (code {status}). Last lines of {}:", log.display());
        note::note!("{}", tail(log));
    }
    drop(seat);
    drop(held);
    status
}

/// Hold the seat before a start if keep-mode is on, let it go if it is off.
fn hold_seat(seat: &mut Option<seat::server::Holder>, runtime: Option<&Path>, socket: &str) {
    match (keep_mode(), seat.is_some(), runtime) {
        (true, false, Some(runtime)) => match seat::server::Holder::start(runtime, socket) {
            Ok(holder) => {
                note::note!("nova-hold: holding the seat (keep-mode): the monitor stays lit across restarts");
                *seat = Some(holder);
            }
            // The compositor before may still be logind's controller for a
            // moment: the next start tries again.
            Err(err) => note::note!("nova-hold: the compositor opens its devices through logind: {err}"),
        },
        (false, true, _) => *seat = None,
        _ => {}
    }
}

/// On unless turned off: `NOVA_KEEP_MODE=0`, or the file
/// `~/.config/nova/keep-mode-off` (`NOVA_KEEP_MODE=1` wins over the file)
/// — the compositor reads the same.
fn keep_mode() -> bool {
    match std::env::var("NOVA_KEEP_MODE").ok().as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => !nova_paths::xdg::config_home().join("nova").join("keep-mode-off").exists(),
    }
}

/// Run COMMAND once with its output in LOG and the held socket handed
/// over: its exit status, 128 + the signal that killed it, or 127 when it
/// cannot be started (as a shell says).
fn start(log: &Path, command: &[String], held: Option<&socket::Held>, seat: Option<&seat::server::Holder>) -> i32 {
    // The runs before keep their logs — how they ended — next to ours.
    rotate::shift(log);
    let out = match File::create(log).and_then(|f| Ok((f.try_clone()?, f))) {
        Ok(files) => files,
        Err(err) => {
            note::note!("nova-hold: cannot write {}: {err}", log.display());
            return 127;
        }
    };
    let mut cmd = Command::new(&command[0]);
    cmd.args(&command[1..]).stdout(out.0).stderr(out.1);
    if let Some(seat) = seat {
        // libseat's seatd backend talks to our seat instead of logind.
        cmd.env("LIBSEAT_BACKEND", "seatd").env("SEATD_SOCK", seat.socket()).env("NOVA_HOLD_SEAT", "1");
    }
    if let Some(held) = held {
        let fd = held.fd();
        cmd.env("NOVA_WAYLAND_FD", fd.to_string()).env("NOVA_HOLD_PID", std::process::id().to_string());
        // SAFETY: between fork and exec only fcntl runs, which is
        // async-signal-safe; it makes the socket the child's to keep.
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    match cmd.status() {
        Ok(status) => status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        Err(err) => {
            note::note!("nova-hold: cannot start {}: {err}", command[0]);
            127
        }
    }
}

/// `nova-comp.log` → `nova-comp.crash.log`.
fn crash_log_of(log: &Path) -> PathBuf {
    sibling_log(log, "crash")
}

/// `nova-comp.log` → `nova-comp.<kind>.log`.
fn sibling_log(log: &Path, kind: &str) -> PathBuf {
    let s = log.to_string_lossy();
    PathBuf::from(format!("{}.{kind}.log", s.strip_suffix(".log").unwrap_or(&s)))
}

/// The last lines of `log`, without terminal colours.
fn tail(log: &Path) -> String {
    let mut bytes = Vec::new();
    if let Ok(mut f) = File::open(log) {
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)));
        let _ = f.read_to_end(&mut bytes);
    }
    let text = strip_colours(&String::from_utf8_lossy(&bytes));
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n")
}

/// `text` without ANSI colour sequences (`ESC [ … letter`).
fn strip_colours(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crash_log_lies_next_to_the_log() {
        assert_eq!(crash_log_of(Path::new("/s/nova/nova-comp.log")), PathBuf::from("/s/nova/nova-comp.crash.log"));
        assert_eq!(crash_log_of(Path::new("/s/out")), PathBuf::from("/s/out.crash.log"));
        assert_eq!(sibling_log(Path::new("/s/nova/nova-comp.log"), "prev"), PathBuf::from("/s/nova/nova-comp.prev.log"));
    }

    /// Three runs in a minute (log out, log in, reboot; 24.11, #2143): the
    /// first one's log is still there for whoever looks after.
    #[test]
    fn a_run_keeps_the_logs_of_more_than_the_last_run() {
        let dir = std::env::temp_dir().join(format!("nova-hold-runs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("nova-comp.log");
        for run in 1..=3 {
            let command = ["sh".to_string(), "-c".to_string(), format!("echo run {run}")];
            assert_eq!(start(&log, &command, None, None), 0);
        }
        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
        assert_eq!(read(log.clone()), "run 3\n");
        assert_eq!(read(dir.join("nova-comp.prev.log")), "run 2\n", "the last run's, where readers look");
        assert_eq!(read(dir.join("nova-comp.prev.2.log")), "run 1\n", "the run before it is kept too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn colours_are_stripped_from_the_tail() {
        assert_eq!(strip_colours("\x1b[2m2026\x1b[0m \x1b[31mERROR\x1b[0m boom"), "2026 ERROR boom");
    }
}
