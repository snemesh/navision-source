// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T44: the
//! daemon in-process between a fake compositor, a program on the socket
//! the compositor hands it, and a client that draws programs, on loopback.
//! The compositor names a window a scene; the program says `Hello` and its
//! frame; the compositor says which commit the frame is; the client gets
//! the frame on the window's stream with the compositor's serial, and the
//! compositor hears the window's `Allow`.
//!
//! T44c: the fake compositor describes the window as the real one does a
//! `nova-app` window (its buffer at the real resolution, `buffer_scale`
//! 1): `Surface` says the buffer's pixels at scale 1. The size in points
//! and the scale the client gets are the program's, and a new size
//! reaches the client with no new `Surface`.

use nova_remote_feed::{
    app::{ToApp, ToDaemon as ToDaemonApp, VERSION},
    conn::Filled,
    Inbox, Mirror, Outbox, SceneKind, ToCompositor, ToDaemon,
};
use nova_remote_link::{Channel, Client};
use nova_remote_protocol::{
    hello::{Attach, Screen},
    scene::{diff, local::Draws, Delta, Lenient, Piece},
    surface::{self, AppBody, Rect, SurfaceId},
    wire, Auth, Hello, Input, Peer,
};
use std::{
    io::{BufRead, BufReader, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

/// A guard against a hang, not a pace.
const PATIENCE: Duration = Duration::from_secs(20);

/// A compositor that answers on its feed socket from a thread; what it is
/// to say comes with its descriptor.
struct Compositor {
    heard: mpsc::Receiver<ToCompositor>,
    say: mpsc::Sender<(ToDaemon, Option<OwnedFd>)>,
}

impl Compositor {
    fn listen(path: &Path) -> Self {
        let listener = UnixListener::bind(path).unwrap();
        let (heard_tx, heard) = mpsc::channel();
        let (say, say_rx) = mpsc::channel::<(ToDaemon, Option<OwnedFd>)>();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(true).unwrap();
            let (mut inbox, mut outbox) = (Inbox::default(), Outbox::default());
            loop {
                while let Ok((msg, fd)) = say_rx.try_recv() {
                    outbox.push(&msg, fd).unwrap();
                }
                outbox.flush(stream.as_fd()).unwrap();
                match inbox.fill(stream.as_fd()) {
                    Ok(Filled::Closed) => return,
                    Ok(Filled::Bytes(_)) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                    Err(e) => panic!("{e}"),
                }
                while let Some(msg) = inbox.read::<ToCompositor>() {
                    if heard_tx.send(msg.unwrap()).is_err() {
                        return;
                    }
                }
            }
        });
        Self { heard, say }
    }

    /// Messages until `want` takes one, within the test's patience.
    fn hear_until<T>(&self, what: &str, mut want: impl FnMut(&ToCompositor) -> Option<T>) -> T {
        let by = Instant::now() + PATIENCE;
        let mut heard = Vec::new();
        loop {
            let left = by.saturating_duration_since(Instant::now());
            let msg = self.heard.recv_timeout(left).unwrap_or_else(|_| panic!("the compositor never heard {what}; it heard {heard:?}"));
            if let Some(got) = want(&msg) {
                return got;
            }
            if !matches!(msg, ToCompositor::Pointer(_) | ToCompositor::Pace { .. }) {
                heard.push(msg);
            }
        }
    }
}

/// The program's end of its scene socket.
struct Program {
    socket: UnixStream,
    inbox: Inbox,
}

impl Program {
    fn say(&self, msg: &ToDaemonApp) {
        let mut out = Outbox::default();
        out.push(msg, None).unwrap();
        while !out.flush(self.socket.as_fd()).unwrap() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn hear(&mut self) -> ToApp {
        let by = Instant::now() + PATIENCE;
        loop {
            if let Some(msg) = self.inbox.read::<ToApp>() {
                return msg.unwrap();
            }
            assert!(Instant::now() < by, "the program heard nothing from the daemon");
            match self.inbox.fill(self.socket.as_fd()) {
                Ok(Filled::Closed) => panic!("the daemon closed the program's socket"),
                Ok(Filled::Bytes(_)) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                Err(e) => panic!("{e}"),
            }
        }
    }
}

impl Program {
    /// The next message from the daemon, `None` if none came within `wait`.
    fn hear_within(&mut self, wait: Duration) -> Option<ToApp> {
        let by = Instant::now() + wait;
        loop {
            if let Some(msg) = self.inbox.read::<ToApp>() {
                return Some(msg.unwrap());
            }
            if Instant::now() >= by {
                return None;
            }
            match self.inbox.fill(self.socket.as_fd()) {
                Ok(Filled::Closed) => panic!("the daemon closed the program's socket"),
                Ok(Filled::Bytes(_)) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                Err(e) => panic!("{e}"),
            }
        }
    }
}

/// The CBOR of a program's hints with one `Scroll` of list `key`, as
/// `nova-app` puts them in its frame.
fn scroll_hint(key: &str) -> Vec<u8> {
    #[derive(serde::Serialize)]
    struct Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    }
    #[derive(serde::Serialize)]
    enum Axis {
        Vertical,
    }
    #[derive(serde::Serialize)]
    enum Hint {
        Scroll { key: String, axis: Axis, range: (u32, u32), view: Rect, laid: f32, max: f32, serial: u32, stiff: bool },
    }
    let view = Rect { x: 0.0, y: 0.0, w: 64.0, h: 48.0 };
    let hints = [Hint::Scroll { key: key.into(), axis: Axis::Vertical, range: (0, 2), view, laid: 0.0, max: 400.0, serial: 0, stiff: false }];
    let bytes = wire::encode(&hints).unwrap();
    let read: Vec<Lenient<surface::Hint>> = wire::decode(&bytes).unwrap();
    assert!(read.iter().all(|h| matches!(h, Lenient::Known(_))), "the test's hints read as hints: {read:?}");
    bytes
}

