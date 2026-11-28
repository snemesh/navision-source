// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T66: several screens of the Mac in one session. The window's own screen
//! is [`Live::screen`] with its parts in [`Live`]'s drawing; every other
//! has its parts of its own ([`Other`]), made as [`Drawing::other_screen`]
//! makes them, so that what NovaOS keeps once for every screen (a glass
//! button pressed) is one here too. A frame goes to the parts of the
//! screen it names; `Shown` and `Resync` are told for each screen.

use super::*;
use nova_remote_protocol::scene::Frame;

/// A screen of the Mac other than the window's, and its parts drawn here.
pub(super) struct Other {
    screen: Screen,
    drawing: Drawing,
    /// Its last frame the server was told is shown.
    told: u64,
}

/// Tell the server, once, that the last frame of `screen` taken is shown.
fn tell_shown(replica: &Replica, net: Option<&Net>, screen: &str, told: &mut u64) {
    let Some(msg) = replica.shown(screen) else { return };
    if let scene::ToServer::Shown { serial, .. } = msg {
        if serial <= *told {
            return;
        }
        *told = serial;
    }
    if let Some(net) = net {
        net.send(ToNet::Scene(msg));
    }
}

/// A frame of `screen` does not fit: the server lays the whole frame out
/// from the last frame it was told shown, told first the last one taken
/// here, whose news played already (the dock would hop twice). The whole
/// frame that comes back may count again from 1 (a server of an older
/// build does): it is told.
fn resync(replica: &Replica, net: Option<&Net>, screen: &str, told: &mut u64, ask: scene::ToServer) {
    let Some(net) = net else { return *told = 0 };
    if let Some(serial) = replica.screen(screen).map(|s| s.serial).filter(|s| *s > *told) {
        net.send(ToNet::Scene(scene::ToServer::Shown { screen: screen.into(), serial }));
    }
    *told = 0;
    net.send(ToNet::Scene(ask));
}

impl Live {
    /// Every screen of the Mac in this session, the window's own first (it
    /// becomes [`Live::screen`]). Each has its parts drawn here, made as
    /// [`Drawing::other_screen`] makes them; the server is told the list.
    pub fn screens(&mut self, screens: Vec<Screen>) {
        let before = self.all_screens();
        let mut rest = screens.into_iter();
        let Some(first) = rest.next() else {
            tracing::warn!("remote: the Mac named no screen; the screens stay as they were");
            return;
        };
        self.screen = first;
        let mut old = std::mem::take(&mut self.others);
        for screen in rest {
            let other = match old.iter().position(|o| o.screen.id == screen.id) {
                Some(at) => Other { screen, ..old.swap_remove(at) },
                None => Other { screen, drawing: self.drawing.other_screen(), told: 0 },
            };
            self.others.push(other);
        }
        for gone in old {
            self.replica.forget(&gone.screen.id);
        }
        self.tell_screens(before);
    }

    /// Every screen of the session, the window's first.
    pub(super) fn all_screens(&self) -> Vec<Screen> {
        std::iter::once(self.screen.clone()).chain(self.others.iter().map(|o| o.screen.clone())).collect()
    }

    /// The server is told the screens if they are not `before` any more.
    pub(super) fn tell_screens(&self, before: Vec<Screen>) {
        let now = self.all_screens();
        if now != before {
            self.send(ToNet::Screens(now));
        }
    }

    /// The parts drawn here on `screen`, if it is one of the session's.
    pub(crate) fn drawing_on(&mut self, screen: &str) -> Option<&mut Drawing> {
        if screen == self.screen.id {
            return Some(&mut self.drawing);
        }
        self.others.iter_mut().find(|o| o.screen.id == screen).map(|o| &mut o.drawing)
    }

