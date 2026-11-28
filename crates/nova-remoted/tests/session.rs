// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The daemon in-process between a fake compositor (its feed socket) and a
//! client on loopback: attach, a window's pixels, presentation, input,
//! a reconnect by ticket and a takeover.

use nova_remote_feed::{conn::Filled, Inbox, Mirror, Outbox, ToCompositor, ToDaemon};
use nova_remote_link::Client;
use nova_remote_protocol::{
    control::{Leave, ServerControl},
    hello::{Attach, Screen},
    surface::{self, Rect, SurfaceId},
    Answer, Auth, Hello, Input, Key, Peer,
};
use nova_remote_tiles::Canvas;
use std::{
    io::{BufRead, BufReader, Write},
    os::{fd::AsFd, unix::net::UnixListener, unix::net::UnixStream},
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

/// A compositor that answers on its feed socket from a thread.
struct Compositor {
    heard: mpsc::Receiver<ToCompositor>,
    say: mpsc::Sender<(ToDaemon, Option<Mirror>)>,
    /// The windows the daemon allowed frames ahead, in the order it said so.
    allowed: std::cell::RefCell<Vec<SurfaceId>>,
}

impl Compositor {
    fn listen(path: &Path) -> Self {
        let listener = UnixListener::bind(path).unwrap();
        let (heard_tx, heard) = mpsc::channel();
        let (say, say_rx) = mpsc::channel::<(ToDaemon, Option<Mirror>)>();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(true).unwrap();
            let (mut inbox, mut outbox, mut kept) = (Inbox::default(), Outbox::default(), Vec::new());
            loop {
                while let Ok((msg, mirror)) = say_rx.try_recv() {
                    let fd = mirror.as_ref().map(|m| m.fd().try_clone_to_owned().unwrap());
                    outbox.push(&msg, fd).unwrap();
                    kept.extend(mirror);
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
        Self { heard, say, allowed: Default::default() }
    }

    /// The next message other than pointer motion and pacing (`Allow`,
    /// `Pace`), within a test's patience; the windows of `Allow` are kept.
    fn hear(&self) -> ToCompositor {
        loop {
            match self.heard.recv_timeout(Duration::from_secs(20)).expect("the daemon said nothing") {
                ToCompositor::Allow { id, .. } => self.allowed.borrow_mut().push(id),
                ToCompositor::Pace { .. } | ToCompositor::Pointer(_) => {}
                msg => return msg,
            }
        }
    }
}

fn attach(door: &Path) -> Attach {
    let mut stream = UnixStream::connect(door).unwrap();
    stream.write_all(b"attach\n").unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"))
}

fn dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-remoted-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("nova")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(dir.join("nova"), std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_attaches_sees_a_window_and_types() {
    let dir = dir();
    // SAFETY: set before the daemon starts any thread that reads it.
    unsafe { std::env::set_var("XDG_STATE_HOME", dir.join("state")) };
    let (feed, door) = (dir.join("nova").join("remote.sock"), dir.join("nova").join("remoted.sock"));
    let comp = Compositor::listen(&feed);
    // A client with no `hears`: the source must never start.
    let fake = nova_remoted::sound::Fake::new(|| -> Box<dyn std::io::Read + Send> { Box::new(std::io::empty()) });
    let sound = nova_remoted::sound::Source::Fake(fake.clone());
    let opts = nova_remoted::Options { port: Some(0), bind: "127.0.0.1".parse().unwrap(), feed, door: door.clone(), sound };
    let (port_tx, port_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nova_remoted::serve(opts, move |port| {
        let _ = port_tx.send(port);
    }));
    let port = port_rx.await.unwrap();
    let door2 = door.clone();
    let ticket_of = |a: &Answer| match a {
        Answer::Welcome(w) => w.ticket.clone(),
        other => panic!("{other:?}"),
    };

    let attach = tokio::task::spawn_blocking(move || attach(&door2)).await.unwrap();
    assert_eq!(attach.port, port);
    let screen = Screen { id: "mac".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 120_000, primary: true };
    let me = Peer { host: "mac".into(), ..Peer::default() };
    let hello = Hello::new(Auth::Token(attach.token.clone()), me.clone(), vec![screen.clone()]);
    let addr = format!("127.0.0.1:{port}").parse().unwrap();
    let (answer, mut client) = Client::connect(addr, &attach.fingerprint, &hello).await.unwrap();
    let ticket = ticket_of(&answer);
    let heard = tokio::task::block_in_place(|| comp.hear());
    assert_eq!(heard, ToCompositor::Attached { client: me.clone(), screens: vec![screen.clone()], daemon: nova_remote_feed::Features { blob_fds: true, scenes: true } });

    // The same token again: refused.
    let (again, refused) = Client::connect(addr, &attach.fingerprint, &hello).await.unwrap();
    assert!(matches!(again, Answer::Refused(_)), "{again:?}");
    refused.close().await;

    // A window: 100x70 of a pattern.
    let (w, h) = (100, 70);
    let mut mirror = Mirror::create(w, h).unwrap();
    for (i, px) in mirror.pixels_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        px.copy_from_slice(&[(i % 251) as u8, (i / 100) as u8, 7, 255]);
    }
    let pattern = mirror.pixels().to_vec();
    let id = SurfaceId(1);
    comp.say.send((ToDaemon::Surface { id, width: w, height: h, scale: 1.0, opaque: false }, Some(mirror))).unwrap();
    comp.say.send((ToDaemon::Commit { id, serial: 1, damage: vec![Rect::new(0, 0, w, h)] }, None)).unwrap();
    // The model and the blobs open at once; the window's stream after them.
    let window = loop {
        let incoming = client.accept().await.unwrap();
        if incoming.channel == nova_remote_link::Channel::Surface(id) {
            break incoming;
        }
        assert!(matches!(incoming.channel, nova_remote_link::Channel::Model | nova_remote_link::Channel::Blobs), "{:?}", incoming.channel);
    };
    let (mut send, mut recv) = (window.send.unwrap(), window.recv);
    let mut canvas = None;
    loop {
        match recv.next::<surface::ToClient>().await.unwrap().unwrap() {
            surface::ToClient::Size { width, height, .. } => canvas = Some(Canvas::new(width, height)),
            surface::ToClient::Update(update) => {
                let canvas = canvas.as_mut().expect("size first");
                update.tiles.iter().for_each(|t| canvas.apply(t).unwrap());
                if update.done {
                    assert_eq!(update.serial, 1);
                    break;
                }
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(canvas.unwrap().pixels == pattern, "the client's copy is the window");
    assert_eq!(tokio::task::block_in_place(|| comp.hear()), ToCompositor::Read { id, serial: 1 });
    assert!(comp.allowed.borrow().contains(&id), "no frames allowed ahead for the window: {:?}", comp.allowed.borrow());
    send.send(&surface::ToServer::Presented { id, serial: 1 }).await.unwrap();
    assert_eq!(tokio::task::block_in_place(|| comp.hear()), ToCompositor::Surface(surface::ToServer::Presented { id, serial: 1 }));

    let mut keys = client.input().await.unwrap();
    keys.send(&Input::Key { key: Key(30), pressed: true, time: 9 }).await.unwrap();
    assert_eq!(tokio::task::block_in_place(|| comp.hear()), ToCompositor::Input(Input::Key { key: Key(30), pressed: true, time: 9 }));

    // Another client comes with the ticket: it takes the session over.
    let hello2 = Hello::new(Auth::Ticket(ticket), Peer { host: "mac2".into(), ..Peer::default() }, vec![screen]);
    let (answer2, client2) = Client::connect(addr, &attach.fingerprint, &hello2).await.unwrap();
    ticket_of(&answer2);
    let bye = client.control.1.next::<ServerControl>().await.unwrap();
    assert_eq!(bye, Some(ServerControl::Bye(Leave::TakenOver { by: "mac2".into() })));
    assert!(matches!(tokio::task::block_in_place(|| comp.hear()), ToCompositor::Attached { .. }));
    client2.close().await;
    assert_eq!(tokio::task::block_in_place(|| comp.hear()), ToCompositor::Detached);
    // Over the whole connection of the first client, up to its close: the
    // streams after the window's, too.
    let mut late = Vec::new();
    while let Ok(Ok(incoming)) = tokio::time::timeout(Duration::from_secs(20), client.accept()).await {
        late.push(incoming.channel);
    }
    assert!(!late.contains(&nova_remote_link::Channel::Audio), "an Audio stream to a client that did not ask: {late:?}");
    assert_eq!(fake.started(), 0, "no sound captured for a client that hears nothing");
    let _ = std::fs::remove_dir_all(&dir);
}
