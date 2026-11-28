// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The compositor's end of the feed socket (`nova_remote_feed`): it
//! listens, `nova-remoted` connects (one at a time: a new one replaces the
//! last, as after the daemon restarted). Edge-triggered and non-blocking:
//! the socket wakes the loop only when the daemon says something or takes
//! more after being full, and a slow daemon never holds the compositor.
//! If the daemon goes away, every window is held as with no client.

use nova_remote_feed::{blob_fd, conn::Filled, Inbox, Outbox, ToCompositor, ToDaemon};
use smithay::reexports::calloop::{generic::Generic, Interest, LoopHandle, Mode, PostAction, Readiness, RegistrationToken};
use std::{
    io,
    os::{fd::{AsFd, OwnedFd}, unix::net::UnixStream},
    path::Path,
    rc::Rc,
};

/// The daemon's connection.
struct Conn {
    stream: Rc<UnixStream>,
    token: RegistrationToken,
    inbox: Inbox,
    outbox: Outbox,
    /// The daemon said `Attached.daemon.blob_fds`: it takes big bitmaps
    /// by memfd ([`ToDaemon::BlobFd`]).
    blob_fds: bool,
}

/// A bitmap over this goes by memfd ([`ToDaemon::BlobFd`]), not in its
/// [`ToDaemon::Blob`]: a message's frame holds at most `wire::MAX_FRAME`
/// bytes of CBOR, the bitmap's bytes and around them a hundred or so (the
/// variant, the 32-byte id, the lengths). 64 KiB below the limit leaves
/// room to spare, and every bitmap up to it goes in its message as before
/// (to an older daemon too).
const BIG_BLOB: usize = nova_remote_protocol::wire::MAX_FRAME - (64 << 10);

#[derive(Default)]
pub(super) struct Link {
    conn: Option<Conn>,
}

/// What the socket brought: the daemon's messages, and whether it is gone
/// (then the link has no connection, and its source is to be removed).
#[derive(Default)]
pub(super) struct Served {
    pub heard: Vec<ToCompositor>,
    pub closed: bool,
}

impl Link {
    /// A daemon connected on `stream`, watched by the loop as `token`; the
    /// token of the one it replaces, which the caller removes.
    pub fn connected(&mut self, stream: Rc<UnixStream>, token: RegistrationToken) -> Option<RegistrationToken> {
        self.conn.replace(Conn { stream, token, inbox: Inbox::default(), outbox: Outbox::default(), blob_fds: false }).map(|old| old.token)
    }

    /// Queue `msg` for the daemon and write what the socket takes; with no
    /// daemon it is dropped (and `fd` closed). A bitmap over [`BIG_BLOB`]
    /// goes as [`ToDaemon::BlobFd`] with a memfd, to a daemon that said it
    /// takes them; to any other it does not go.
    pub fn send(&mut self, msg: &ToDaemon, fd: Option<OwnedFd>) {
        let Some(conn) = self.conn.as_mut() else { return };
        let by_fd;
        let (msg, fd) = match msg {
            ToDaemon::Blob { id, bytes } if bytes.len() > BIG_BLOB => {
                if !conn.blob_fds {
                    tracing::warn!(?id, bytes = bytes.len(), "remote: nova-remoted takes no bitmap this big (no blob_fds); not sent");
                    return;
                }
                match blob_fd::write(bytes) {
                    Ok(memfd) => {
                        by_fd = ToDaemon::BlobFd { id: *id, len: bytes.len() as u64 };
                        (&by_fd, Some(memfd))
                    }
                    Err(err) => {
                        tracing::warn!(?id, bytes = bytes.len(), %err, "remote: cannot put a bitmap into a memfd; not sent");
                        return;
                    }
                }
            }
            _ => (msg, fd),
        };
        if let Err(err) = conn.outbox.push(msg, fd) {
            tracing::warn!(%err, "remote: a message for nova-remoted does not encode");
            return;
        }
        if let Err(err) = conn.outbox.flush(conn.stream.as_fd()) {
            tracing::info!(%err, "remote: writing to nova-remoted failed; it will be dropped");
        }
    }

