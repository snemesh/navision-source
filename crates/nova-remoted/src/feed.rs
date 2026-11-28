// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The daemon's end of the compositor's feed socket
//! (`nova_remote_feed::socket_path`): connected while a client is attached,
//! read and written by one task. Messages from the compositor become
//! [`Event::Feed`]; a closed socket is [`Event::FeedClosed`].
//!
//! And a program's scene socket (`ToDaemon::Scene`), the same way: its
//! messages reach the hub as their bytes ([`Event::App`]), weighed there
//! before they are read (`scenes`); a message longer than
//! `wire::MAX_FRAME` ends the socket before its body is kept.

use crate::hub::Event;
use nova_remote_feed::{app::ToApp, blob_fd, conn::Filled, Inbox, Outbox, ToCompositor, ToDaemon};
use nova_remote_protocol::surface::SurfaceId;
use std::{
    io,
    os::fd::{AsFd, OwnedFd},
    path::Path,
};
use tokio::{io::Interest, net::UnixStream, sync::mpsc};

/// The compositor, as the hub talks to it.
pub struct Feed {
    out: mpsc::UnboundedSender<ToCompositor>,
}

impl Feed {
    /// Queue a message; one to a compositor that is gone is dropped (the
    /// hub hears [`Event::FeedClosed`] then).
    pub fn send(&self, msg: ToCompositor) {
        let _ = self.out.send(msg);
    }
}

/// Connect to the compositor at `path`; `generation` names this connection
/// in its events.
pub async fn connect(path: &Path, generation: u64, events: mpsc::UnboundedSender<Event>) -> io::Result<Feed> {
    let stream = UnixStream::connect(path).await?;
    // Unbounded: the hub sends the compositor input and acknowledgements,
    // each answering one thing the client or the compositor did, and a
    // local socket drains them as fast as they come.
    let (out, mut rx) = mpsc::unbounded_channel::<ToCompositor>();
    tokio::spawn(async move {
        let why = run(&stream, &mut rx, &events).await;
        tracing::info!(reason = %why.map_or_else(|e| e.to_string(), |()| "closed".into()), "remote: compositor feed ended");
        let _ = events.send(Event::FeedClosed(generation));
    });
    Ok(Feed { out })
}

/// A program's scene socket, as the hub talks to it.
pub struct Program {
    out: mpsc::UnboundedSender<ToApp>,
}

impl Program {
    /// Queue a message; one to a program that is gone is dropped (the hub
    /// hears [`Event::AppClosed`] then).
    pub fn send(&self, msg: ToApp) {
        let _ = self.out.send(msg);
    }
}

/// Read and write window `id`'s program on `socket` (its end from the
/// compositor's `Scene`); `tag` names this socket in its events.
pub fn program(id: SurfaceId, tag: u64, socket: OwnedFd, events: mpsc::UnboundedSender<Event>) -> io::Result<Program> {
    let std = std::os::unix::net::UnixStream::from(socket);
    std.set_nonblocking(true)?;
    let stream = UnixStream::from_std(std)?;
    let (out, mut rx) = mpsc::unbounded_channel::<ToApp>();
    tokio::spawn(async move {
        let why = run_program(id, tag, &stream, &mut rx, &events).await;
        tracing::info!(window = id.0, reason = %why.map_or_else(|e| e.to_string(), |()| "closed".into()), "remote: a program's scene socket ended");
        let _ = events.send(Event::AppClosed(id, tag));
    });
    Ok(Program { out })
}

async fn run_program(
    id: SurfaceId,
    tag: u64,
    stream: &UnixStream,
    rx: &mut mpsc::UnboundedReceiver<ToApp>,
    events: &mpsc::UnboundedSender<Event>,
) -> io::Result<()> {
    let (mut inbox, mut outbox) = (Inbox::default(), Outbox::default());
    loop {
        tokio::select! {
            ready = stream.readable() => {
                ready?;
                match stream.try_io(Interest::READABLE, || inbox.fill(stream.as_fd())) {
                    Ok(Filled::Closed) => return Ok(()),
                    Ok(Filled::Bytes(_)) => {}
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                    Err(err) => return Err(err),
                }
                while let Some(bytes) = inbox.read_bytes() {
                    let bytes = bytes.map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
                    // A bitmap's memfd comes with it.
                    let fd = crate::scenes::carries_fd(&bytes).then(|| inbox.take_fd()).flatten();
                    if events.send(Event::App(id, tag, bytes, fd)).is_err() {
                        return Ok(());
                    }
                }
            }
            msg = rx.recv() => match msg {
                Some(msg) => outbox.push(&msg, None).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
                // The hub let the program go.
                None => return Ok(()),
            },
            ready = stream.writable(), if !outbox.is_empty() => {
                ready?;
                let flushed = stream.try_io(Interest::WRITABLE, || match outbox.flush(stream.as_fd())? {
                    true => Ok(()),
                    false => Err(io::ErrorKind::WouldBlock.into()),
                });
                match flushed {
                    Err(err) if err.kind() != io::ErrorKind::WouldBlock => return Err(err),
                    _ => {}
                }
            }
        }
    }
}

