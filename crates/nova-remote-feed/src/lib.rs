// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the compositor and `nova-remoted` say to each other on one
//! machine (`docs/REMOTE.md`). The compositor (`nova-comp --backend
//! remote`) listens on [`socket_path`]; `nova-remoted` connects while a
//! client is attached. The compositor never touches the network and never
//! encodes: it copies a window's committed pixels into shared memory
//! ([`Mirror`]) on a worker thread and says which rows changed; the daemon
//! encodes and sends them, and says when it has read them. If the daemon
//! dies, the compositor sees the socket close and holds the windows, as
//! with no client; the session goes on.
//!
//! Messages are the protocol's frames (`u32` length + CBOR,
//! [`nova_remote_protocol::wire`]); a window's shared memory travels as a
//! file descriptor (`SCM_RIGHTS`) with its [`ToDaemon::Surface`]
//! ([`conn`]).
//!
//! ```text
//! compositor                          nova-remoted                client
//!   ←──────── Attached{screens} ───────  ←── Hello (QUIC)
//!   ── Surface{id, size} + memfd ─────→
//!   ── Commit{id, serial, damage} ────→  tiles ──────────────────→
//!   ←────────── Read{id, serial} ──────   (memfd free for the next commit)
//!   ←── Surface(Presented{id, serial}) ←── Presented
//!   frame callback to the window
//! ```

pub mod app;
pub mod blob_fd;
pub mod conn;
mod mirror;

pub use conn::{Inbox, Outbox};
pub use mirror::Mirror;

use nova_remote_protocol::{
    blob::BlobId,
    hello::{Offers, Peer, Screen},
    scene::Lenient,
    surface::{Rect, SurfaceId},
    Input, PointerMotion,
};
use serde::{Deserialize, Serialize};
use std::{ffi::OsStr, path::PathBuf};

/// Compositor → `nova-remoted`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToDaemon {
    /// The compositor's session, first on a new connection.
    Session {
        /// Names the session in the client's list (the machine's name).
        name: String,
        build: String,
        /// What the compositor lets the client do beyond the plain input,
        /// for the daemon's `Welcome.server`. Nothing from an older one.
        #[serde(default)]
        offers: Offers,
    },
    /// A window's pixels from now on live in the shared memory that comes
    /// with this message: `width` × `height` BGRA pixels, rows without
    /// padding. Sent for a new window and when its buffer's size changes;
    /// what the daemon had of the window before is dropped.
    Surface {
        id: SurfaceId,
        width: u32,
        height: u32,
        /// Buffer pixels per logical point.
        scale: f64,
        /// XRGB: the alpha bytes mean nothing.
        opaque: bool,
    },
    /// The shared memory of `id` holds its commit `serial`; `damage` (buffer
    /// pixels) changed since the commit before. The compositor writes the
    /// memory again only after [`ToCompositor::Read`].
    Commit { id: SurfaceId, serial: u64, damage: Vec<Rect> },
    /// The window is gone.
    Gone { id: SurfaceId },
    /// A message for the model channel: the CBOR of a
    /// `nova_remote_protocol::scene::ToClient`, passed on as it is.
    Model(#[serde(with = "serde_bytes")] Vec<u8>),
    /// The pixels of a bitmap the scene names, for the blob channel.
    Blob {
        id: BlobId,
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
    /// The pixels of a bitmap the scene names that are too big for a
    /// message ([`ToDaemon::Blob`] goes through `wire::frame`, at most
    /// 16 MiB; a 4K wallpaper is 33 MB): its first `len` bytes are in the
    /// memfd that comes with this message ([`blob_fd`]). Sent only when
    /// [`Attached`](ToCompositor::Attached) said `daemon.blob_fds`.
    BlobFd { id: BlobId, len: u64 },
    /// Window `id`'s program draws a scene of `kind` from now on: its end
    /// of the socket pair (`nova-remote-scene-v1`, [`app`]) comes with
    /// this message. Sent only when [`Attached`](ToCompositor::Attached)
    /// said `daemon.scenes`.
    Scene { id: SurfaceId, kind: Lenient<SceneKind> },
    /// The program's scene frame `seq` of window `id` is the window's
    /// commit `serial` (the compositor numbers every commit of a window).
    SceneCommit { id: SurfaceId, serial: u64, seq: u32 },
}

/// Who draws a window's scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SceneKind {
    /// A `nova-app` program.
    App,
}