    /// The socket is readable or writable: write what waits, read what came.
    pub fn serve(&mut self, ready: Readiness) -> Served {
        let mut served = Served::default();
        let Some(conn) = self.conn.as_mut() else {
            served.closed = true;
            return served;
        };
        if ready.writable {
            if let Err(err) = conn.outbox.flush(conn.stream.as_fd()) {
                tracing::info!(%err, "remote: nova-remoted's socket failed");
                served.closed = true;
            }
        }
        if ready.readable || ready.error {
            loop {
                match conn.inbox.fill(conn.stream.as_fd()) {
                    Ok(Filled::Bytes(_)) => {}
                    Ok(Filled::Closed) => {
                        served.closed = true;
                        break;
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        tracing::info!(%err, "remote: nova-remoted's socket failed");
                        served.closed = true;
                        break;
                    }
                }
            }
            while let Some(msg) = conn.inbox.read::<ToCompositor>() {
                match msg {
                    Ok(msg) => {
                        if let ToCompositor::Attached { daemon, .. } = &msg {
                            conn.blob_fds = daemon.blob_fds;
                        }
                        served.heard.push(msg);
                    }
                    Err(err) if err.is_fatal() => {
                        tracing::warn!(%err, "remote: nova-remoted sent a broken frame");
                        served.closed = true;
                        break;
                    }
                    Err(err) => tracing::debug!(%err, "remote: skipped a message of nova-remoted"),
                }
            }
        }
        if served.closed {
            self.conn = None;
        }
        served
    }
}

/// Listen for `nova-remoted` at `path`; `accepted` hears each connection.
pub(super) fn listen<D: 'static>(handle: &LoopHandle<'static, D>, path: &Path, mut accepted: impl FnMut(&mut D, UnixStream) + 'static) -> anyhow::Result<()> {
    let listener = nova_ipc::Listener::bind(path).map_err(|e| anyhow::anyhow!("the feed socket {}: {e}", path.display()))?;
    handle
        .insert_source(Generic::new(listener, Interest::READ, Mode::Level), move |_, listener, data| {
            loop {
                match listener.accept() {
                    Ok(stream) => accepted(data, stream),
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(PostAction::Continue),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        // Out of descriptors: stop listening rather than spin;
                        // the session goes on without a client.
                        tracing::warn!(%err, "remote: the feed socket cannot accept; no client until NovaOS restarts");
                        return Ok(PostAction::Remove);
                    }
                }
            }
        })
        .map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
    Ok(())
}

/// Watch a daemon's `stream`, edge-triggered: `ready` hears when it can be
/// read or written again.
pub(super) fn watch<D: 'static>(
    handle: &LoopHandle<'static, D>,
    stream: Rc<UnixStream>,
    mut ready: impl FnMut(&mut D, Readiness) -> PostAction + 'static,
) -> Option<RegistrationToken> {
    let source = Generic::new(stream, Interest::BOTH, Mode::Edge);
    handle
        .insert_source(source, move |readiness, _, data| Ok(ready(data, readiness)))
        .map_err(|err| tracing::warn!(error = %err.error, "remote: cannot watch nova-remoted's socket"))
        .ok()
}

#[cfg(test)]
mod tests {
    // ---- T36b ----
    //
    // A shell bitmap too big for a feed message (a 4K wallpaper, 33 MB;
    // `ToDaemon::Blob` goes through `wire::frame`, at most 16 MiB) reaches
    // the daemon whole as `ToDaemon::BlobFd{id, len}` with a memfd; small
    // ones go as `ToDaemon::Blob`, as before. What the daemon end reads is
    // read here with the feed's own `Inbox`.

    use super::*;
    use nova_remote_feed::Mirror;
    use nova_remote_protocol::{
        blob::BlobId,
        hello::{Peer, Screen},
        surface::SurfaceId,
    };
    use serde::Serialize;
    use smithay::reexports::calloop::{ping::make_ping, EventLoop};
    use std::{
        os::unix::fs::FileExt,
        sync::{Arc, Mutex},
    };

    /// Said last: once it is read, everything sent before it was.
    const LAST: ToDaemon = ToDaemon::Gone { id: SurfaceId(99) };

    /// A link connected to a daemon end, and that end (non-blocking).
    fn linked() -> (Link, UnixStream, EventLoop<'static, ()>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        theirs.set_nonblocking(true).unwrap();
        let event_loop = EventLoop::<()>::try_new().unwrap();
        let (_ping, source) = make_ping().unwrap();
        let token = event_loop.handle().insert_source(source, |_, _, _| {}).unwrap();
        let mut link = Link::default();
        assert!(link.connected(Rc::new(ours), token).is_none());
        (link, theirs, event_loop)
    }

