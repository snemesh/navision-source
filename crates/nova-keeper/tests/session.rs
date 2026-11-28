// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session from start to end, with a PTY of the test in foot's place:
//! the program keeps running when its terminal goes, the next terminal gets
//! the screen drawn again at its own size, and the program's exit status
//! closes the terminal.

use std::{
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

const KEEPER: &str = env!("CARGO_BIN_EXE_nova-keeper");

struct Keep(PathBuf);

impl Keep {
    /// A folder of sessions for one test (tests run side by side).
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nova-keep-test-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(KEEPER).args(args).env("NOVA_KEEP_DIR", &self.0).env_remove("NOVA_TERM_SESSION").output().unwrap()
    }

    fn text(&self, args: &[&str]) -> String {
        String::from_utf8_lossy(&self.run(args).stdout).trim().to_owned()
    }
}

impl Drop for Keep {
    fn drop(&mut self) {
        for line in self.text(&["list"]).lines() {
            let id = line.split('\t').next().unwrap_or_default().to_owned();
            self.run(&["kill", &id]);
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A terminal of `cols`×`rows` running `nova-keeper attach id`.
struct Terminal {
    master: File,
    client: Child,
    seen: Vec<u8>,
}

impl Terminal {
    fn attach(keep: &Path, id: &str, cols: u16, rows: u16) -> Self {
        let (mut master, mut slave) = (0, 0);
        let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        assert_eq!(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &ws) }, 0);
        let (master, slave) = unsafe { (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        // Only the test holds foot's end: closing it is closing the window.
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        let mut cmd = Command::new(KEEPER);
        cmd.args(["attach", id]).env("NOVA_KEEP_DIR", keep);
        cmd.stdin(Stdio::from(slave.try_clone().unwrap())).stdout(Stdio::from(slave.try_clone().unwrap())).stderr(Stdio::from(slave));
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                libc::ioctl(0, libc::TIOCSCTTY, 0);
                Ok(())
            });
        }
        let client = cmd.spawn().unwrap();
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
        Self { master, client, seen: Vec::new() }
    }