    /// A new connection: every screen's parts start over, the others
    /// linked again to the window's (after its clear, so that no press
    /// held before stays in).
    pub(super) fn screens_cleared(&mut self) {
        self.drawing.clear();
        self.told = 0;
        for other in &mut self.others {
            other.drawing = self.drawing.other_screen();
            other.told = 0;
        }
    }

    /// The other screens' parts moved to `now`: whether any still moves.
    pub(super) fn others_step(&mut self, now: Instant) -> bool {
        self.others.iter_mut().fold(false, |moving, o| o.drawing.step(now) | moving)
    }

    /// When the other screens' parts, at rest now, move again.
    pub(super) fn others_next(&self, now: Instant) -> Option<Instant> {
        self.others.iter().filter_map(|o| o.drawing.next(now)).min()
    }

    /// Every screen's frame on the glass: the server may lay out the next.
    pub(super) fn tell_all_shown(&mut self) {
        tell_shown(&self.replica, self.net.as_ref(), SCREEN, &mut self.told);
        for other in &mut self.others {
            tell_shown(&self.replica, self.net.as_ref(), &other.screen.id, &mut other.told);
        }
    }

    /// A frame of the scene, into the replica and to the parts of the
    /// screen it names; a screen the session does not have draws it
    /// nowhere. True when the picture changed.
    pub(super) fn frame(&mut self, mut frame: Box<Frame>, now: Instant) -> bool {
        let id = frame.screen.clone();
        if self.drawing_on(&id).is_none() {
            tracing::warn!(screen = %id, serial = frame.serial, "remote: a frame of a screen this Mac does not have, dropped");
            return false;
        }
        let own = id == self.screen.id;
        // What the frame brings here goes with it: a frame the replica
        // drops (an older generation, or one during a resync) changes nothing.
        let reveal = frame.reveal.take();
        let let_go = frame.moving.is_none();
        let model = frame.dock.as_mut().and_then(|d| d.model.take());
        let look = frame.look.take();
        let models = std::mem::take(&mut frame.models);
        let slots = frame.slots.clone();
        let places = frame.places.clone();
        let layers = frame.layers.clone();
        let agent = frame.agent_pointer;
        let wall = frame.wall;
        match self.replica.apply(*frame) {
            Applied::Changed => {}
            Applied::Waiting => return false,
            Applied::Resync(ask) => {
                let Self { replica, net, told, others, .. } = self;
                let told = if own { told } else { others.iter_mut().find(|o| o.screen.id == id).map(|o| &mut o.told).unwrap_or(told) };
                resync(replica, net.as_ref(), &id, told, ask);
                return false;
            }
        }
        if !own {
            if let Some(drawing) = self.drawing_on(&id) {
                if let Some(look) = look {
                    drawing.look(*look);
                }
                drawing.frame(models, &slots, now);
            }
            return true;
        }
        // The server drew something: the waves wait for that as for input.
        self.wall.busy(now);
        if let Some(reveal) = reveal {
            self.reveal = Some(reveal);
        }
        // The server let the window go: nothing is held any more.
        if let_go && matches!(self.held, Held::LetGo(_)) {
            self.held = Held::Up;
        }
        if let Some(model) = model {
            self.dock.model(*model, now);
        }
        if let Some(look) = look {
            self.dock.look((*look).clone());
            self.drawing.look(*look);
        }
        // A new wallpaper dissolves from the frame that tells of it, on the
        // fade of the look it came with, whoever draws the frame (the
        // window runs the wallpaper's clock, `--shots` does not).
        if let Some(wall) = wall {
            self.wall.motion(self.motion());
            self.wall.changed(&wall, now);
        }
        self.drawing.frame(models, &slots, now);
        self.halo.take(agent, now);
        self.windows.place(&places);
        self.windows.place_layers(&layers);
        let shown: Vec<_> = self.windows.shown().collect();
        for (id, visible) in shown {
            self.send(ToNet::Surface(surface::ToServer::Visible { id, visible }));
        }
        true
    }
}

#[cfg(test)]
mod t66;
