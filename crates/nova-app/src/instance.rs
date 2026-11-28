// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One window per app and desktop: a second launch hands its arguments and
//! activation token to the running instance and exits.
//!
//! The running instance holds an exclusive `flock` on
//! `$XDG_RUNTIME_DIR/nova/<app>-<display>.lock` for its whole life (the
//! kernel drops it when the process dies, however it dies) and listens on
//! `<app>-<display>.sock` next to it. A launch that cannot take the lock
//! connects, writes one JSON line and waits for "ok".
//!
//! The answer comes from a thread of the instance's own (`nova-app launches`),
//! not from the window's: a window busy for seconds (a big file laid out, a
//! loaded machine) still answers at once, and the launch waits in a queue
//! until the window takes it (#604). A launch that gets no answer even so
//! (the process is stopped or swapping) goes on with a window of its own
//! rather than leaving the user with nothing.

use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, OpenOptionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

/// How long a new launch waits for the running instance's "ok". It is an
/// acknowledgement, given by a thread that does nothing else as soon as the
/// line is read, so on a quiet machine it takes well under a millisecond;
/// the margin is for a loaded one (a build on every core). What it cuts
/// off is an instance that cannot run at all: the launch then opens a
/// window of its own and says so in the log.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the running instance waits for a launch's line. A launch
/// writes it right after connecting, so it is there when the connection
/// is taken; this only keeps a stray client from holding the thread.
const READ_TIMEOUT: Duration = Duration::from_millis(500);

/// What a launch tells the running instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forward {
    /// Command-line arguments, without the program.
    pub args: Vec<String>,
    /// The launch's xdg-activation token, which lets the running window
    /// come forward.
    pub token: Option<String>,
}

pub enum Claim {
    /// This process is the app; others will reach it here.
    Primary(Primary),
    /// The running instance took the launch: exit.
    Forwarded,
    /// No single instance after all (no runtime folder, or the running
    /// instance did not answer): run on your own.
    Alone,
}

/// The running instance's lock, socket and the queue of launches its
/// thread has answered.
pub struct Primary {
    lock_file: File,
    listener: UnixListener,
    socket: PathBuf,
    gate: Arc<Mutex<Gate>>,
    launches: Receiver<Forward>,
}

/// Shared by the instance and its thread: whether launches are still taken
/// and how to wake the window when one is.
struct Gate {
    open: bool,
    wake: Option<Box<dyn Fn() + Send>>,
    /// A launch came before there was a way to wake the window.
    missed: bool,
}

fn lock(gate: &Mutex<Gate>) -> MutexGuard<'_, Gate> {
    // The thread holds the lock only to answer and queue: a panic there
    // leaves nothing half done.
    gate.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drop for Primary {
    fn drop(&mut self) {
        self.stop();
    }
}

/// `$XDG_RUNTIME_DIR/nova/<app>-<display>` (`.lock`, `.sock`): one
/// instance per app and compositor (a headless test's own
/// `WAYLAND_DISPLAY` gets its own).
pub fn base_path(runtime: &Path, app: &str, display: Option<&str>) -> PathBuf {
    let display = display.and_then(|d| Path::new(d).file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "wayland-0".into());
    let clean = |s: &str| -> String { s.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect() };
    runtime.join("nova").join(format!("{}-{}", clean(app), clean(&display)))
}

/// Become the app's running instance, or hand `forward` to the one there is.
pub fn claim(base: &Path, forward: &Forward) -> Claim {
    match try_claim(base, forward) {
        Ok(claim) => claim,
        Err(err) => {
            tracing::warn!(%err, path = %base.display(), "single instance unavailable, running alone");
            Claim::Alone
        }
    }
}

/// `base` with `.ext` after its whole name. Not `Path::with_extension`: an
/// app id has dots of its own (`org.example.Notes`), and that would cut the
/// name at the last one, giving two apps one lock and one socket.
fn beside(base: &Path, ext: &str) -> PathBuf {
    let mut name = base.as_os_str().to_owned();
    name.push(".");
    name.push(ext);
    PathBuf::from(name)
}

