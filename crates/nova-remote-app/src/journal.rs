// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the app's journal goes. Started from a terminal, to its stderr;
//! opened from Finder or the Dock, macOS sends stderr nowhere, so the
//! journal goes to a file the person (or support) can open.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::EnvFilter;

/// The journal's file is held to about this size.
pub const LIMIT: u64 = 1 << 20;

/// What the journal has when `RUST_LOG` does not say: a retry of SSH is a
/// warning, the chatter of every connection is not.
const QUIET: &str = "warn";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Stderr,
    File(PathBuf),
}

/// Where the journal goes: stderr when it is a terminal, else a file
/// under `home` (`~/Library/Logs` on the Mac, as Console.app shows).
pub fn place(terminal: bool, home: &Path) -> Place {
    if terminal {
        Place::Stderr
    } else if cfg!(target_os = "macos") {
        Place::File(home.join("Library/Logs/Remote Navision/remote-navision.log"))
    } else {
        Place::File(home.join(".local/state/remote-navision/remote-navision.log"))
    }
}

/// The journal's file at `path`, its folder made. It is added to; when a
/// write would take it past `limit`, it becomes `<path>.old` (the one
/// before is dropped) and a new file starts, so the two stay within twice
/// `limit`.
pub fn journal(path: &Path, limit: u64) -> io::Result<impl for<'a> MakeWriter<'a> + Send + Sync + 'static> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let len = file.metadata()?.len();
    Ok(Mutex::new(Held { path: path.to_owned(), limit, file, len }))
}

/// The journal's file, held to its limit.
struct Held {
    path: PathBuf,
    limit: u64,
    file: File,
    len: u64,
}

impl Held {
    fn set_aside(&mut self) -> io::Result<()> {
        let mut old = self.path.clone().into_os_string();
        old.push(".old");
        fs::rename(&self.path, old)?;
        self.file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        self.len = 0;
        Ok(())
    }
}

impl Write for Held {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.len > 0 && self.len + buf.len() as u64 > self.limit {
            self.set_aside()?;
        }
        let n = self.file.write(buf)?;
        self.len += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// The app's journal at `place`, with what `rust_log` (`RUST_LOG`) asks
/// for, else warnings and errors. A file that cannot be opened leaves the
/// journal on stderr: the app runs on.
pub fn subscriber(place: &Place, rust_log: Option<&str>) -> Box<dyn tracing::Subscriber + Send + Sync> {
    let filter = || EnvFilter::new(rust_log.filter(|s| !s.trim().is_empty()).unwrap_or(QUIET));
    let to_stderr = || Box::new(tracing_subscriber::fmt().with_writer(io::stderr).with_env_filter(filter()).finish());
    match place {
        Place::Stderr => to_stderr(),
        Place::File(path) => match journal(path, LIMIT) {
            Ok(file) => Box::new(tracing_subscriber::fmt().with_writer(file).with_ansi(false).with_env_filter(filter()).finish()),
            Err(why) => {
                // There is no journal yet to say it in.
                eprintln!("Remote Navision: the journal at {} cannot be written, it stays on stderr: {why}", path.display());
                to_stderr()
            }
        },
    }
}

/// T65e: the journal reaches a file when the app is opened from Finder.
#[cfg(test)]
mod t65e {
    use super::*;
    use nova_remote_client::bootstrap::Failed;
    use nova_remote_client::session::{Do, Event, Session, State};
    use nova_remote_protocol::control::Leave;
    use nova_remote_protocol::hello::{Answer, Attach, Peer, Welcome};
    use std::io::Write;
    use std::time::{Duration, Instant};

    /// Where the journal is, under a home.
    const IN_HOME: &str = "Library/Logs/Remote Navision/remote-navision.log";

    /// An empty folder of the test's own, as the person's home.
    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("remote-navision-t65e-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// What the file says; nothing if there is no file.
    fn text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    /// `say` with the journal at `place`, `RUST_LOG` being `rust_log`.
    fn written(place: &Place, rust_log: Option<&str>, say: impl FnOnce()) {
        tracing::subscriber::with_default(subscriber(place, rust_log), say);
    }

    /// Acceptance: started from a terminal, the journal stays on stderr.
    #[test]
    fn log_a_terminal_keeps_the_journal_on_stderr() {
        assert_eq!(place(true, Path::new("/Users/anna")), Place::Stderr);
    }

    /// Acceptance: opened from Finder or the Dock (stderr is no terminal),
    /// the journal is a file in the home's Library/Logs.
    #[test]
    fn log_from_finder_the_journal_is_a_file_in_library_logs() {
        let home = Path::new("/Users/anna");
        let at = place(false, home);
        if cfg!(target_os = "macos") {
            assert_eq!(at, Place::File(home.join(IN_HOME)));
        } else {
            assert!(matches!(&at, Place::File(p) if p.ends_with("remote-navision.log")), "{at:?}");
        }
    }

    /// Acceptance: an ERROR reaches the file, its folder made; the file
    /// is text, without a terminal's colours.
    #[test]
    fn log_an_error_lands_in_the_file_and_its_folder_is_made() {
        let path = home("error").join(IN_HOME);
        written(&Place::File(path.clone()), None, || tracing::error!(why = "SSH не пустил на db", "remote: the session gave up"));
        let text = text(&path);
        assert!(text.contains("remote: the session gave up"), "the error in the journal: {text:?}");
        assert!(text.contains("SSH не пустил на db"), "with its reason: {text:?}");
        assert!(!text.contains('\u{1b}'), "no colours in a file: {text:?}");
    }

    /// Acceptance: with no RUST_LOG the journal has warnings too (a retry
    /// of SSH is one), not the chatter of every connection.
    #[test]
    fn log_without_rust_log_a_warning_lands_and_info_does_not() {
        let path = home("levels").join(IN_HOME);
        written(&Place::File(path.clone()), None, || {
            tracing::warn!("remote: a warning");
            tracing::info!("remote: an info");
        });
        let text = text(&path);
        assert!(text.contains("remote: a warning"), "{text:?}");
        assert!(!text.contains("remote: an info"), "{text:?}");
    }

    /// Guard: RUST_LOG still says what is written, into the file as well.
    #[test]
    fn log_rust_log_still_chooses_what_the_file_has() {
        let path = home("rust-log").join(IN_HOME);
        written(&Place::File(path.clone()), Some("debug"), || tracing::debug!("remote: a debug line"));
        let text = text(&path);
        assert!(text.contains("remote: a debug line"), "{text:?}");
    }

    /// Acceptance: a new start adds to the journal: what the last run
    /// wrote (why it gave up) is still there.
    #[test]
    fn log_a_new_start_keeps_what_the_last_one_wrote() {
        let path = home("append").join(IN_HOME);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "remote: the last run gave up\n").unwrap();
        written(&Place::File(path.clone()), None, || tracing::error!("remote: this run's error"));
        let text = text(&path);
        assert!(text.contains("remote: the last run gave up"), "{text:?}");
        assert!(text.contains("remote: this run's error"), "{text:?}");
    }