    /// Read until `what` shows up.
    fn expect(&mut self, what: &str) {
        let until = Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(&self.seen).contains(what) {
            assert!(Instant::now() < until, "{what:?} never came; seen {:?}", String::from_utf8_lossy(&self.seen));
            let mut buf = [0; 4096];
            match self.master.read(&mut buf) {
                Ok(n) if n > 0 => self.seen.extend_from_slice(&buf[..n]),
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    /// As foot does when its window gets a size.
    fn resize(&self, cols: u16, rows: u16) {
        let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        assert_eq!(unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &ws) }, 0);
    }

    fn type_line(&mut self, line: &str) {
        self.master.write_all(format!("{line}\r").as_bytes()).unwrap();
    }
}

/// Whether `fd` has something to read (or hung up) before `until`: a
/// blocking read after `false` would wait for ever.
fn readable_by(fd: &impl AsRawFd, until: Instant) -> bool {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
        // SAFETY: one pollfd on the stack for the call's length.
        match unsafe { libc::poll(&mut p, 1, ms) } {
            n if n > 0 => return true,
            0 => return false,
            _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => continue,
            _ => return true, // let the read report the error
        }
    }
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_session_outlives_its_terminal() {
    let keep = Keep::new("outlives");
    let id = keep.text(&["new", "--cwd", "/", "--", "sh", "-c", "echo started in $(pwd) as $NOVA_TERM_SESSION; while read l; do echo \"got:$l $(stty size)\"; done; exit 7"]);
    assert_eq!(keep.text(&["list", "--detached"]), id, "nothing shows a new session yet");

    let mut first = Terminal::attach(&keep.0, &id, 100, 30);
    first.expect(&format!("started in / as {id}"));
    first.type_line("one");
    first.expect("got:one 30 100");
    assert!(keep.text(&["list"]).starts_with(&format!("{id}\tshown")));

    // The window closes (NovaOS restarts): the program stays.
    drop(first.master);
    first.client.wait().unwrap();
    wait_until("the session is kept", || keep.text(&["list", "--detached"]) == id);
    assert_eq!(keep.text(&["dump", &id]), format!("started in / as {id}\none\ngot:one 30 100"));

    // The next terminal is smaller: it gets the screen, and the program its size.
    let mut second = Terminal::attach(&keep.0, &id, 80, 20);
    second.expect("got:one 30 100");
    second.type_line("two");
    second.expect("got:two 20 80");
    second.master.write_all(b"\x04").unwrap();
    let status = second.client.wait().unwrap();
    assert_eq!(status.code(), Some(7), "the program's status closes the terminal");
    wait_until("the session ends with its program", || keep.text(&["list"]).is_empty());
}

#[test]
fn killing_a_session_hangs_up_its_programs() {
    let keep = Keep::new("kill");
    let id = keep.text(&["new", "--", "sleep", "1000"]);
    let mut term = Terminal::attach(&keep.0, &id, 80, 24);
    wait_until("the terminal shows it", || keep.text(&["list"]).contains("shown"));
    assert!(keep.run(&["kill", &id]).status.success());
    let status = term.client.wait().unwrap();
    assert_ne!(status.code(), Some(0), "the session went without an exit status");
    assert!(keep.text(&["list"]).is_empty());
    assert!(keep.run(&["kill", &id]).status.success(), "a session that is gone is no error");
    term.seen.clear();
}

#[test]
fn a_folders_sessions_all_end_with_it() {
    // #1341: a stand's terminals went on after the stand closed.
    let keep = Keep::new("all");
    let first = keep.text(&["new", "--", "sleep", "1000"]);
    let second = keep.text(&["new", "--", "sleep", "1001"]);
    assert!(!first.is_empty() && !second.is_empty());
    assert_eq!(nova_keep::end_all_in(&keep.0), 2, "both sessions were asked to end");
    wait_until("no session is left", || keep.text(&["list"]).is_empty());
    assert_eq!(nova_keep::end_all_in(&keep.0), 0, "an empty folder has nothing to end");
    assert_eq!(nova_keep::end_all_in(&keep.0.join("missing")), 0, "nor has a folder that is not there");
}

#[test]
fn a_new_window_settles_its_size_before_the_program_starts() {
    let keep = Keep::new("settle");
    let id = keep.text(&["new", "--", "sh", "-c", "stty size; trap 'stty size' WINCH; while :; do sleep 0.05; done"]);
    // foot runs its program at 80×24 and sets the window's size right after.
    let mut term = Terminal::attach(&keep.0, &id, 80, 24);
    std::thread::sleep(Duration::from_millis(5));
    term.resize(138, 27);
    term.expect("27 138");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(String::from_utf8_lossy(&term.seen).trim(), "27 138", "one size, no resize after the start");
}

/// An app's terminal (Помощник's «Терминал»): a client in foot's place
/// through `nova_keep::embed`, its session marked as the app's own.
#[test]
fn an_app_draws_a_session_of_its_own_and_foot_leaves_it_be() {
    use nova_keep::embed;
    let keep = Keep::new("embed");
    let script = "echo hi $(stty size); while read l; do echo \"got:$l $(stty size)\"; done";
    let id = embed::spawn(Path::new(KEEPER), &keep.0, "brain:/srv", Path::new("/"), &["sh".into(), "-c".into(), script.into()]).unwrap();
    assert_eq!(keep.text(&["list", "--detached"]), "", "nova-term --restore does not open it in foot");
    let shows = |a: &embed::Attached, what: &str| {
        let mut seen = Vec::new();
        let until = Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(&seen).contains(what) {
            // The read below blocks: wait for output only as long as the
            // test still waits, so missing output fails here, not after CI's
            // hour.
            let readable = readable_by(&a.screen, until);
            assert!(readable, "{what:?} never came; seen {:?}", String::from_utf8_lossy(&seen));
            let mut buf = [0u8; 4096];
            let n = unsafe { libc::read(a.screen.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                seen.extend_from_slice(&buf[..n as usize]);
            }
        }
    };
    let a = embed::attach(&keep.0, id, 90, 25).unwrap();
    shows(&a, "hi 25 90");
    File::from(a.keys.try_clone().unwrap()).write_all(b"one\r").unwrap();
    shows(&a, "got:one 25 90");
    a.resize(70, 20).unwrap();
    File::from(a.keys.try_clone().unwrap()).write_all(b"two\r").unwrap();
    shows(&a, "got:two 20 70");
    // The app's window closes: the session stays, and the next window
    // gets the screen drawn again.
    drop(a);
    wait_until("the session is kept", || keep.text(&["list"]).contains("kept"));
    let b = embed::attach(&keep.0, id, 70, 20).unwrap();
    shows(&b, "got:two 20 70");
    assert!(keep.run(&["kill", &id.to_string()]).status.success());
    let mut said = Vec::new();
    let mut buf = [0u8; 256];
    let until = Instant::now() + Duration::from_secs(10);
    while embed::ending(&mut said).is_none() {
        assert!(readable_by(&b.conn, until), "the session never said it ended; said {said:?}");
        let n = (&b.conn).read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        said.extend_from_slice(&buf[..n]);
    }
}