/// What this daemon takes besides windows' pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Features {
    /// Programs' scenes ([`ToDaemon::Scene`]).
    #[serde(default)]
    pub scenes: bool,
    /// Big bitmaps by memfd ([`ToDaemon::BlobFd`]). A daemon before it
    /// would leave the memfd in its queue of descriptors, and the next
    /// window would get it for its memory.
    #[serde(default)]
    pub blob_fds: bool,
}

/// `nova-remoted` → compositor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToCompositor {
    /// A client attached (or took the session over from another): its
    /// screens become the virtual monitors, its windows are sent whole.
    Attached {
        client: Peer,
        screens: Vec<Screen>,
        /// An old daemon says nothing: no scenes.
        #[serde(default)]
        daemon: Features,
    },
    /// No client any more (it left, or its connection was lost): nothing
    /// is encoded and the windows hear no frame callbacks until one comes.
    Detached,
    /// The client's screens changed.
    Screens(Vec<Screen>),
    /// The daemon has read commit `serial` of `id` from shared memory.
    Read { id: SurfaceId, serial: u64 },
    /// What the client said of a window: presented, shown or hidden, lost.
    Surface(nova_remote_protocol::surface::ToServer),
    /// What the client said on the model channel: the CBOR of a
    /// `nova_remote_protocol::scene::ToServer`.
    Model(#[serde(with = "serde_bytes")] Vec<u8>),
    Input(Input),
    /// Pointer motion, stale datagrams already dropped.
    Pointer(PointerMotion),
    /// Window `id` may commit serials up to `up_to`: the compositor gives
    /// it frame callbacks while its last commit is below `up_to`, not only
    /// after `Presented`. Never goes down; a new `Attached` forgets it. An
    /// older compositor skips it and stays on its rule "after `Presented`".
    Allow { id: SurfaceId, up_to: u64 },
    /// The shell's scene may have `scene_frames` frames not yet shown by
    /// the client (without it: one).
    Pace { scene_frames: u32 },
}

/// The compositor's end for Wayland socket `wayland`: beside its control
/// socket (`nova_ipc::socket_path_for`), `remote.sock` for the desktop's,
/// `remote-<name>.sock` for any other.
pub fn socket_path(wayland: Option<&OsStr>) -> PathBuf {
    let control = nova_ipc::socket_path_for(wayland);
    let name = control.file_name().map(|n| n.to_string_lossy().replacen("comp", "remote", 1)).unwrap_or_else(|| "remote.sock".into());
    control.with_file_name(name)
}

/// The feed `nova-remoted` connects to when started from `WAYLAND_DISPLAY`
/// `wayland`: over SSH (none) or from the desktop's terminal (the
/// desktop's), the remote desk's (`nova_ipc::REMOTE_WAYLAND`): the
/// desktop on the monitor is never a Remote Navision server (#677).
pub fn feed_for(wayland: Option<&OsStr>) -> PathBuf {
    let desk = wayland.and_then(|w| std::path::Path::new(w).file_name()).is_none_or(|n| n == nova_ipc::DESKTOP_WAYLAND);
    socket_path(if desk { Some(OsStr::new(nova_ipc::REMOTE_WAYLAND)) } else { wayland })
}