    /// Acceptance: a journal over its limit is cut back when the app
    /// starts, and the new error is in it.
    #[test]
    fn log_a_journal_over_its_limit_is_cut_back_when_the_app_starts() {
        let path = home("over").join(IN_HOME);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old = "remote: an old line of the journal, long ago\n".repeat((LIMIT / 40) as usize + 100);
        std::fs::write(&path, old).unwrap();
        written(&Place::File(path.clone()), None, || tracing::error!("remote: the newest error"));
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        assert!(len <= LIMIT, "the journal is held to {LIMIT} bytes: {len}");
        assert!(text(&path).contains("remote: the newest error"), "the new error is in the journal");
    }

    /// Acceptance: written past its limit, the journal stays within it,
    /// whatever it keeps of the old part beside it; the last line is in it.
    #[test]
    fn log_the_journal_stays_within_its_limit_while_it_is_written() {
        const SMALL: u64 = 2000;
        let dir = home("written");
        let path = dir.join("remote-navision.log");
        let made = journal(&path, SMALL).expect("the journal opens");
        let line = |n: u32| format!("remote: line {n:04} of a long run, {}\n", "x".repeat(60));
        for n in 0..100 {
            made.make_writer().write_all(line(n).as_bytes()).unwrap();
        }
        drop(made);
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        assert!(len <= SMALL, "the journal is held to {SMALL} bytes: {len}");
        assert!(text(&path).contains(&line(99)), "the last line is in the journal: {:?}", text(&path));
        let all: u64 = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()?.metadata().ok()).map(|m| m.len()).sum();
        assert!(all <= 2 * SMALL + line(0).len() as u64, "the old part kept beside it is bounded too: {all} bytes in the folder");
    }

    /// Guard: a journal that cannot be made (its folder is a file) leaves
    /// the app running.
    #[test]
    fn log_a_journal_that_cannot_be_made_does_not_stop_the_app() {
        let blocked = home("blocked").join("Library");
        std::fs::write(&blocked, "a file where the folder would be").unwrap();
        written(&Place::File(blocked.join("Logs/Remote Navision/remote-navision.log")), None, || tracing::error!("remote: nowhere to write"));
    }

    /// Acceptance: the session's word on retrying SSH behind an ended desk
    /// reaches the journal (it went by `eprintln!`, nowhere from Finder).
    #[test]
    fn log_the_ssh_retry_behind_an_ended_desk_lands_in_the_journal() {
        let path = home("retry").join(IN_HOME);
        let detail = "ssh: connect to host db port 22: Operation timed out";
        written(&Place::File(path.clone()), None, || {
            let start = Instant::now();
            let mut s = Session::new();
            s.on(Event::Connect, start);
            let attach = Attach { port: 60001, fingerprint: "fp".into(), token: "t1".into(), versions: (1, 1), build: String::new() };
            s.on(Event::Ssh(Ok(attach)), start);
            let welcome = Welcome { version: 1, session: "s".into(), ticket: "tk1".into(), server: Peer::default() };
            s.on(Event::Answered(Answer::Welcome(welcome)), start);
            let mut now = start + Duration::from_secs(5 * 60);
            let mut did = s.on(Event::Left(Leave::Stopping), now);
            did.extend(s.on(Event::Dropped("the compositor went away".into()), now));
            for _ in 0..8 {
                if did.contains(&Do::RunSsh) {
                    break;
                }
                let Some(due) = did.iter().find_map(|d| if let Do::WakeAt(at) = d { Some(*at) } else { None }) else { break };
                now = due;
                did = s.on(Event::Due, now);
            }
            assert!(did.contains(&Do::RunSsh), "the harness: the ended desk goes to SSH: {did:?}, now {:?}", s.state());
            let failed = Failed::Ssh { host: "db".into(), detail: detail.into() };
            s.on(Event::Ssh(Err(failed)), now + Duration::from_secs(1));
            assert!(matches!(s.state(), State::Lost { .. }), "the harness: SSH is tried again, now {:?}", s.state());
        });
        let text = text(&path);
        assert!(text.contains(detail), "the retry and its reason in the journal: {text:?}");
    }
}