fn try_claim(base: &Path, forward: &Forward) -> io::Result<Claim> {
    if let Some(dir) = base.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(beside(base, "lock"))?;
    let socket = beside(base, "sock");
    // Safety: a plain syscall on a descriptor we own.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        // Whatever socket is there belongs to an instance that is gone.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)?;
        let gate = Arc::new(Mutex::new(Gate { open: true, wake: None, missed: false }));
        let (tx, launches) = mpsc::channel();
        let (theirs, their_gate) = (listener.try_clone()?, gate.clone());
        // From the start, so that a launch made while the window is still
        // coming up is answered too. It sleeps in `accept` between launches.
        std::thread::Builder::new().name("nova-app launches".into()).spawn(move || serve(&theirs, &their_gate, &tx))?;
        return Ok(Claim::Primary(Primary { lock_file: lock, listener, socket, gate, launches }));
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() != Some(libc::EWOULDBLOCK) {
        return Err(err);
    }
    match send(&socket, forward) {
        Ok(()) => Ok(Claim::Forwarded),
        Err(err) => {
            tracing::warn!(%err, waited_s = ANSWER_TIMEOUT.as_secs(), "the running instance does not answer; opening a window of our own");
            Ok(Claim::Alone)
        }
    }
}

/// Hand `forward` over and wait for the answer. The running instance may
/// have taken the lock a moment ago and not be listening yet.
fn send(socket: &Path, forward: &Forward) -> io::Result<()> {
    let until = Instant::now() + ANSWER_TIMEOUT;
    let mut stream = loop {
        match UnixStream::connect(socket) {
            Ok(s) => break s,
            Err(err) if Instant::now() >= until => return Err(err),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    stream.set_read_timeout(Some(until.saturating_duration_since(Instant::now()).max(Duration::from_millis(1))))?;
    let mut line = serde_json::to_string(forward).map_err(io::Error::other)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer)?;
    if answer.trim() == "ok" {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::UnexpectedEof, "no answer"))
    }
}

impl Primary {
    /// `wake` is called (on the instance's thread) whenever a launch is
    /// queued: the window then takes it with [`Primary::take`]. A launch
    /// that came before this wakes it at once.
    pub fn wake_with(&self, wake: impl Fn() + Send + 'static) {
        let mut gate = lock(&self.gate);
        if std::mem::take(&mut gate.missed) {
            wake();
        }
        gate.wake = Some(Box::new(wake));
    }

    /// The launches answered and not yet taken. Waits only for a launch
    /// being answered right now: the thread says "ok" and queues it under
    /// the gate, so one answered is here too (#636).
    pub fn take(&self) -> Vec<Forward> {
        let _answered = lock(&self.gate);
        self.launches.try_iter().collect()
    }

    /// No more launches: the socket goes and the lock with this. What the
    /// thread answered and the window has not taken yet comes back, for a
    /// new instance to open.
    pub fn close(mut self) -> Vec<Forward> {
        self.stop();
        self.take()
    }

    fn stop(&mut self) {
        // After this nothing more is answered: a launch half read gets no
        // "ok" and opens its own window, as this one is going.
        lock(&self.gate).open = false;
        // The lock is still ours while this runs: nobody else has bound here.
        let _ = std::fs::remove_file(&self.socket);
        // Wakes the thread from `accept` with an error, so it ends.
        // Safety: a plain syscall on a descriptor we own.
        unsafe { libc::shutdown(self.listener.as_raw_fd(), libc::SHUT_RDWR) };
        // Released here, not by closing the file: a child being forked right
        // now (a program the app starts) holds a copy of the descriptor until
        // its exec, and the lock with it; the next launch would then find the
        // lock taken and no socket, and wait for nothing. Unlocking frees it
        // for every copy at once.
        // Safety: a plain syscall on a descriptor we own.
        if unsafe { libc::flock(self.lock_file.as_raw_fd(), libc::LOCK_UN) } != 0 {
            tracing::warn!(err = %io::Error::last_os_error(), path = %self.socket.display(), "cannot release the instance lock");
        }
    }
}