fn attach(door: &Path) -> Attach {
    let mut stream = UnixStream::connect(door).unwrap();
    stream.write_all(b"attach\n").unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"))
}

fn dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-remoted-t44-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("nova")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(dir.join("nova"), std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

/// Prims as the wire has them: `Opacity(alpha)`.
fn opacity(alpha: f32) -> Piece {
    #[derive(serde::Serialize)]
    enum Prim {
        Opacity(f32),
    }
    #[derive(serde::Serialize)]
    enum Wire {
        Prim(Prim),
    }
    wire::decode(&wire::encode(&Wire::Prim(Prim::Opacity(alpha))).unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scenes_reach_the_client_by_the_compositors_serial() {
    let dir = dir();
    // SAFETY: set before the daemon starts any thread that reads it.
    unsafe { std::env::set_var("XDG_STATE_HOME", dir.join("state")) };
    let (feed, door) = (dir.join("nova").join("remote.sock"), dir.join("nova").join("remoted.sock"));
    let comp = Compositor::listen(&feed);
    let fake = nova_remoted::sound::Fake::new(|| -> Box<dyn std::io::Read + Send> { Box::new(std::io::empty()) });
    let opts = nova_remoted::Options {
        port: Some(0),
        bind: "127.0.0.1".parse().unwrap(),
        feed,
        door: door.clone(),
        sound: nova_remoted::sound::Source::Fake(fake),
    };
    let (port_tx, port_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nova_remoted::serve(opts, move |port| {
        let _ = port_tx.send(port);
    }));
    let port = port_rx.await.unwrap();
    let attach = tokio::task::spawn_blocking(move || attach(&door)).await.unwrap();
    let screen = Screen { id: "mac".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 120_000, primary: true };
    let me = Peer { host: "mac".into(), draws: Draws::ALL, ..Peer::default() };
    let hello = Hello::new(Auth::Token(attach.token.clone()), me, vec![screen]);
    let addr = format!("127.0.0.1:{port}").parse().unwrap();
    let (_, client) = Client::connect(addr, &attach.fingerprint, &hello).await.unwrap();
    let daemon = tokio::task::block_in_place(|| {
        comp.hear_until("Attached", |m| match m {
            ToCompositor::Attached { daemon, .. } => Some(*daemon),
            _ => None,
        })
    });
    assert!(daemon.scenes, "the daemon says it takes programs' scenes: {daemon:?}");

    // The window as pixels first: its commit 1. 64×48 points at 2, its
    // buffer 128×96 at 1 (T44c: as nova-comp says it of nova-app).
    let id = SurfaceId(7);
    let (w, h) = (64 * 2, 48 * 2);
    let mut mirror = Mirror::create(w, h).unwrap();
    mirror.pixels_mut().fill(3);
    comp.say.send((ToDaemon::Surface { id, width: w, height: h, scale: 1.0, opaque: false }, Some(mirror.fd().try_clone_to_owned().unwrap()))).unwrap();
    comp.say.send((ToDaemon::Commit { id, serial: 1, damage: vec![Rect::new(0, 0, w, h)] }, None)).unwrap();
    let window = loop {
        let incoming = tokio::time::timeout(PATIENCE, client.accept()).await.expect("the window's stream").unwrap();
        if incoming.channel == Channel::Surface(id) {
            break incoming;
        }
    };
    let (mut send, mut recv) = (window.send.unwrap(), window.recv);
    tokio::task::block_in_place(|| {
        comp.hear_until("Read of commit 1", |m| matches!(m, ToCompositor::Read { id: i, serial: 1 } if *i == id).then_some(()))
    });

    // The program's scene: its socket to the daemon with `Scene`.
    let (program, daemon_end) = UnixStream::pair().unwrap();
    program.set_nonblocking(true).unwrap();
    let mut program = Program { socket: program, inbox: Inbox::default() };
    comp.say.send((ToDaemon::Scene { id, kind: Lenient::Known(SceneKind::App) }, Some(OwnedFd::from(daemon_end)))).unwrap();
    program.say(&ToDaemonApp::Hello { app: "nova-files-app".into(), build: "t44".into(), version: VERSION });
    let welcome = tokio::task::block_in_place(|| program.hear());
    assert!(matches!(welcome, ToApp::Welcome { .. }), "the daemon takes the program's scene: {welcome:?}");
    let list = vec![opacity(0.5), opacity(1.0)];
    let middle = list.iter().cloned().map(Lenient::Known).collect();
    let (size, scale) = (Some((64.0, 48.0)), Some(2.0));
    program.say(&ToDaemonApp::Frame { seq: 1, epoch: 1, body: Delta { front: 0, back: 0, middle }, hints: None, size, scale, motion: Some(false) });
    comp.say.send((ToDaemon::SceneCommit { id, serial: 2, seq: 1 }, None)).unwrap();

    let frame = loop {
        let msg = tokio::time::timeout(PATIENCE, recv.next::<surface::ToClient>()).await.expect("the scene frame").unwrap().expect("the stream goes on");
        match msg {
            surface::ToClient::Scene(frame) => break frame,
            surface::ToClient::Size { .. } | surface::ToClient::Update(_) => {}
            other => panic!("{other:?}"),
        }
    };
    assert_eq!((frame.id, frame.serial, frame.done), (id, 2, true), "the frame with the compositor's serial 2, not the program's seq 1");
    assert_eq!(frame.body, AppBody::Whole(list.iter().cloned().map(Lenient::Known).collect()), "the scene's first frame, whole");
    assert_eq!(frame.size, (64.0, 48.0), "the window in points as the program says, not the buffer's {w}×{h} of Surface");
    assert_eq!(frame.scale, 2.0, "the program's scale, not Surface's 1: on a Retina Mac the window fills its own and is sharp");
    assert!(!frame.motion, "T38c (3): «Меньше движения» the program drew with reaches the client: the Mac's copies of its motions do not glide");
    let up_to = tokio::task::block_in_place(|| {
        comp.hear_until("an Allow of the scene window past commit 2", |m| match m {
            ToCompositor::Allow { id: i, up_to } if *i == id && *up_to > 2 => Some(*up_to),
            _ => None,
        })
    });
    assert!(up_to > 2);
    send.send(&surface::ToServer::Presented { id, serial: 2 }).await.unwrap();

    // T44c (3): the window resized while a scene. The compositor copies
    // none of its pixels, so no new Surface: the program's frame says it.
    // The same list at the new size, as nova-app sends it: the diff of the two.
    let resized = diff(&list, &list);
    program.say(&ToDaemonApp::Frame { seq: 2, epoch: 1, body: resized, hints: None, size: Some((80.0, 60.0)), scale, motion: Some(false) });
    comp.say.send((ToDaemon::SceneCommit { id, serial: 3, seq: 2 }, None)).unwrap();
    let frame = loop {
        let msg = tokio::time::timeout(PATIENCE, recv.next::<surface::ToClient>()).await.expect("the resized frame").unwrap().expect("the stream goes on");
        match msg {
            surface::ToClient::Scene(frame) if frame.serial == 3 => break frame,
            surface::ToClient::Scene(_) | surface::ToClient::Size { .. } | surface::ToClient::Update(_) => {}
            other => panic!("{other:?}"),
        }
    };
    assert_eq!((frame.size, frame.scale), ((80.0, 60.0), 2.0), "the new size reaches the client with no new Surface");

    // T55 (1): the program's frame 3 hints its list «files», and goes as
    // commit 4. The client scrolls the list from commit 4 on its input
    // channel: the hub hands it to the scenes, and the program hears
    // `Scrolled` with its own frame's number, 3.
    program.say(&ToDaemonApp::Frame { seq: 3, epoch: 1, body: diff(&list, &list), hints: Some(scroll_hint("files")), size, scale, motion: Some(false) });
    comp.say.send((ToDaemon::SceneCommit { id, serial: 4, seq: 3 }, None)).unwrap();
    loop {
        let msg = tokio::time::timeout(PATIENCE, recv.next::<surface::ToClient>()).await.expect("the hinted frame").unwrap().expect("the stream goes on");
        match msg {
            surface::ToClient::Scene(frame) if frame.serial == 4 => break,
            surface::ToClient::Scene(_) | surface::ToClient::Size { .. } | surface::ToClient::Update(_) => {}
            other => panic!("{other:?}"),
        }
    }
    let mut input = client.input().await.unwrap();
    input.send(&Input::ScrollAt { surface: id, key: "files".into(), offset: 120.5, serial: 1, frame: 4 }).await.unwrap();
    let scrolled = tokio::task::block_in_place(|| program.hear_within(Duration::from_secs(5)));
    assert_eq!(
        scrolled,
        Some(ToApp::Scrolled { key: "files".into(), offset: 120.5, serial: 1, frame: 3 }),
        "the client's ScrollAt from commit 4 reaches the program as Scrolled from its frame 3"
    );
    drop(mirror);
    let _ = std::fs::remove_dir_all(&dir);
}