    // The daemon's `Attached`, written as the wire shape it must have
    // (`daemon.blob_fds`: it takes `BlobFd` with its memfd), so that the
    // tests read the same before and after the flag exists.
    #[derive(Serialize)]
    struct Takes {
        scenes: bool,
        blob_fds: bool,
    }

    #[derive(Serialize)]
    enum DaemonSays {
        Attached { client: Peer, screens: Vec<Screen>, daemon: Takes },
    }

    /// The daemon end says `Attached` with `daemon`; the link reads it and
    /// passes it on (the adapter attaches the client by it).
    fn attached(link: &mut Link, daemon: &UnixStream, takes: Takes) {
        let mut out = Outbox::default();
        out.push(&DaemonSays::Attached { client: Peer::default(), screens: Vec::new(), daemon: takes }, None).unwrap();
        assert!(out.flush(daemon.as_fd()).unwrap(), "a small message goes at once");
        for _ in 0..1000 {
            let served = link.serve(Readiness { readable: true, writable: false, error: false });
            assert!(!served.closed, "the daemon is there");
            if !served.heard.is_empty() {
                assert!(matches!(served.heard[..], [ToCompositor::Attached { .. }]), "the adapter hears Attached as it came: {:?}", served.heard);
                return;
            }
        }
        panic!("the link never read the daemon's Attached");
    }