/// The instance's thread: answer each launch and queue it for the window.
fn serve(listener: &UnixListener, gate: &Mutex<Gate>, tx: &Sender<Forward>) {
    loop {
        let stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(err) if matches!(err.kind(), io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted) => continue,
            Err(err) => {
                if lock(gate).open {
                    // Launches from now on get no answer and open their own windows.
                    tracing::warn!(%err, "cannot take launches any more");
                }
                return;
            }
        };
        let forward = match receive(&stream) {
            Ok(f) => f,
            Err(err) => {
                tracing::warn!(%err, "a launch sent nothing usable");
                continue;
            }
        };
        let mut gate = lock(gate);
        if !gate.open {
            return;
        }
        // "ok" first: a launch that gave up on us has opened its own window,
        // and must not get a second one here.
        if let Err(err) = (&stream).write_all(b"ok\n") {
            tracing::warn!(%err, "a launch left before the answer");
            continue;
        }
        if tx.send(forward).is_err() {
            return;
        }
        match &gate.wake {
            Some(wake) => wake(),
            None => gate.missed = true,
        }
    }
}

fn receive(stream: &UnixStream) -> io::Result<Forward> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(READ_TIMEOUT))?;
    let mut line = String::new();
    BufReader::new(stream).take(64 * 1024).read_line(&mut line)?;
    serde_json::from_str(&line).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn every_display_has_its_own_instance() {
        let run = Path::new("/run/user/1000");
        assert_eq!(base_path(run, "nova-files", Some("wayland-nova")), run.join("nova/nova-files-wayland-nova"));
        assert_eq!(base_path(run, "nova-files", Some("/run/user/1000/wayland-1")), run.join("nova/nova-files-wayland-1"));
        assert_eq!(base_path(run, "nova-files", Some("a b/../c d")), run.join("nova/nova-files-c_d"));
        assert_eq!(base_path(run, "nova-files", None), run.join("nova/nova-files-wayland-0"));
    }

    /// Two apps whose ids differ after the last dot are two instances: the launch of one does not go to the
    /// other (#2665).
    #[test]
    fn apps_with_dotted_ids_do_not_share_an_instance() {
        let d = dir("dots");
        let notes = claim(&base_path(&d, "org.example.Notes", Some("wayland-t")), &none());
        assert!(matches!(notes, Claim::Primary(_)), "the first app is its own instance");
        let paint = claim(&base_path(&d, "org.example.Paint", Some("wayland-t")), &none());
        assert!(matches!(paint, Claim::Primary(_)), "another app's launch went to the first app");
        assert!(d.join("nova/org.example.Notes-wayland-t.sock").exists() && d.join("nova/org.example.Paint-wayland-t.lock").exists());
        drop((notes, paint));
        let _ = std::fs::remove_dir_all(&d);
    }

    fn none() -> Forward {
        Forward { args: vec![], token: None }
    }

    #[test]
    fn a_second_launch_reaches_the_first() {
        let d = dir("pair");
        let base = base_path(&d, "app", Some("wayland-t"));
        let Claim::Primary(primary) = claim(&base, &none()) else { panic!("the first is primary") };
        let forward = Forward { args: vec!["--view".into(), "list".into()], token: Some("tok".into()) };
        let sent = forward.clone();
        let base2 = base.clone();
        assert!(std::thread::spawn(move || matches!(claim(&base2, &sent), Claim::Forwarded)).join().unwrap(), "the second launch was forwarded");
        assert_eq!(primary.take(), vec![forward]);
        assert_eq!(primary.take(), vec![], "a launch is taken once");
        drop(primary);
        assert!(!base.with_extension("sock").exists(), "the socket goes with the instance");
        // The lock went with it too: the next launch is primary again.
        assert!(matches!(claim(&base, &none()), Claim::Primary(_)));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// #604: the window's thread busy for longer than a launch waits (the
    /// editor laying out 50 MB) must not make the launch open a second window.
    #[test]
    fn a_busy_window_does_not_get_a_twin() {
        let d = dir("busy");
        let base = base_path(&d, "app", Some("wayland-t"));
        let Claim::Primary(primary) = claim(&base, &none()) else { panic!("the first is primary") };
        // Nobody takes launches here, as a window stuck in its own work.
        let forward = Forward { args: vec!["after.txt".into()], token: None };
        let started = Instant::now();
        assert!(matches!(claim(&base, &forward), Claim::Forwarded), "a busy instance still takes the launch");
        assert!(started.elapsed() < Duration::from_secs(1), "and answers at once: {:?}", started.elapsed());
        // The window, free again, finds it waiting.
        assert_eq!(primary.take(), vec![forward]);
        std::fs::remove_dir_all(d).unwrap();
    }

    /// #636: the client hears "ok" a moment before the launch is queued,
    /// and a window taking launches right then still finds it.
    #[test]
    fn an_answered_launch_is_already_there_to_take() {
        let d = dir("answered");
        let base = base_path(&d, "app", Some("wayland-t"));
        let Claim::Primary(primary) = claim(&base, &none()) else { panic!("the first is primary") };
        for i in 0..300 {
            let forward = Forward { args: vec![format!("{i}.txt")], token: None };
            assert!(matches!(claim(&base, &forward), Claim::Forwarded));
            assert_eq!(primary.take(), vec![forward], "launch {i}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_queued_launch_wakes_the_window() {
        let d = dir("wake");
        let base = base_path(&d, "app", Some("wayland-t"));
        let Claim::Primary(primary) = claim(&base, &none()) else { panic!("the first is primary") };
        // One launch before the window can be woken, one after.
        assert!(matches!(claim(&base, &none()), Claim::Forwarded));
        let (tx, rx) = mpsc::channel();
        let tx2 = tx.clone();
        primary.wake_with(move || tx2.send(()).unwrap());
        assert!(rx.try_recv().is_ok(), "the launch that came first wakes the window as soon as it can be woken");
        assert!(matches!(claim(&base, &none()), Claim::Forwarded));
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok(), "the next one wakes it too");
        assert_eq!(primary.take().len(), 2);
        assert!(rx.try_recv().is_err(), "nothing else wakes it");
        drop(tx);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_closing_instance_hands_back_what_it_answered() {
        let d = dir("close");
        let base = base_path(&d, "app", Some("wayland-t"));
        let Claim::Primary(primary) = claim(&base, &none()) else { panic!("the first is primary") };
        let forward = Forward { args: vec!["late.txt".into()], token: Some("tok".into()) };
        assert!(matches!(claim(&base, &forward), Claim::Forwarded));
        // The window closes before it took the launch: the launch comes back
        // for a new instance, and the next launch is that new instance.
        assert_eq!(primary.close(), vec![forward]);
        assert!(!base.with_extension("sock").exists());
        let Claim::Primary(next) = claim(&base, &none()) else { panic!("the next launch is primary") };
        assert!(matches!(claim(&base, &none()), Claim::Forwarded), "and takes launches itself");
        assert_eq!(next.take().len(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_closed_instance_stops_its_thread() {
        let d = dir("stop");
        let base = base_path(&d, "app", Some("wayland-t"));
        let Claim::Primary(primary) = claim(&base, &none()) else { panic!("the first is primary") };
        let theirs = primary.listener.try_clone().unwrap();
        drop(primary);
        // The thread's `accept` fails once the instance is closed (shutdown
        // of a listening socket), so the thread does not outlive it.
        theirs.set_nonblocking(false).unwrap();
        assert!(theirs.accept().is_err(), "accept on a closed instance's socket fails at once");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_stale_socket_does_not_stop_a_new_instance() {
        let d = dir("stale");
        let base = base_path(&d, "app", Some("wayland-t"));
        std::fs::create_dir_all(base.parent().unwrap()).unwrap();
        drop(UnixListener::bind(base.with_extension("sock")).unwrap());
        assert!(matches!(claim(&base, &none()), Claim::Primary(_)));
        std::fs::remove_dir_all(d).unwrap();
    }
}