/// Where `nova-remoted` takes requests of `nova-remote attach`, beside the
/// desktop compositor's sockets.
pub fn door_path() -> PathBuf {
    socket_path(None).with_file_name("remoted.sock")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_remote_protocol::wire;

    #[test]
    fn every_compositor_has_its_own_feed_socket() {
        let desk = socket_path(None);
        let other = socket_path(Some(OsStr::new("wayland-check-7")));
        assert_ne!(desk, other);
        assert!(other.to_string_lossy().ends_with("remote-wayland-check-7.sock") || std::env::var_os("NOVA_COMP_SOCKET").is_some(), "{other:?}");
    }

    #[test]
    fn over_ssh_and_from_the_desktop_the_daemon_finds_the_remote_desk() {
        if std::env::var_os("NOVA_COMP_SOCKET").is_some() {
            return;
        }
        let remote = socket_path(Some(OsStr::new(nova_ipc::REMOTE_WAYLAND)));
        assert!(remote.to_string_lossy().ends_with("remote-wayland-nova-remote.sock"), "{remote:?}");
        assert_eq!(feed_for(None), remote, "over SSH");
        assert_eq!(feed_for(Some(OsStr::new("wayland-nova"))), remote, "never the desktop's own");
        assert_eq!(feed_for(Some(OsStr::new("wayland-check-7"))), socket_path(Some(OsStr::new("wayland-check-7"))), "a test's own");
    }

    #[test]
    fn messages_cross_the_socket() {
        let msgs = [
            ToDaemon::Commit { id: SurfaceId(4), serial: 9, damage: vec![Rect::new(0, 0, 8, 8)] },
            ToDaemon::Model(vec![1, 2, 3]),
            ToDaemon::Surface { id: SurfaceId(1), width: 3, height: 2, scale: 2.0, opaque: true },
        ];
        for msg in msgs {
            assert_eq!(wire::decode::<ToDaemon>(&wire::encode(&msg).unwrap()).unwrap(), msg);
        }
        let back = ToCompositor::Read { id: SurfaceId(4), serial: 9 };
        assert_eq!(wire::decode::<ToCompositor>(&wire::encode(&back).unwrap()).unwrap(), back);
    }

    // T10: the scene's messages, written as the wire shape they must have
    // (externally tagged, field names of the backlog), so that the test
    // reads the same before and after they exist.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum SceneKind {
        App,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum SceneSays {
        Scene { id: SurfaceId, kind: SceneKind },
        SceneCommit { id: SurfaceId, serial: u64, seq: u64 },
    }

    #[test]
    fn scene_messages_cross_the_socket() {
        let msgs = [
            SceneSays::Scene { id: SurfaceId(7), kind: SceneKind::App },
            SceneSays::SceneCommit { id: SurfaceId(7), serial: 12, seq: 40 },
        ];
        for msg in msgs {
            let ours = wire::decode::<ToDaemon>(&wire::encode(&msg).unwrap());
            let ours = ours.unwrap_or_else(|err| panic!("the daemon reads {msg:?}: {err}"));
            assert_eq!(wire::decode::<SceneSays>(&wire::encode(&ours).unwrap()).unwrap(), msg);
        }
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Features {
        scenes: bool,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum NewDaemon {
        Attached {
            client: Peer,
            screens: Vec<Screen>,
            #[serde(default)]
            daemon: Features,
        },
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum OldDaemon {
        Attached { client: Peer, screens: Vec<Screen> },
    }

    /// `Attached.daemon: Features{scenes}` says whether the daemon takes
    /// scenes; an old daemon's `Attached` reads as "no scenes", and an old
    /// compositor reads the new one.
    #[test]
    fn attached_says_whether_the_daemon_takes_scenes() {
        let client = Peer { name: "Remote Navision".into(), host: "mac".into(), ..Peer::default() };
        let screens = vec![Screen { id: "mac".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 120_000, primary: true }];
        let through = |bytes: Vec<u8>| -> NewDaemon {
            let ours = wire::decode::<ToCompositor>(&bytes).expect("the compositor reads it");
            wire::decode::<NewDaemon>(&wire::encode(&ours).unwrap()).unwrap()
        };

        let new = NewDaemon::Attached { client: client.clone(), screens: screens.clone(), daemon: Features { scenes: true } };
        let bytes = wire::encode(&new).unwrap();
        assert_eq!(through(bytes.clone()), new, "daemon.scenes survives the compositor's type");
        assert_eq!(
            wire::decode::<OldDaemon>(&bytes).unwrap(),
            OldDaemon::Attached { client: client.clone(), screens: screens.clone() },
            "an old compositor reads it"
        );

        let old = wire::encode(&OldDaemon::Attached { client: client.clone(), screens: screens.clone() }).unwrap();
        assert_eq!(through(old), NewDaemon::Attached { client, screens, daemon: Features { scenes: false } }, "an old daemon: no scenes");
    }

    // T36b: `Attached.daemon.blob_fds`, written as the wire shape it must have.
    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct TakesFds {
        #[serde(default)]
        scenes: bool,
        #[serde(default)]
        blob_fds: bool,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum FdDaemon {
        Attached {
            client: Peer,
            screens: Vec<Screen>,
            #[serde(default)]
            daemon: TakesFds,
        },
    }

    /// `Attached.daemon.blob_fds` says whether the daemon takes
    /// [`ToDaemon::BlobFd`] with its memfd; it survives the compositor's
    /// type beside `scenes`, and a daemon before it (scenes only) reads as
    /// "no memfds".
    #[test]
    fn attached_says_whether_the_daemon_takes_blob_fds() {
        let client = Peer { name: "Remote Navision".into(), host: "mac".into(), ..Peer::default() };
        let screens = vec![Screen { id: "mac".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 120_000, primary: true }];
        let through = |bytes: Vec<u8>| -> FdDaemon {
            let ours = wire::decode::<ToCompositor>(&bytes).expect("the compositor reads it");
            wire::decode::<FdDaemon>(&wire::encode(&ours).unwrap()).unwrap()
        };

        for scenes in [false, true] {
            let new = FdDaemon::Attached { client: client.clone(), screens: screens.clone(), daemon: TakesFds { scenes, blob_fds: true } };
            assert_eq!(through(wire::encode(&new).unwrap()), new, "daemon.blob_fds survives the compositor's type (scenes: {scenes})");
        }

        let before = wire::encode(&NewDaemon::Attached { client: client.clone(), screens: screens.clone(), daemon: Features { scenes: true } }).unwrap();
        assert_eq!(
            through(before),
            FdDaemon::Attached { client, screens, daemon: TakesFds { scenes: true, blob_fds: false } },
            "a daemon before blob_fds: scenes as it said, no memfds"
        );
    }

    // T16: the pace's messages to the compositor, written as the wire shape
    // they must have (externally tagged, field names of the backlog), so
    // that the tests read the same before and after they exist.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum PaceSays {
        Allow { id: SurfaceId, up_to: u64 },
        Pace { scene_frames: u32 },
    }

    /// `Allow{id, up_to}` and `Pace{scene_frames}` cross the socket: the
    /// compositor's type reads them and writes them back the same.
    #[test]
    fn allow_and_pace_cross_the_socket() {
        let msgs = [PaceSays::Allow { id: SurfaceId(7), up_to: 1201 }, PaceSays::Pace { scene_frames: 4 }];
        for msg in msgs {
            let ours = wire::decode::<ToCompositor>(&wire::encode(&msg).unwrap());
            let ours = ours.unwrap_or_else(|err| panic!("the compositor reads {msg:?}: {err}"));
            assert_eq!(wire::decode::<PaceSays>(&wire::encode(&ours).unwrap()).unwrap(), msg);
        }
    }

    // ---- T36b ----
    //
    // A shell bitmap too big for a feed message (a 4K wallpaper, 33 MB)
    // goes from the compositor to the daemon as `BlobFd{id, len}` with a
    // memfd; written here as the wire shape it must have (externally
    // tagged), so that the test reads the same before and after it exists.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum BlobSays {
        BlobFd { id: BlobId, len: u64 },
    }

    /// `BlobFd{id, len}` crosses the socket as a small message, whatever
    /// `len` (its bytes ride in the memfd), and the daemon's type reads it
    /// and writes it back the same.
    #[test]
    fn a_blob_by_memfd_crosses_the_socket() {
        let wall = BlobSays::BlobFd { id: BlobId::of(b"4k wallpaper"), len: 3840 * 2160 * 4 };
        let framed = wire::frame(&wall).expect("a message of a few bytes, the pixels go in the memfd");
        assert!(framed.len() < 1 << 10, "{} bytes", framed.len());
        let ours = wire::decode::<ToDaemon>(&wire::encode(&wall).unwrap()).unwrap_or_else(|err| panic!("the daemon reads {wall:?}: {err}"));
        assert_eq!(wire::decode::<BlobSays>(&wire::encode(&ours).unwrap()).unwrap(), wall);
    }

    /// What a compositor before T16 knows of the daemon's messages.
    #[derive(Debug, PartialEq, Deserialize)]
    enum OldCompositor {
        Detached,
        Read { id: SurfaceId, serial: u64 },
    }

    /// An old compositor skips `Allow` and `Pace` as messages it does not
    /// know (not fatal: the feed goes on) and reads what comes after them,
    /// so it stays on its old rule.
    #[test]
    fn an_old_compositor_skips_allow_and_pace() {
        let mut frames = wire::Frames::new();
        frames.push(&wire::frame(&PaceSays::Allow { id: SurfaceId(7), up_to: 3 }).unwrap());
        frames.push(&wire::frame(&ToCompositor::Read { id: SurfaceId(7), serial: 2 }).unwrap());
        frames.push(&wire::frame(&PaceSays::Pace { scene_frames: 4 }).unwrap());
        frames.push(&wire::frame(&ToCompositor::Detached).unwrap());
        let mut read = Vec::new();
        while let Some(msg) = frames.read::<OldCompositor>() {
            match msg {
                Ok(msg) => read.push(msg),
                Err(err) => assert!(!err.is_fatal(), "an old compositor drops the feed on a pace message: {err}"),
            }
        }
        assert_eq!(read, [OldCompositor::Read { id: SurfaceId(7), serial: 2 }, OldCompositor::Detached]);
    }
}