    /// What `run` logged, every level, as text.
    fn logs(run: impl FnOnce()) -> String {
        #[derive(Clone)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        // tracing caches each callsite's interest for the process: a global
        // default that wants everything keeps it from caching "never".
        static QUIET_DEFAULT: std::sync::Once = std::sync::Once::new();
        QUIET_DEFAULT.call_once(|| {
            let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());
        });
        let buf = Buf(Arc::new(Mutex::new(Vec::new())));
        let writer = buf.clone();
        let subscriber =
            tracing_subscriber::fmt().with_writer(move || writer.clone()).with_ansi(false).without_time().with_max_level(tracing::Level::TRACE).finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            run()
        });
        let out = buf.0.lock().unwrap().clone();
        String::from_utf8(out).unwrap()
    }

    /// What the daemon reads until [`LAST`], each message with the
    /// descriptor it takes (`Surface` and `BlobFd` carry one), and the
    /// descriptors left over (closed by the inbox as none took them, or
    /// still waiting).
    fn heard(link: &mut Link, daemon: &UnixStream) -> (Vec<(ToDaemon, Option<OwnedFd>)>, usize) {
        let mut inbox = Inbox::default();
        let mut got = Vec::new();
        for _ in 0..100_000 {
            link.serve(Readiness { readable: false, writable: true, error: false });
            match inbox.fill(daemon.as_fd()) {
                Ok(Filled::Bytes(_)) => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                other => panic!("the daemon's end: {other:?}"),
            }
            while let Some(msg) = inbox.read::<ToDaemon>() {
                let msg = msg.unwrap_or_else(|err| panic!("the daemon reads what the compositor says: {err}"));
                if msg == LAST {
                    let mut left = inbox.strays();
                    while inbox.take_fd().is_some() {
                        left += 1;
                    }
                    return (got, left);
                }
                let fd = matches!(msg, ToDaemon::Surface { .. } | ToDaemon::BlobFd { .. }).then(|| inbox.take_fd()).flatten();
                got.push((msg, fd));
            }
        }
        panic!("the last message never came; heard {:?}", got.iter().map(|(m, fd)| (kind(m), fd.is_some())).collect::<Vec<_>>());
    }

    /// A message's kind, without its bytes (a 33 MB `Debug` is no message).
    fn kind(msg: &ToDaemon) -> String {
        match msg {
            ToDaemon::Blob { id, bytes } => format!("Blob {{ id: {id:?}, {} bytes }}", bytes.len()),
            other => format!("{other:?}"),
        }
    }

    /// A 4K picture, every byte telling where it is.
    fn wallpaper() -> Vec<u8> {
        (0..3840 * 2160 * 4).map(|i: usize| (i % 251) as u8).collect()
    }

    /// A window's memory, 2x2, every byte `fill`, and its `Surface`.
    fn window(fill: u8) -> (ToDaemon, Mirror) {
        let mut memory = Mirror::create(2, 2).unwrap();
        memory.pixels_mut().fill(fill);
        (ToDaemon::Surface { id: SurfaceId(8), width: 2, height: 2, scale: 1.0, opaque: false }, memory)
    }

    /// The acceptance: the 4K wallpaper the shell's scene names reaches the
    /// daemon whole, as `BlobFd{id, len}` with a memfd holding its bytes;
    /// what was sent after it comes after it (the frame that names it
    /// finds it there), and the window after it gets its own memory.
    #[test]
    fn a_4k_wallpaper_reaches_the_daemon_whole_through_a_memfd() {
        let (mut link, daemon, _loop) = linked();
        attached(&mut link, &daemon, Takes { scenes: false, blob_fds: true });
        let wall = wallpaper();
        assert!(wall.len() > nova_remote_protocol::wire::MAX_FRAME, "over what one feed message carries");
        let id = BlobId::of(&wall);
        let (surface, memory) = window(5);
        link.send(&ToDaemon::Blob { id, bytes: wall.clone() }, None);
        link.send(&ToDaemon::Model(vec![1, 2, 3]), None);
        link.send(&surface, Some(memory.fd().try_clone_to_owned().unwrap()));
        link.send(&LAST, None);

        let (got, left) = heard(&mut link, &daemon);
        let kinds: Vec<_> = got.iter().map(|(m, fd)| (kind(m), fd.is_some())).collect();
        assert_eq!(got.len(), 3, "the wallpaper, the model, the window: {kinds:?}");
        let [(blob, fd), (model, _), (window, window_fd)] = <[_; 3]>::try_from(got).unwrap();
        assert_eq!(blob, ToDaemon::BlobFd { id, len: wall.len() as u64 }, "the wallpaper first, by memfd: {kinds:?}");
        let file = std::fs::File::from(fd.expect("the wallpaper's memfd came with it"));
        assert!(file.metadata().unwrap().len() >= wall.len() as u64, "the memfd holds the whole wallpaper");
        let mut bytes = vec![0; wall.len()];
        file.read_exact_at(&mut bytes, 0).expect("the wallpaper's bytes from the memfd's start");
        assert!(bytes == wall, "the memfd holds the wallpaper's bytes as they were");
        assert_eq!(model, ToDaemon::Model(vec![1, 2, 3]), "what was said after the wallpaper comes after it");
        assert_eq!(window, surface);
        let theirs = Mirror::open(window_fd.expect("the window came with its memory"), 2, 2).unwrap();
        assert_eq!(theirs.pixels(), &[5; 16], "the window's own memory, not the wallpaper's");
        assert_eq!(left, 0, "no descriptor without its message");
    }

    /// Small pictures (an icon) go as before: `Blob{id, bytes}` in the
    /// message itself, no memfd.
    #[test]
    fn small_pictures_go_as_before() {
        let (mut link, daemon, _loop) = linked();
        let icon: Vec<u8> = (0..64 * 64 * 4).map(|i: usize| (i % 7) as u8).collect();
        let id = BlobId::of(&icon);
        let (surface, memory) = window(6);
        link.send(&ToDaemon::Blob { id, bytes: icon.clone() }, None);
        link.send(&surface, Some(memory.fd().try_clone_to_owned().unwrap()));
        link.send(&LAST, None);

        let (got, left) = heard(&mut link, &daemon);
        let kinds: Vec<_> = got.iter().map(|(m, fd)| (kind(m), fd.is_some())).collect();
        assert_eq!(got.len(), 2, "{kinds:?}");
        let [(blob, _), (window, window_fd)] = <[_; 2]>::try_from(got).unwrap();
        assert!(blob == ToDaemon::Blob { id, bytes: icon }, "the icon in the message itself: {kinds:?}");
        assert_eq!(window, surface);
        let theirs = Mirror::open(window_fd.expect("the window came with its memory"), 2, 2).unwrap();
        assert_eq!(theirs.pixels(), &[6; 16], "the window's own memory");
        assert_eq!(left, 0, "no memfd for a small picture");
    }

    /// A daemon that did not say `daemon.blob_fds` (an older one: it would
    /// leave the memfd in its queue of descriptors, and the next window
    /// would get the wallpaper's memory) gets no `BlobFd`: the big picture
    /// does not go, with a warning naming its size — turned away because
    /// the daemon takes no memfd, not dropped by the frame limit. What was
    /// said after it goes on, the window with its own memory. Another
    /// feature (`scenes`) is not this one.
    #[test]
    fn a_daemon_that_takes_no_blob_fds_gets_no_big_picture_and_a_warning() {
        let said = logs(|| {
            let (mut link, daemon, _loop) = linked();
            attached(&mut link, &daemon, Takes { scenes: true, blob_fds: false });
            let wall = wallpaper();
            let (surface, memory) = window(5);
            link.send(&ToDaemon::Blob { id: BlobId::of(&wall), bytes: wall }, None);
            link.send(&ToDaemon::Model(vec![1, 2, 3]), None);
            link.send(&surface, Some(memory.fd().try_clone_to_owned().unwrap()));
            link.send(&LAST, None);

            let (got, left) = heard(&mut link, &daemon);
            let kinds: Vec<_> = got.iter().map(|(m, fd)| (kind(m), fd.is_some())).collect();
            assert_eq!(got.len(), 2, "the model, the window; nothing of the wallpaper: {kinds:?}");
            let [(model, _), (window, window_fd)] = <[_; 2]>::try_from(got).unwrap();
            assert_eq!(model, ToDaemon::Model(vec![1, 2, 3]), "{kinds:?}");
            assert_eq!(window, surface);
            let theirs = Mirror::open(window_fd.expect("the window came with its memory"), 2, 2).unwrap();
            assert_eq!(theirs.pixels(), &[5; 16], "the window's own memory");
            assert_eq!(left, 0, "no descriptor without its message");
        });
        let size = (3840 * 2160 * 4).to_string();
        let warned: Vec<_> = said.lines().filter(|l| l.contains("WARN")).collect();
        assert!(
            warned.iter().any(|l| l.contains(&size) && !l.contains("does not encode")),
            "a warning that the {size}-byte picture does not go to this daemon (not the frame limit's): {said}"
        );
    }

    /// A daemon that takes memfds still gets small pictures (an icon) in
    /// the message itself.
    #[test]
    fn small_pictures_go_in_the_message_to_a_daemon_that_takes_blob_fds() {
        let (mut link, daemon, _loop) = linked();
        attached(&mut link, &daemon, Takes { scenes: false, blob_fds: true });
        let icon: Vec<u8> = (0..64 * 64 * 4).map(|i: usize| (i % 7) as u8).collect();
        let id = BlobId::of(&icon);
        link.send(&ToDaemon::Blob { id, bytes: icon.clone() }, None);
        link.send(&LAST, None);

        let (got, left) = heard(&mut link, &daemon);
        let kinds: Vec<_> = got.iter().map(|(m, fd)| (kind(m), fd.is_some())).collect();
        assert_eq!(got.len(), 1, "{kinds:?}");
        assert!(got[0].0 == ToDaemon::Blob { id, bytes: icon }, "the icon in the message itself: {kinds:?}");
        assert_eq!(left, 0, "no memfd for a small picture");
    }

    /// What one daemon said of itself is not the next one's: a daemon that
    /// replaces it and has not said `Attached` yet gets no `BlobFd`.
    #[test]
    fn a_new_daemon_has_not_said_it_takes_blob_fds() {
        let (mut link, old, event_loop) = linked();
        attached(&mut link, &old, Takes { scenes: false, blob_fds: true });
        let (ours, daemon) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        daemon.set_nonblocking(true).unwrap();
        let (_ping, source) = make_ping().unwrap();
        let token = event_loop.handle().insert_source(source, |_, _, _| {}).unwrap();
        assert!(link.connected(Rc::new(ours), token).is_some(), "it replaces the old one");

        let wall = wallpaper();
        link.send(&ToDaemon::Blob { id: BlobId::of(&wall), bytes: wall }, None);
        link.send(&ToDaemon::Model(vec![4]), None);
        link.send(&LAST, None);
        let (got, left) = heard(&mut link, &daemon);
        let kinds: Vec<_> = got.iter().map(|(m, fd)| (kind(m), fd.is_some())).collect();
        assert_eq!(kinds, [(kind(&ToDaemon::Model(vec![4])), false)], "nothing of the wallpaper to a daemon that said nothing yet");
        assert_eq!(left, 0, "no memfd");
    }
}
