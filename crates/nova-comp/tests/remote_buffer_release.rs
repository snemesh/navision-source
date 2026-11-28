// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T67: in the remote backend a window's buffer goes back to its program
//! (`wl_buffer.release`) as soon as the compositor is done with it, not on
//! the compositor's next frame of 60 Hz. A program with two buffers draws
//! the next frame into the one it got back: if that one is still held when
//! the frame callback comes, the program waits for the next vblank and
//! loses a period (the 4 Mp measure: 45 frames a second instead of 60).
//!
//! The stand: `nova-comp --backend remote` of this build, a daemon of the
//! test's own on the feed socket (it attaches a client with one screen and
//! says every commit read and presented at once, as a fast client would),
//! and a `wl_shm` window of the test's own that draws nothing (its frames
//! take no time). Wayland's events of one connection arrive in the order
//! they were sent, so "given back before the frame callback" is an order
//! of events, not a time: no clock is read for the verdict.

#![cfg(target_os = "linux")]

use nova_remote_feed::{Features, Inbox, Outbox, ToCompositor, ToDaemon};
use nova_remote_protocol::{
    hello::{Peer, Screen},
    surface::ToServer,
};
use std::{
    os::{
        fd::{AsFd, AsRawFd},
        unix::net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_registry::WlRegistry,
        wl_shm::{self, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::WlSurface,
    },
    Connection, Dispatch, EventQueue, QueueHandle,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

/// The window: small, so a copy is quick and the order is the code's, not the copy's.
const SIZE: (i32, i32) = (256, 256);
/// How long the stand may take to start (a debug build on llvmpipe).
const START: Duration = Duration::from_secs(60);
/// How long a buffer may stay away before the test calls it lost: far past
/// any frame of 60 Hz, so a held buffer still comes back within it.
const LOST: Duration = Duration::from_secs(3);
/// How long each test draws. The window's frames take no time (well under
/// a millisecond each), and the compositor keeps a buffer only across its
/// own frames of 60 Hz: the span must hold many of them, or a held buffer
/// never shows. The only clock of the tests; the verdict is still an order.
const SPAN: Duration = Duration::from_millis(500);

// ---------------------------------------------------------------- the stand

/// A `nova-comp --backend remote` of its own: its runtime and home folders,
/// gone with it.
struct Stand {
    comp: Child,
    runtime: PathBuf,
    home: PathBuf,
    socket: String,
}

impl Stand {
    fn start() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let tag = format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
        let runtime = std::env::temp_dir().join(format!("nova-t67-run-{tag}"));
        let home = std::env::temp_dir().join(format!("nova-t67-home-{tag}"));
        let _ = std::fs::remove_dir_all(&runtime);
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::set_permissions(&runtime, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        std::fs::create_dir_all(home.join("config/nova")).unwrap();
        // No motion: a window opens at its size at once, as on the bench (m4.py).
        std::fs::write(home.join("config/nova/settings.json"), r#"{"theme": "light", "motion": false}"#).unwrap();
        let socket = format!("wayland-t67-{tag}");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_nova-comp"));
        cmd.args(["--backend", "remote", "--size", "1280x800", "--scale", "1"]);
        for var in ["NOVA_COMP_SOCKET", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"] {
            cmd.env_remove(var);
        }
        cmd.env("XDG_RUNTIME_DIR", &runtime)
            .env("NOVA_WAYLAND_SOCKET", &socket)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("NOVA_ACCESS", "0")
            .env("NOVA_LOG", "warn");
        if !Path::new("/dev/dri/renderD128").exists() {
            cmd.env("NOVA_SOFTWARE_RENDER", "1");
        }
        let log = std::fs::File::create(home.join("nova-comp.log")).unwrap();
        cmd.stdout(Stdio::from(log.try_clone().unwrap())).stderr(Stdio::from(log));
        let comp = cmd.spawn().expect("nova-comp starts");
        Self { comp, runtime, home, socket }
    }

    /// Where the daemon finds the compositor (`nova_remote_feed::socket_path`
    /// for this socket's name, in this stand's runtime folder).
    fn feed(&self) -> PathBuf {
        self.runtime.join("nova").join(format!("remote-{}.sock", self.socket))
    }

    /// What nova-comp said (its stdout and stderr), and whether it ended,
    /// for a failure's message: without it a stand that did not come up says
    /// only "not there" or "connection reset".
    fn log(&mut self) -> String {
        let text = std::fs::read_to_string(self.home.join("nova-comp.log")).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let state = match self.comp.try_wait() {
            Ok(Some(status)) => format!("nova-comp ended: {status}"),
            Ok(None) => "nova-comp is running".to_string(),
            Err(err) => format!("nova-comp's state: {err}"),
        };
        format!("{state}; its last output:\n{}", lines[lines.len().saturating_sub(60)..].join("\n"))
    }

    /// The window's connection, once nova-comp listens. A nova-comp that
    /// ended fails it at once, with what it said.
    fn connect(&mut self) -> Connection {
        let path = self.runtime.join(&self.socket);
        let end = Instant::now() + START;
        let stream = loop {
            if let Ok(stream) = UnixStream::connect(&path) {
                break stream;
            }
            if matches!(self.comp.try_wait(), Ok(Some(_))) || Instant::now() >= end {
                panic!("nova-comp's Wayland socket: not there (waited up to {START:?})\n{}", self.log());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        Connection::from_socket(stream).expect("a Wayland connection")
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        // nova-comp and whatever it started with this runtime folder, by PID.
        let mut pids = vec![self.comp.id() as i32];
        pids.extend(started_in(&self.runtime));
        for pid in pids {
            // SAFETY: a plain signal to a process of this test's stand.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end && matches!(self.comp.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.comp.kill();
        let _ = self.comp.wait();
        for pid in started_in(&self.runtime) {
            // SAFETY: as above; one that did not end on SIGTERM.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        let _ = std::fs::remove_dir_all(&self.runtime);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// The processes whose `XDG_RUNTIME_DIR` is `runtime`.
fn started_in(runtime: &Path) -> Vec<i32> {
    let want = format!("XDG_RUNTIME_DIR={}", runtime.display());
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    dir.filter_map(|e| e.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/environ")).is_ok_and(|env| env.split(|b| *b == 0).any(|v| v == want.as_bytes()))
        })
        .collect()
}

/// `get` until it gives something, at most `limit`.
fn wait<T>(what: &str, limit: Duration, mut get: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + limit;
    loop {
        if let Some(got) = get() {
            return got;
        }
        assert!(Instant::now() < end, "{what}: not there after {limit:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The daemon of the test: attaches a client with one 60 Hz screen and says
/// every commit read and presented at once. Gives back how many commits it
/// heard.
fn daemon(feed: PathBuf, stop: Arc<AtomicBool>) -> JoinHandle<usize> {
    std::thread::spawn(move || {
        // A stand that failed sets `stop`: the test has said why already.
        let Some(socket) = wait("nova-comp's feed socket", START, || {
            if stop.load(Ordering::Relaxed) {
                return Some(None);
            }
            UnixStream::connect(&feed).ok().map(Some)
        }) else {
            return 0;
        };
        socket.set_nonblocking(true).unwrap();
        let (mut inbox, mut outbox) = (Inbox::default(), Outbox::default());
        let client = Peer { name: "Remote Navision".into(), build: "t67".into(), ..Default::default() };
        let screen = Screen { id: "t67".into(), width: 1280, height: 800, scale: 1.0, refresh_mhz: 60_000, primary: true };
        outbox.push(&ToCompositor::Attached { client, screens: vec![screen], daemon: Features::default() }, None).unwrap();
        let mut commits = 0;
        while !stop.load(Ordering::Relaxed) {
            while !outbox.flush(socket.as_fd()).unwrap_or(true) {
                std::thread::sleep(Duration::from_millis(1));
            }
            let mut fds = [libc::pollfd { fd: socket.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
            // SAFETY: one pollfd of a socket this thread owns.
            if unsafe { libc::poll(fds.as_mut_ptr(), 1, 10) } <= 0 {
                continue;
            }
            match inbox.fill(socket.as_fd()) {
                Ok(nova_remote_feed::conn::Filled::Closed) => break,
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(err) => panic!("the feed: {err}"),
            }
            while let Some(msg) = inbox.read::<ToDaemon>() {
                match msg.expect("a message of the feed") {
                    // Their descriptors come in order: taken, so the next one is the next message's.
                    ToDaemon::Surface { .. } | ToDaemon::BlobFd { .. } | ToDaemon::Scene { .. } => drop(inbox.take_fd()),
                    ToDaemon::Commit { id, serial, .. } => {
                        commits += 1;
                        outbox.push(&ToCompositor::Read { id, serial }, None).unwrap();
                        outbox.push(&ToCompositor::Surface(ToServer::Presented { id, serial }), None).unwrap();
                    }
                    _ => {}
                }
            }
        }
        commits
    })
}

// ---------------------------------------------------------------- the window

/// What the window heard, in the order it came.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Heard {
    /// Buffer `n` given back.
    Release(usize),
    /// The frame callback asked with commit `n`.
    Done(usize),
}

struct Window {
    surface: WlSurface,
    buffers: Vec<WlBuffer>,
    /// Attached and not given back yet.
    busy: Vec<bool>,
    heard: Vec<Heard>,
    configured: bool,
    commits: usize,
    /// The buffer of the last commit: the one shown now.
    shown: Option<usize>,
    /// What `busy` was when each commit's frame callback came, by commit.
    busy_at_done: std::collections::HashMap<usize, Vec<bool>>,
}

/// The window on `conn` with `count` buffers of [`SIZE`], configured.
fn window(conn: &Connection, stand: &mut Stand, count: usize) -> (Window, EventQueue<Window>) {
    let (globals, mut queue) = match registry_queue_init::<Window>(conn) {
        Ok(got) => got,
        Err(err) => panic!("the registry: {err:?}\n{}", stand.log()),
    };
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 4..=6, ()).expect("wl_compositor");
    let shm: WlShm = globals.bind(&qh, 1..=1, ()).expect("wl_shm");
    let wm: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ()).expect("xdg_wm_base");
    let (w, h) = SIZE;
    let len = w * h * 4;
    let path = stand.runtime.join(format!("t67-window-{}", count));
    let file = std::fs::File::options().read(true).write(true).create_new(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    file.set_len((len as usize * count) as u64).unwrap();
    let pool = shm.create_pool(file.as_fd(), len * count as i32, &qh, ());
    let buffers = (0..count).map(|i| pool.create_buffer(i as i32 * len, w, h, w * 4, wl_shm::Format::Xrgb8888, &qh, i)).collect();
    pool.destroy();
    let surface = compositor.create_surface(&qh, ());
    let xdg = wm.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title("t67".into());
    toplevel.set_app_id("nova-t67-window".into());
    surface.commit();
    // The file, the toplevel and the rest stay alive with the connection's objects.
    std::mem::forget((file, toplevel, xdg, wm, compositor, shm));
    let mut win =
        Window { surface, buffers, busy: vec![false; count], heard: Vec::new(), configured: false, commits: 0, shown: None, busy_at_done: Default::default() };
    let log = stand.log();
    pump_until(&mut queue, &mut win, START, &format!("the window's first configure\n{log}"), |w| w.configured);
    (win, queue)
}

impl Window {
    /// Commit buffer `i`, damaged whole, with a frame callback; its number.
    fn commit(&mut self, i: usize, qh: &QueueHandle<Self>) -> usize {
        assert!(!self.busy[i], "buffer {i} is drawn into only once it is back");
        let n = self.commits;
        self.commits += 1;
        self.surface.attach(Some(&self.buffers[i]), 0, 0);
        self.surface.damage_buffer(0, 0, SIZE.0, SIZE.1);
        self.surface.frame(qh, n);
        self.surface.commit();
        self.busy[i] = true;
        self.shown = Some(i);
        n
    }

    fn done(&self, n: usize) -> bool {
        self.heard.contains(&Heard::Done(n))
    }
}

/// Dispatch the window's events until `ready`, at most `limit`.
fn pump_until(queue: &mut EventQueue<Window>, win: &mut Window, limit: Duration, what: &str, ready: impl Fn(&Window) -> bool) {
    let end = Instant::now() + limit;
    loop {
        queue.flush().expect("the Wayland connection");
        queue.dispatch_pending(win).expect("the window's events");
        if ready(win) {
            return;
        }
        assert!(Instant::now() < end, "{what}: not there after {limit:?}; heard {:?}", &win.heard[win.heard.len().saturating_sub(12)..]);
        if let Some(guard) = queue.prepare_read() {
            let mut fds = [libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 }];
            // SAFETY: one pollfd of the connection's socket, alive while the guard is.
            if unsafe { libc::poll(fds.as_mut_ptr(), 1, 5) } > 0 {
                let _ = guard.read();
            }
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Window {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Window {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Window {
    fn event(win: &mut Self, xdg: &xdg_surface::XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = e {
            xdg.ack_configure(serial);
            win.configured = true;
        }
    }
}

impl Dispatch<WlCallback, usize> for Window {
    fn event(win: &mut Self, _: &WlCallback, e: wl_callback::Event, n: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = e {
            win.heard.push(Heard::Done(*n));
            win.busy_at_done.insert(*n, win.busy.clone());
        }
    }
}

impl Dispatch<WlBuffer, usize> for Window {
    fn event(win: &mut Self, _: &WlBuffer, e: wl_buffer::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = e {
            win.heard.push(Heard::Release(*i));
            win.busy[*i] = false;
        }
    }
}

delegate_noop!(Window: ignore WlCompositor);
delegate_noop!(Window: ignore WlShm);
delegate_noop!(Window: ignore WlShmPool);
delegate_noop!(Window: ignore WlSurface);
delegate_noop!(Window: ignore xdg_toplevel::XdgToplevel);

/// A stand with its daemon attached and a window of `count` buffers that
/// already showed `warm` frames (the window coming on screen, the first
/// whole copy), each drawn as a program with two buffers draws: into the
/// buffer given back, after the frame callback.
fn ready(count: usize, warm: usize) -> (Stand, Arc<AtomicBool>, JoinHandle<usize>, Window, EventQueue<Window>) {
    let mut stand = Stand::start();
    let stop = Arc::new(AtomicBool::new(false));
    let daemon = daemon(stand.feed(), stop.clone());
    // A stand that fails stops the daemon too, so it does not wait out START on its own.
    struct StopOnPanic(Arc<AtomicBool>);
    impl Drop for StopOnPanic {
        fn drop(&mut self) {
            if std::thread::panicking() {
                self.0.store(true, Ordering::Relaxed);
            }
        }
    }
    let _guard = StopOnPanic(stop.clone());
    let conn = stand.connect();
    let (mut win, mut queue) = window(&conn, &mut stand, count);
    let qh = queue.handle();
    for k in 0..warm {
        let i = k % 2;
        pump_until(&mut queue, &mut win, LOST, &format!("warm-up: buffer {i} back"), |w| !w.busy[i]);
        let n = win.commit(i, &qh);
        let log = stand.log();
        pump_until(&mut queue, &mut win, START, &format!("warm-up: frame callback of commit {n}\n{log}"), |w| w.done(n));
    }
    (stand, stop, daemon, win, queue)
}

/// Stop the daemon; how many commits it heard.
fn finish(stop: Arc<AtomicBool>, daemon: JoinHandle<usize>) -> usize {
    stop.store(true, Ordering::Relaxed);
    daemon.join().expect("the test's daemon")
}

// ---------------------------------------------------------------- the tests

/// T67, acceptance: a program with two buffers. After its commit k is
/// copied and shown, the frame callback of commit k comes; by then the
/// buffer of commit k − 1 is back, so the program draws commit k + 1 at
/// once. Today the compositor's kept scene of its last 60 Hz frame
/// (headless/draw.rs `screen.last`) still holds that buffer: it comes
/// back only on the next frame of the monitor, up to 16.7 ms later.
#[test]
fn two_buffers_the_previous_one_is_back_before_the_frame_callback() {
    let (mut stand, stop, daemon, mut win, mut queue) = ready(2, 4);
    let qh = queue.handle();
    let mut late = Vec::new();
    let (start, mut frames) = (Instant::now(), 0);
    while start.elapsed() < SPAN {
        frames += 1;
        let last = win.commits - 1;
        // The buffer of the commit before the last one: the program's next frame goes there.
        let i = win.commits % 2;
        if win.busy_at_done[&last][i] {
            late.push(last);
        }
        pump_until(&mut queue, &mut win, LOST, &format!("buffer {i} back after commit {last}"), |w| !w.busy[i]);
        let n = win.commit(i, &qh);
        pump_until(&mut queue, &mut win, LOST, &format!("frame callback of commit {n}"), |w| w.done(n));
    }
    let commits = finish(stop, daemon);
    assert!(commits > frames / 2, "the daemon heard {commits} commits of {frames}: the window's frames did not go through the remote path");
    assert!(
        late.is_empty(),
        "{} of {frames} frame callbacks came while the program's other buffer was still held \
         (commits {late:?}, in {SPAN:?}); it would wait for the compositor's next frame. Heard: {:?}\nnova-comp:\n{}",
        late.len(),
        &win.heard[win.heard.len().saturating_sub(16)..],
        stand.log()
    );
}

/// T67: commits that come in a row, faster than the monitor's frames
/// (a program that draws ahead with more buffers): when the frame callback
/// of the last of them comes, every buffer it replaced is back — the one
/// the last 60 Hz frame kept in its scene too, and the ones that never got
/// a frame of the monitor.
#[test]
fn a_burst_of_commits_gives_every_replaced_buffer_back_by_the_last_frame_callback() {
    const BURST: usize = 3;
    let (mut stand, stop, daemon, mut win, mut queue) = ready(BURST + 1, 4);
    let qh = queue.handle();
    let mut held = Vec::new();
    let (start, mut rounds) = (Instant::now(), 0);
    while start.elapsed() < SPAN {
        let round = rounds;
        rounds += 1;
        // The buffer shown now stays; every other one is waited back.
        let shown = win.shown;
        let others: Vec<usize> = (0..win.busy.len()).filter(|&i| Some(i) != shown).collect();
        pump_until(&mut queue, &mut win, LOST, &format!("round {round}: the buffers back"), |w| others.iter().all(|&i| !w.busy[i]));
        let mut last = 0;
        for &i in others.iter().take(BURST) {
            last = win.commit(i, &qh);
        }
        pump_until(&mut queue, &mut win, LOST, &format!("round {round}: frame callback of commit {last}"), |w| w.done(last));
        let busy = &win.busy_at_done[&last];
        let newest = others[BURST - 1];
        let kept: Vec<usize> = (0..busy.len()).filter(|&i| i != newest && busy[i]).collect();
        if !kept.is_empty() {
            held.push((round, kept));
        }
    }
    let commits = finish(stop, daemon);
    assert!(commits > 0, "the daemon heard no commit: the window's frames did not go through the remote path");
    assert!(
        held.is_empty(),
        "{} of {rounds} bursts in {SPAN:?}: when the last commit's frame callback came, replaced buffers were still held \
         (round, buffers): {held:?}. Heard: {:?}\nnova-comp:\n{}",
        held.len(),
        &win.heard[win.heard.len().saturating_sub(16)..],
        stand.log()
    );
}
