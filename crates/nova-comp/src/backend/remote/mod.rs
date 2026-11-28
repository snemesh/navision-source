// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Remote backend (`nova-comp --backend remote`): NovaOS on a server with
//! no GPU and no monitor, shown and driven by a Remote Navision client on
//! another machine (`docs/REMOTE.md`). Additions only: everything a
//! monitor-less NovaOS does is the headless backend's ([`super::headless`],
//! software rendering for screenshots and agents' `ui_*`), which this one
//! wraps; on top of it:
//!
//! - the client's screens become virtual monitors ([`screens`]);
//! - each window's committed `wl_shm` pixels are copied on a worker thread
//!   into shared memory for `nova-remoted` ([`copy`]), which encodes and
//!   sends them; the compositor never touches the network ([`link`]);
//! - a window hears frame callbacks only once the client showed its last
//!   commit, and none while the client hides it or no client is attached
//!   ([`windows`]): nothing draws for nobody;
//! - the shell's scene goes to the client as the shell's own pieces, which
//!   its GPU draws ([`scene`]); the dock and a dragged window, which must
//!   answer the pointer at once, the client lays out and moves itself
//!   ([`local`]);
//! - the client's input arrives as the session's own devices ([`input`]);
//! - a NovaOS program's window goes as the program's own scene while the
//!   client draws programs (nova-remote-scene-v1): the program gets one end
//!   of a socket pair, the daemon the other, and each commit tagged with a
//!   scene frame is the window's next serial ([`windows`]).

mod adapter;
mod copy;
mod flow;
mod input;
mod link;
mod linger;
mod local;
mod pointer;
pub(crate) mod registry;
mod scene;
mod rest;
mod screens;
mod tree;
mod windows;

pub use adapter::init;

use crate::handlers::remote_scene::{self, Scene};
use nova_remote_feed::ToDaemon;
use nova_remote_protocol::surface::SurfaceId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::calloop::channel;
use std::{cell::RefCell, os::fd::OwnedFd, rc::Rc};

/// What the remote side of the backend keeps.
pub(super) struct Remote {
    windows: windows::Windows,
    copier: copy::Copier,
    /// Where finished copies come back to the main loop.
    copied: channel::Sender<copy::Copied>,
    /// Where surfaces that were destroyed are told.
    gone: channel::Sender<SurfaceId>,
    /// The surfaces the client may get, by name; each one's destruction is watched.
    surfaces: std::collections::HashMap<SurfaceId, WlSurface>,
    /// The programs' scene objects, by their windows.
    apps: std::collections::HashMap<SurfaceId, Scene>,
    link: link::Link,
    screens: screens::Screens,
    scenes: scene::Scenes,
    /// A program's own cursor picture, read once per commit.
    pictures: pointer::Pictures,
    /// Whether and when a desk with nobody ends ([`linger`]).
    linger: linger::Linger,
    /// What the attached client draws itself ([`local`]).
    draws: nova_remote_protocol::scene::local::Draws,
    /// The last pointer motion of the client the session took, and the one
    /// it had when the shell was last drawn: a dragged window's frame says
    /// it, so the client knows how far its pointer went since.
    motion: u32,
    drawn_motion: u32,
}

impl Remote {
    fn new(copied: channel::Sender<copy::Copied>, gone: channel::Sender<SurfaceId>) -> Self {
        Self {
            windows: Default::default(),
            copier: Default::default(),
            copied,
            gone,
            surfaces: Default::default(),
            apps: Default::default(),
            link: Default::default(),
            screens: Default::default(),
            scenes: Default::default(),
            pictures: Default::default(),
            linger: Default::default(),
            draws: Default::default(),
            motion: 0,
            drawn_motion: 0,
        }
    }
}

/// The remote side and the headless backend under it, as the callbacks
/// of the event loop hold them.
#[derive(Clone)]
pub(super) struct Ctx {
    pub remote: Rc<RefCell<Remote>>,
    pub inner: Rc<dyn super::Backend>,
}

impl Ctx {
    /// Tell the daemon `msg` (dropped with no daemon).
    fn send(&self, msg: &ToDaemon, fd: Option<OwnedFd>) {
        self.remote.borrow_mut().link.send(msg, fd);
    }

    /// No client: every window waits, and programs sending scenes hear
    /// `unwanted`.
    fn detach(&self) {
        self.remote.borrow_mut().windows.detach();
        self.tell();
    }

    /// Window `id`'s tree committed (`surface`, its root `root`): the
    /// program's scene object is noted; a commit of the root tagged with a
    /// scene frame goes to the daemon as the window's next serial, and
    /// while the window is a scene its root is no pixels of `named`. `true`:
    /// the commit is a frame of an older `wanted`, shown to nobody, whose
    /// frame callback is to go now.
    fn scene_commit(&self, root: &WlSurface, surface: &WlSurface, id: SurfaceId, named: &mut Vec<(WlSurface, SurfaceId)>) -> bool {
        self.note_scene(root, id);
        // A root that shows nothing is hidden, tag or not: gone, `unwanted`.
        let tagged = (surface == root && tree::buffer_shape(root).is_some()).then(|| remote_scene::frame_of(root)).flatten();
        let mut remote = self.remote.borrow_mut();
        let older = tagged.is_some_and(|(_, epoch)| remote.windows.older(id, epoch));
        let msg = tagged.and_then(|(seq, epoch)| remote.windows.scene_frame(id, seq, epoch));
        let scene = msg.is_some() || older || (surface != root && remote.windows.is_scene(id));
        drop(remote);
        if scene {
            named.retain(|(s, _)| s != root);
        }
        if let Some(msg) = msg {
            self.send(&msg, None);
        }
        older
    }

    /// Whether `root`'s program made, replaced or destroyed its scene object.
    fn note_scene(&self, root: &WlSurface, id: SurfaceId) {
        let now = remote_scene::scene_of(root);
        let mut remote = self.remote.borrow_mut();
        if remote.apps.get(&id) == now.as_ref() {
            return;
        }
        if remote.apps.remove(&id).is_some() {
            remote.windows.scene_dropped(id);
        }
        if let Some(scene) = now {
            remote.apps.insert(id, scene);
            remote.windows.scene_made(id);
        }
    }

    /// Tell programs what [`windows::Windows::asks`] says: `wanted` with
    /// a new socket pair, whose other end goes to the daemon, or
    /// `unwanted`. Scene objects destroyed meanwhile are forgotten first.
    fn tell(&self) {
        let asks = {
            let mut remote = self.remote.borrow_mut();
            let dead: Vec<SurfaceId> = remote.apps.iter().filter(|(_, s)| !s.alive()).map(|(id, _)| *id).collect();
            for id in dead {
                remote.apps.remove(&id);
                remote.windows.scene_dropped(id);
            }
            remote.windows.asks()
        };
        for ask in asks {
            let (windows::Ask::Wanted(id) | windows::Ask::Unwanted(id)) = ask;
            let Some(scene) = self.remote.borrow().apps.get(&id).cloned() else { continue };
            if ask == windows::Ask::Unwanted(id) {
                scene.unwanted();
                continue;
            }
            match windows::scene_pair(id) {
                Ok((app, msg, daemon)) => {
                    self.send(&msg, Some(daemon));
                    scene.wanted(app);
                    self.remote.borrow_mut().windows.told(id, true);
                }
                Err(err) => {
                    tracing::warn!(id = id.0, %err, "remote: no socket pair for a program's scene; its window stays pixels");
                    self.remote.borrow_mut().windows.told(id, false);
                }
            }
        }
    }
}