async fn run(stream: &UnixStream, rx: &mut mpsc::UnboundedReceiver<ToCompositor>, events: &mpsc::UnboundedSender<Event>) -> io::Result<()> {
    let (mut inbox, mut outbox) = (Inbox::default(), Outbox::default());
    let mut hub_gone = false;
    loop {
        tokio::select! {
            ready = stream.readable() => {
                ready?;
                match stream.try_io(Interest::READABLE, || inbox.fill(stream.as_fd())) {
                    Ok(Filled::Closed) => return Ok(()),
                    Ok(Filled::Bytes(_)) => {}
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                    Err(err) => return Err(err),
                }
                while let Some(msg) = inbox.read::<ToDaemon>() {
                    match msg {
                        // A big bitmap: its bytes from its memfd, for the hub
                        // as a small one comes.
                        Ok(ToDaemon::BlobFd { id, len }) => {
                            let Some(memfd) = inbox.take_fd() else {
                                tracing::warn!(?id, len, "remote: a bitmap of the compositor came without its memfd; skipped");
                                continue;
                            };
                            match blob_fd::read(memfd, len) {
                                Ok(bytes) => {
                                    if events.send(Event::Feed(ToDaemon::Blob { id, bytes }, None)).is_err() {
                                        return Ok(());
                                    }
                                }
                                Err(err) => tracing::warn!(?id, len, %err, "remote: cannot read a bitmap's memfd; skipped"),
                            }
                        }
                        Ok(msg) => {
                            // A window's memory, or a program's scene socket.
                            let carries = matches!(msg, ToDaemon::Surface { .. } | ToDaemon::Scene { .. });
                            let fd = carries.then(|| inbox.take_fd()).flatten();
                            if events.send(Event::Feed(msg, fd)).is_err() {
                                return Ok(());
                            }
                        }
                        Err(err) if err.is_fatal() => return Err(io::Error::new(io::ErrorKind::InvalidData, err)),
                        Err(err) => tracing::debug!(%err, "remote: skipped a compositor message"),
                    }
                }
            }
            msg = rx.recv(), if !hub_gone => match msg {
                Some(msg) => outbox.push(&msg, None).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
                None => hub_gone = true,
            },
            ready = stream.writable(), if !outbox.is_empty() => {
                ready?;
                let flushed = stream.try_io(Interest::WRITABLE, || match outbox.flush(stream.as_fd())? {
                    true => Ok(()),
                    false => Err(io::ErrorKind::WouldBlock.into()),
                });
                match flushed {
                    Err(err) if err.kind() != io::ErrorKind::WouldBlock => return Err(err),
                    _ => {}
                }
            }
        }
        if hub_gone && outbox.is_empty() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_remote_feed::Mirror;
    use nova_remote_protocol::surface::SurfaceId;
    use serde::Serialize;
    use std::{
        os::{
            fd::OwnedFd,
            unix::{fs::FileTypeExt, net::UnixStream as StdStream},
        },
        time::Duration,
    };

    // T10: what the compositor says of a program's scene, written as the
    // wire shape it must have, so that the fake compositor can say it
    // before and after `nova_remote_feed::ToDaemon` knows it.
    #[derive(Serialize)]
    enum SceneKind {
        App,
    }

    #[derive(Serialize)]
    enum SceneSays {
        Scene { id: SurfaceId, kind: SceneKind },
        SceneCommit { id: SurfaceId, serial: u64, seq: u64 },
    }

    fn is_socket(fd: OwnedFd) -> bool {
        std::fs::File::from(fd).metadata().unwrap().file_type().is_socket()
    }

    /// A program's scene socket comes with `Scene` and is taken with it:
    /// the window that follows gets its own memory, not the scene's socket,
    /// and the feed goes on. The daemon does nothing with scenes yet.
    #[tokio::test]
    async fn a_scene_takes_its_descriptor_and_the_feed_goes_on() {
        let path = std::env::temp_dir().join(format!("nova-remoted-t10-feed-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let feed = connect(&path, 1, tx).await.unwrap();
        let (comp, _) = listener.accept().unwrap();
        let _ = std::fs::remove_file(&path);

        let (program_end, daemon_end) = StdStream::pair().unwrap();
        let mut window = Mirror::create(2, 2).unwrap();
        window.pixels_mut().fill(5);
        let mut out = Outbox::default();
        out.push(&SceneSays::Scene { id: SurfaceId(7), kind: SceneKind::App }, Some(OwnedFd::from(daemon_end))).unwrap();
        out.push(&SceneSays::SceneCommit { id: SurfaceId(7), serial: 3, seq: 1 }, None).unwrap();
        let surface = ToDaemon::Surface { id: SurfaceId(8), width: 2, height: 2, scale: 1.0, opaque: false };
        out.push(&surface, Some(window.fd().try_clone_to_owned().unwrap())).unwrap();
        while !out.flush(comp.as_fd()).unwrap() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }

        let mut memory = None;
        while memory.is_none() {
            let event = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("the window within 5 s").expect("the feed task lives");
            match event {
                Event::Feed(ToDaemon::Surface { id, .. }, fd) => {
                    assert_eq!(id, SurfaceId(8));
                    memory = Some(fd.expect("the window came with its memory"));
                }
                // A scene's message, if the feed passes it on: its socket
                // goes with it and nothing else does.
                Event::Feed(other, Some(fd)) => assert!(is_socket(fd), "only the scene's socket rides with {other:?}"),
                Event::FeedClosed(_) => panic!("the feed closed on a scene message"),
                _ => {}
            }
        }
        let memory = memory.unwrap();
        let theirs = Mirror::open(memory, 2, 2).expect("the window's memory, not the scene's socket");
        assert_eq!(theirs.pixels(), &[5; 16]);

        // The feed is still up: a message after reaches the compositor.
        feed.send(ToCompositor::Detached);
        let mut inbox = nova_remote_feed::Inbox::default();
        comp.set_nonblocking(true).unwrap();
        let heard = loop {
            match inbox.fill(comp.as_fd()) {
                Ok(Filled::Bytes(_)) => {}
                Ok(Filled::Closed) => panic!("the daemon closed the feed"),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => tokio::time::sleep(Duration::from_millis(1)).await,
                Err(err) => panic!("{err}"),
            }
            if let Some(msg) = inbox.read::<ToCompositor>() {
                break msg.unwrap();
            }
        };
        assert_eq!(heard, ToCompositor::Detached);
        drop(program_end);
    }

    // ---- T36b ----
    //
    // A shell bitmap too big for a feed message (a 4K wallpaper, 33 MB)
    // comes as `BlobFd{id, len}` with a memfd. The feed reads its bytes
    // and hands the hub `Blob{id, bytes}`, as a small one comes, so the
    // hub keeps it for the client as any other; the memfd is taken with
    // its message, never by the window after it.

    use crate::blobs::{self, tests::logged, Blobs};
    use nova_remote_protocol::{blob::{Blob, BlobId}, hello::Takes};
    use std::{io::Seek, sync::atomic::{AtomicU32, Ordering}};
    use tracing::Level;

    /// A fake compositor: the daemon's feed connected to it, the hub's
    /// events, and the compositor's end.
    async fn compositor() -> (Feed, mpsc::UnboundedReceiver<Event>, StdStream) {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("nova-remoted-t36b-feed-{}-{n}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let feed = connect(&path, 1, tx).await.unwrap();
        let (comp, _) = listener.accept().unwrap();
        let _ = std::fs::remove_file(&path);
        (feed, rx, comp)
    }

    /// Write everything `out` holds to the daemon.
    async fn say(out: &mut Outbox, comp: &StdStream) {
        while !out.flush(comp.as_fd()).unwrap() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    /// What the hub hears until the window `SurfaceId(8)`: the messages
    /// before it, and the window's memory.
    async fn until_the_window(rx: &mut mpsc::UnboundedReceiver<Event>) -> (Vec<(ToDaemon, Option<OwnedFd>)>, OwnedFd) {
        let mut before = Vec::new();
        loop {
            let event = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("the window within 5 s").expect("the feed task lives");
            match event {
                Event::Feed(ToDaemon::Surface { id: SurfaceId(8), .. }, fd) => return (before, fd.expect("the window came with its memory")),
                Event::Feed(msg, fd) => before.push((msg, fd)),
                Event::FeedClosed(_) => panic!("the feed closed; heard {:?}", kinds(&before)),
                _ => {}
            }
        }
    }

    /// The messages' kinds, without their bytes (a 33 MB `Debug` is no message).
    fn kinds(heard: &[(ToDaemon, Option<OwnedFd>)]) -> Vec<String> {
        let kind = |msg: &ToDaemon| match msg {
            ToDaemon::Blob { id, bytes } => format!("Blob {{ id: {id:?}, {} bytes }}", bytes.len()),
            other => format!("{other:?}"),
        };
        heard.iter().map(|(msg, fd)| format!("{} {}", kind(msg), if fd.is_some() { "+ fd" } else { "" })).collect()
    }

    /// A window `SurfaceId(8)`, 2x2, every byte `fill`: its `Surface`, then
    /// its memory, queued in `out`.
    fn window(out: &mut Outbox, fill: u8) -> Mirror {
        let mut memory = Mirror::create(2, 2).unwrap();
        memory.pixels_mut().fill(fill);
        let surface = ToDaemon::Surface { id: SurfaceId(8), width: 2, height: 2, scale: 1.0, opaque: false };
        out.push(&surface, Some(memory.fd().try_clone_to_owned().unwrap())).unwrap();
        memory
    }

    fn the_window_is(memory: OwnedFd, fill: u8) {
        let theirs = Mirror::open(memory, 2, 2).expect("the window's memory");
        assert_eq!(theirs.pixels(), &[fill; 16], "the window's own memory, not a picture's");
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    fn warns(lines: &[(Level, String)]) -> Vec<&str> {
        lines.iter().filter(|(level, _)| *level == Level::WARN).map(|(_, line)| line.as_str()).collect()
    }

    /// The acceptance: a 4K wallpaper (33 MB) by memfd reaches the hub
    /// whole, as `Blob{id, bytes}`, and from the hub's store the client
    /// gets it whole in parts; an icon before it comes as before, and the
    /// window after it gets its own memory. The compositor may have
    /// written the memfd with `write`: its offset is at the end, and the
    /// daemon reads from the start all the same.
    #[tokio::test]
    async fn a_4k_wallpaper_by_memfd_reaches_the_hub_and_the_client_whole() {
        let (_feed, mut rx, comp) = compositor().await;
        let (w, h) = (3840, 2160);
        let mut wall = Mirror::create(w, h).unwrap();
        for (i, byte) in wall.pixels_mut().iter_mut().enumerate() {
            *byte = (i % 251) as u8;
        }
        let bytes = wall.pixels().to_vec();
        assert!(bytes.len() > nova_remote_protocol::wire::MAX_FRAME, "over what one feed message carries");
        let id = BlobId::of(&bytes);
        let memfd = wall.fd().try_clone_to_owned().unwrap();
        // The descriptor shares its offset with the compositor's: as after a `write` of every byte.
        std::fs::File::from(memfd.try_clone().unwrap()).seek(std::io::SeekFrom::End(0)).unwrap();
        let icon: Vec<u8> = (0..64 * 64 * 4).map(|i: usize| (i % 7) as u8).collect();
        let icon_id = BlobId::of(&icon);

        let mut out = Outbox::default();
        out.push(&ToDaemon::Blob { id: icon_id, bytes: icon.clone() }, None).unwrap();
        out.push(&ToDaemon::BlobFd { id, len: bytes.len() as u64 }, Some(memfd)).unwrap();
        let _memory = window(&mut out, 5);
        say(&mut out, &comp).await;

        let (before, memory) = until_the_window(&mut rx).await;
        let said = kinds(&before);
        assert_eq!(before.len(), 2, "the icon, the wallpaper: {said:?}");
        let [(first, first_fd), (second, second_fd)] = <[_; 2]>::try_from(before).unwrap();
        assert!(first == ToDaemon::Blob { id: icon_id, bytes: icon } && first_fd.is_none(), "the icon as it came: {said:?}");
        let ToDaemon::Blob { id: got, bytes: got_bytes } = second else { panic!("the wallpaper as Blob{{id, bytes}} for the hub: {said:?}") };
        assert!(second_fd.is_none(), "the hub gets the wallpaper's bytes, its memfd is the feed's: {said:?}");
        assert_eq!(got, id);
        assert_eq!(got_bytes.len(), bytes.len(), "the whole wallpaper");
        assert!(got_bytes == bytes, "the wallpaper's bytes as the compositor wrote them, from the memfd's start");
        the_window_is(memory, 5);

        // From the hub's store to a client that joins parts: whole.
        let mut store = Blobs::default();
        store.put(id, got_bytes);
        let kept = store.get(&id).expect("the hub keeps the wallpaper for the client");
        let mut joined = Vec::new();
        for msg in blobs::messages(Takes { packed: false, parts: true }, id, kept) {
            let Blob::Part { hash, bytes, .. } = msg else { panic!("a 4K wallpaper goes to the client in parts") };
            assert_eq!(hash, id);
            joined.extend_from_slice(&bytes);
        }
        assert!(joined == bytes && BlobId::of(&joined) == id, "the client joins the whole wallpaper: {} of {} bytes", joined.len(), bytes.len());
    }

    /// A memfd shorter than the `len` its message says: a warning naming
    /// the length, nothing of it reaches the hub, and the feed goes on —
    /// the window after it gets its own memory.
    #[test]
    fn a_blob_memfd_shorter_than_it_says_is_skipped_with_a_warning() {
        let ((), lines) = logged(|| {
            runtime().block_on(async {
                let (_feed, mut rx, comp) = compositor().await;
                let short = Mirror::create(32, 32).unwrap();
                let mut out = Outbox::default();
                let says = ToDaemon::BlobFd { id: BlobId::of(b"short"), len: 1 << 20 };
                out.push(&says, Some(short.fd().try_clone_to_owned().unwrap())).unwrap();
                let _memory = window(&mut out, 7);
                say(&mut out, &comp).await;

                let (before, memory) = until_the_window(&mut rx).await;
                assert!(before.is_empty(), "nothing of a memfd of 4096 bytes said to hold 1048576: {:?}", kinds(&before));
                the_window_is(memory, 7);
            })
        });
        let warned = warns(&lines).join("\n");
        assert!(warned.contains("1048576"), "a warning names the length it said: {lines:#?}");
    }

    /// `BlobFd` that came without its memfd: a warning, nothing of it
    /// reaches the hub, and the feed goes on.
    #[test]
    fn a_blob_without_its_memfd_is_skipped_with_a_warning() {
        let ((), lines) = logged(|| {
            runtime().block_on(async {
                let (_feed, mut rx, comp) = compositor().await;
                let mut out = Outbox::default();
                out.push(&ToDaemon::BlobFd { id: BlobId::of(b"lost"), len: 4096 }, None).unwrap();
                out.push(&ToDaemon::Model(vec![7]), None).unwrap();
                say(&mut out, &comp).await;

                let mut heard = Vec::new();
                loop {
                    let event = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("the model within 5 s").expect("the feed task lives");
                    match event {
                        Event::Feed(ToDaemon::Model(cbor), _) => {
                            assert_eq!(cbor, [7]);
                            break;
                        }
                        Event::Feed(msg, fd) => heard.push((msg, fd)),
                        Event::FeedClosed(_) => panic!("the feed closed on a blob without its memfd"),
                        _ => {}
                    }
                }
                assert!(heard.is_empty(), "nothing of a blob without its memfd: {:?}", kinds(&heard));
            })
        });
        assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");
    }

    /// This daemon reads `BlobFd` with its memfd, so it says so: every
    /// `Attached` the hub sends the compositor names `blob_fds: true` in
    /// its `daemon` (the compositor sends `BlobFd` only to a daemon that
    /// said it). Read from the hub's text: `Attached` goes out only when a
    /// client is welcomed over QUIC.
    #[test]
    fn the_daemon_says_it_takes_blob_fds() {
        let hub = include_str!("hub.rs");
        let code = &hub[..hub.find("#[cfg(test)]").expect("the hub's tests")];
        let said: Vec<&str> = code.match_indices("ToCompositor::Attached {").map(|(at, _)| &code[at..at + code[at..].find(';').unwrap()]).collect();
        assert!(!said.is_empty(), "the hub says Attached");
        for attached in said {
            assert!(attached.contains("blob_fds: true"), "the daemon says it takes memfds: {attached}");
        }
    }
}
