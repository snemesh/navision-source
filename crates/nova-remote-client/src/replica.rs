// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the client keeps of each screen's scene: the server's list of
//! pieces as the last frame left it, where windows' pixels go, the
//! wallpaper and the cursor. A frame changes it by its delta; one that
//! does not fit (the two sides disagree) asks the server for the whole
//! list once and waits for it, drawing the last good frame meanwhile. A
//! whole frame starts a new generation (`Frame::epoch`): the frames of the
//! lost one still in flight are dropped, not asked about again.

use crate::bitmaps::Bitmaps;
use crate::local::{drag, layer};
use nova_paint::Prim;
use nova_remote_protocol::scene::local::{Moving, Part, Slot};
use nova_remote_protocol::scene::{Cursor, Frame, LayerPlace, Lenient, Piece, Place, ToServer, Wall};
use std::collections::HashMap;

/// One screen as the last frame left it.
#[derive(Debug, Default)]
pub struct Screen {
    pub serial: u64,
    pub size: (f32, f32),
    pub wall: Option<Wall>,
    pub places: Vec<Place>,
    pub layers: Vec<LayerPlace>,
    /// Where the client's own dock goes among the pieces, if it draws one here.
    pub dock: Option<u32>,
    /// The window the pointer drags, as the last frame left it.
    pub moving: Option<Moving>,
    /// Where the other parts the client draws itself go.
    pub slots: Vec<Slot>,
    list: Vec<Lenient<Piece>>,
    /// The last frame drawn from `list`, kept while a resync is on its way.
    drawn: Vec<Prim>,
    /// A delta did not fit: frames are ignored until a whole one of a
    /// newer generation comes.
    resyncing: bool,
    /// The generation `list` is of; 0 before any, or from a server that
    /// does not count them.
    epoch: u64,
}

/// The parts the client draws itself into a screen's frame ([`Replica::compose`]).
#[derive(Debug, Default, Clone, Copy)]
pub struct Local<'a> {
    /// The client's dock.
    pub dock: &'a [Prim],
    /// How far the dragged window is ahead of where the server drew it.
    pub shift: Option<(f32, f32)>,
    /// The other parts' prims, by part ([`crate::local::Drawing::prims`]).
    pub parts: &'a [(Part, Vec<Prim>)],
}

#[derive(Debug, Default)]
pub struct Replica {
    screens: HashMap<String, Screen>,
    cursor: Option<Cursor>,
}

/// What a frame did.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    /// The screen has a new frame to draw.
    Changed,
    /// Ignored: a resync is on its way.
    Waiting,
    /// The delta did not fit: send this, draw the last frame meanwhile.
    Resync(ToServer),
}

impl Replica {
    pub fn apply(&mut self, frame: Frame) -> Applied {
        let screen = self.screens.entry(frame.screen.clone()).or_default();
        let whole = frame.prims.front == 0 && frame.prims.back == 0;
        if frame.epoch < screen.epoch {
            // Laid out on a list the server has since replaced.
            return Applied::Waiting;
        }
        // A whole frame of the lost generation was laid out before the
        // server heard the resync; 0 is a server that does not count them.
        let renewed = whole && (frame.epoch > screen.epoch || frame.epoch == 0);
        if screen.resyncing && !renewed {
            return Applied::Waiting;
        }
        if frame.prims.apply(&mut screen.list).is_err() {
            screen.list.clear();
            screen.resyncing = true;
            return Applied::Resync(ToServer::Resync { screen: frame.screen });
        }
        screen.resyncing = false;
        screen.epoch = frame.epoch;
        screen.serial = frame.serial;
        screen.size = frame.size;
        screen.wall = frame.wall;
        screen.places = frame.places;
        screen.layers = frame.layers;
        screen.dock = frame.dock.map(|d| d.at);
        screen.moving = frame.moving;
        screen.slots = frame.slots;
        if let Some(cursor) = frame.cursor {
            self.cursor = Some(cursor);
        }
        Applied::Changed
    }

    /// The prims to draw on `screen` now. A piece of an unknown kind and a
    /// picture that has not arrived are left out (the picture is asked for
    /// through `bitmaps`); while a resync is on its way, the last frame.
    pub fn prims(&mut self, screen: &str, bitmaps: &mut Bitmaps) -> &[Prim] {
        self.compose(screen, bitmaps, Local::default())
    }

    /// The same, with the parts the client draws itself put in: its dock
    /// and each other part where the frame says, the dragged window's
    /// prims moved by `shift`.
    pub fn compose(&mut self, screen: &str, bitmaps: &mut Bitmaps, local: Local) -> &[Prim] {
        self.compose_over(screen, bitmaps, local, &[])
    }

    /// The same as [`Replica::compose`], `over` drawn over all of it but
    /// the screenshot overlay: the windows flying into the Dock or out of
    /// it go over the rest of the screen, the Dock and the bar with it, and
    /// under the overlay, as NovaOS's do (`nova-comp/src/render.rs`
    /// `PAST_THE_SCENE`: the flights, then the overlay).
    pub fn compose_over(&mut self, screen: &str, bitmaps: &mut Bitmaps, local: Local, over: &[Prim]) -> &[Prim] {
        let Some(s) = self.screens.get_mut(screen) else {
            return &[];
        };
        if !s.resyncing {
            s.drawn.clear();
            // Each local part's prims and where they go; those at one place
            // in NovaOS's order ([`layer`]).
            let mut slots: Vec<(usize, u8, &[Prim])> = s.dock.map(|at| (at as usize, layer(None), local.dock)).into_iter().collect();
            for slot in &s.slots {
                if let Some((_, prims)) = local.parts.iter().find(|(p, _)| *p == slot.part) {
                    slots.push((slot.at as usize, layer(Some(slot.part)), prims));
                }
            }
            slots.sort_by_key(|(at, layer, _)| (*at, *layer));
            let shifted = s.moving.zip(local.shift).map(|(m, by)| (m.from as usize..m.to as usize, by));
            let mut next = slots.iter().peekable();
            let mut over = Some(over);
            let shot = layer(Some(Part::Shot));
            let mut put = |drawn: &mut Vec<Prim>, layer: u8, prims: &[Prim]| {
                if layer == shot {
                    drawn.extend_from_slice(over.take().unwrap_or_default());
                }
                drawn.extend_from_slice(prims);
            };
            for (i, piece) in s.list.iter().enumerate() {
                while let Some((_, layer, prims)) = next.next_if(|(at, _, _)| *at <= i) {
                    put(&mut s.drawn, *layer, prims);
                }
                let Some(prim) = piece.known().and_then(|p| p.prim(&mut |r| bitmaps.get(r))) else { continue };
                s.drawn.push(match &shifted {
                    Some((span, by)) if span.contains(&i) => drag::moved(&prim, *by),
                    _ => prim,
                });
            }
            for (_, layer, prims) in next {
                put(&mut s.drawn, *layer, prims);
            }
            s.drawn.extend_from_slice(over.take().unwrap_or_default());
        }
        &s.drawn
    }

    /// What to tell the server once `screen`'s frame is on the glass.
    pub fn shown(&self, screen: &str) -> Option<ToServer> {
        let s = self.screens.get(screen)?;
        (!s.resyncing).then(|| ToServer::Shown { screen: screen.to_owned(), serial: s.serial })
    }

    pub fn screen(&self, screen: &str) -> Option<&Screen> {
        self.screens.get(screen)
    }

    pub fn cursor(&self) -> Option<&Cursor> {
        self.cursor.as_ref()
    }

    /// A new connection: every screen starts again from a whole frame.
    pub fn reconnected(&mut self) {
        for screen in self.screens.values_mut() {
            screen.list.clear();
            screen.resyncing = true;
            // The new connection's server counts from its own start.
            screen.epoch = 0;
        }
    }

    /// A screen the client no longer has.
    pub fn forget(&mut self, screen: &str) {
        self.screens.remove(screen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_remote_protocol::scene::{diff, Delta};

    fn op(a: f32) -> Piece {
        Piece::Prim(Prim::Opacity(a))
    }

    /// A frame of a server that does not count generations (`epoch` 0).
    fn frame(serial: u64, prims: Delta) -> Frame {
        epoched(serial, 0, prims)
    }

    /// A frame of generation `epoch`.
    fn epoched(serial: u64, epoch: u64, prims: Delta) -> Frame {
        let (dock, look, moving) = (None, None, None);
        Frame { screen: "main".into(), serial, epoch, size: (100.0, 50.0), wall: None, prims, places: vec![], layers: vec![], cursor: None, dock, look, moving, slots: vec![], models: vec![], reveal: None, agent_pointer: None }
    }

    /// A delta that fits no list the client has: its state is lost.
    fn broken() -> Delta {
        Delta { front: u32::MAX, back: 0, middle: vec![] }
    }

    /// A delta of the old generation that replaces the whole list (keeps
    /// nothing at either end), so it looks like a whole frame.
    fn looks_whole(a: f32) -> Delta {
        Delta { front: 0, back: 0, middle: vec![Lenient::Known(op(a))] }
    }

    #[test]
    fn stale_epoch_is_dropped() {
        let mut replica = Replica::default();
        let mut bitmaps = Bitmaps::default();
        let one = vec![op(1.0), op(0.5)];
        assert_eq!(replica.apply(epoched(1, 1, Delta::whole(&one))), Applied::Changed);
        replica.prims("main", &mut bitmaps);
        assert_eq!(replica.apply(epoched(2, 1, broken())), Applied::Resync(ToServer::Resync { screen: "main".into() }));
        // Sent before the server heard the resync: built on its old list.
        assert_eq!(replica.apply(epoched(3, 1, looks_whole(0.3))), Applied::Waiting, "a frame of the lost generation is dropped, even one that keeps nothing");
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(1.0), Prim::Opacity(0.5)], "the last good frame meanwhile");
        assert_eq!(replica.shown("main"), None, "nothing of the lost generation is reported shown");
        let two = vec![op(0.25), op(0.75)];
        assert_eq!(replica.apply(epoched(4, 2, Delta::whole(&two))), Applied::Changed, "the whole frame of the next generation");
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(0.25), Prim::Opacity(0.75)]);
        // A frame of the old generation after the new one: dropped, no resync.
        assert_eq!(replica.apply(epoched(5, 1, looks_whole(0.9))), Applied::Waiting, "an older generation never goes on the newer list");
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(0.25), Prim::Opacity(0.75)]);
        assert_eq!(replica.shown("main"), Some(ToServer::Shown { screen: "main".into(), serial: 4 }));
        assert_eq!(replica.apply(epoched(6, 2, diff(&two, &[op(0.25)]))), Applied::Changed, "the new generation goes on");
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(0.25)]);
    }

    #[test]
    fn one_resend_per_loss() {
        let mut replica = Replica::default();
        let one = vec![op(1.0), op(0.5)];
        replica.apply(epoched(1, 1, Delta::whole(&one)));
        let mut asked = 0;
        let mut count = |applied: Applied| {
            if matches!(applied, Applied::Resync(_)) {
                asked += 1;
            }
            applied
        };
        assert!(matches!(count(replica.apply(epoched(2, 1, broken()))), Applied::Resync(_)));
        // The rest of the old generation in flight: one looks whole, one does
        // not fit, one fits by its length. None of them asks again.
        assert_eq!(count(replica.apply(epoched(3, 1, looks_whole(0.3)))), Applied::Waiting);
        assert_eq!(count(replica.apply(epoched(4, 1, broken()))), Applied::Waiting, "no second resync before the whole frame");
        assert_eq!(count(replica.apply(epoched(5, 1, Delta { front: 1, back: 0, middle: vec![] }))), Applied::Waiting);
        assert_eq!(count(replica.apply(epoched(6, 2, Delta::whole(&one)))), Applied::Changed);
        assert_eq!(count(replica.apply(epoched(7, 2, diff(&one, &[op(1.0)])))), Applied::Changed);
        assert_eq!(asked, 1, "one loss, one resync");
    }

    #[test]
    fn a_server_without_epochs_still_resyncs() {
        // An old server: every frame is generation 0, the whole frame too.
        let mut replica = Replica::default();
        let mut bitmaps = Bitmaps::default();
        let one = vec![op(1.0)];
        assert_eq!(replica.apply(frame(1, Delta::whole(&one))), Applied::Changed);
        assert_eq!(replica.apply(frame(2, diff(&one, &[op(1.0), op(0.5)]))), Applied::Changed, "generation 0 is not stale");
        assert!(matches!(replica.apply(frame(3, broken())), Applied::Resync(_)));
        assert_eq!(replica.apply(frame(4, Delta { front: 1, back: 0, middle: vec![] })), Applied::Waiting);
        let two = vec![op(0.25)];
        assert_eq!(replica.apply(frame(5, Delta::whole(&two))), Applied::Changed, "a whole frame of generation 0 ends the resync");
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(0.25)]);
    }

    #[test]
    fn after_a_reconnect_the_generations_start_again() {
        // The server of the new connection counts from its own start.
        let mut replica = Replica::default();
        let mut bitmaps = Bitmaps::default();
        replica.apply(epoched(1, 5, Delta::whole(&[op(1.0)])));
        replica.reconnected();
        assert_eq!(replica.apply(epoched(1, 1, Delta::whole(&[op(0.5)]))), Applied::Changed, "a lower generation after a reconnect is not stale");
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(0.5)]);
        assert_eq!(replica.apply(epoched(2, 1, diff(&[op(0.5)], &[op(0.5), op(0.1)]))), Applied::Changed);
    }

    /// A tiny deterministic random source: the run is the same every time.
    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> u64 {
            // xorshift64*
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    /// 1000 frames of one screen, six in flight (the server sends while
    /// `serial − shown < 6`, as with `Pace{scene_frames: 6}`), each way
    /// three steps long; now and then a frame reaches the client broken
    /// and its state is lost. The server is the protocol's: after a
    /// resync, one whole frame of a new generation, then deltas, its serial
    /// numbered on through the resync as the compositor's (T6c), and a
    /// `Shown` counted only up to the last frame sent. The client tells a
    /// frame shown only when it is newer than the last told, as the Mac's
    /// window does (`nova-remote-app` `Live::shown`): a whole frame
    /// numbered from 1 again would never be told, and the run would stall.
    #[test]
    fn thousand_frames_six_in_flight() {
        const FRAMES: u64 = 1000;
        const IN_FLIGHT: u64 = 6;
        const WAY: u64 = 3;
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
        let mut replica = Replica::default();
        let mut bitmaps = Bitmaps::default();

        // The server.
        let (mut serial, mut epoch, mut shown) = (0u64, 0u64, 0u64);
        let mut list: Vec<Piece> = Vec::new();
        let mut lists: HashMap<u64, Vec<Prim>> = HashMap::new();
        let mut whole_next = true;
        let mut wholes = 0u64;
        // On the way: (arrives at step, message).
        let mut down: std::collections::VecDeque<(u64, Frame)> = Default::default();
        let mut up: std::collections::VecDeque<(u64, ToServer)> = Default::default();

        // What the test knows of the client.
        let (mut losses, mut resyncs) = (0u64, 0u64);
        let mut lost: Option<u64> = None; // the generation whose state was lost
        let mut most_in_flight = 0;
        // The client's last frame told shown, and frames drawn but not told.
        let (mut told, mut untold) = (0u64, 0u64);

        let mut step = 0u64;
        while serial < FRAMES || whole_next || !down.is_empty() || !up.is_empty() {
            step += 1;
            assert!(step < FRAMES * 20, "the run stalls: serial {serial}, shown {shown}");
            // The server hears the client.
            while up.front().is_some_and(|(at, _)| *at <= step) {
                match up.pop_front().unwrap().1 {
                    ToServer::Shown { serial: s, .. } => shown = shown.max(s.min(serial)),
                    ToServer::Resync { .. } => {
                        whole_next = true;
                        shown = serial;
                    }
                }
            }
            // The server lays out a frame if it may (a resync's whole frame
            // goes even after the last one).
            if whole_next || (serial < FRAMES && serial - shown < IN_FLIGHT) {
                let len = 1 + dice.below(3) as usize;
                let next: Vec<Piece> = (0..len).map(|_| op(dice.below(4) as f32 / 4.0)).collect();
                serial += 1;
                let prims = if whole_next {
                    epoch += 1;
                    if serial > 1 {
                        wholes += 1;
                    }
                    whole_next = false;
                    Delta::whole(&next)
                } else {
                    diff(&list, &next)
                };
                lists.insert(serial, next.iter().map(|p| p.prim(&mut |_| None).unwrap()).collect());
                list = next;
                down.push_back((step + WAY, epoched(serial, epoch, prims)));
                most_in_flight = most_in_flight.max(serial - shown);
            }
            // The client takes what arrived.
            while down.front().is_some_and(|(at, _)| *at <= step) {
                let mut f = down.pop_front().unwrap().1;
                let (s, e) = (f.serial, f.epoch);
                if lost.is_none() && s > 1 && dice.below(40) == 0 {
                    f.prims = broken();
                    losses += 1;
                    lost = Some(e);
                }
                match replica.apply(f) {
                    Applied::Changed => {
                        if let Some(gone) = lost {
                            assert!(e > gone, "frame {s} of the lost generation {gone} went on the list");
                            lost = None;
                        }
                        assert_eq!(replica.prims("main", &mut bitmaps), lists[&s], "frame {s} (generation {e}) draws what the server laid out");
                        let tell = replica.shown("main").expect("a drawn frame is reported");
                        match tell {
                            ToServer::Shown { serial: t, .. } if t > told => {
                                told = t;
                                up.push_back((step + WAY, tell));
                            }
                            _ => untold += 1,
                        }
                    }
                    Applied::Waiting => assert!(lost.is_some(), "frame {s} (generation {e}) dropped with nothing lost"),
                    Applied::Resync(ask) => {
                        resyncs += 1;
                        up.push_back((step + WAY, ask));
                    }
                }
            }
        }
        assert!(losses >= 10, "the run loses state often enough to mean something: {losses}");
        assert_eq!(most_in_flight, IN_FLIGHT, "six frames in flight");
        assert_eq!(resyncs, losses, "one resync per loss");
        assert_eq!(wholes, losses, "as many whole frames as losses, no cascade");
        assert!(lost.is_none(), "the last loss healed");
        assert_eq!(untold, 0, "every frame drawn was told shown, also after each resync");
    }

    #[test]
    fn frames_build_the_scene_and_say_what_was_shown() {
        let mut replica = Replica::default();
        let mut bitmaps = Bitmaps::default();
        let one = vec![op(1.0), op(0.5)];
        let two = vec![op(1.0), op(0.25)];
        assert_eq!(replica.apply(frame(1, Delta::whole(&one))), Applied::Changed);
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(1.0), Prim::Opacity(0.5)]);
        assert_eq!(replica.apply(frame(2, diff(&one, &two))), Applied::Changed);
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(1.0), Prim::Opacity(0.25)]);
        assert_eq!(replica.shown("main"), Some(ToServer::Shown { screen: "main".into(), serial: 2 }));
        assert!(replica.prims("other", &mut bitmaps).is_empty());
    }

    #[test]
    fn a_delta_that_does_not_fit_asks_once_and_keeps_the_last_frame() {
        let mut replica = Replica::default();
        let mut bitmaps = Bitmaps::default();
        let one = vec![op(1.0)];
        replica.apply(frame(1, Delta::whole(&one)));
        replica.prims("main", &mut bitmaps);
        let broken = Delta { front: 5, back: 0, middle: vec![] };
        assert_eq!(replica.apply(frame(2, broken.clone())), Applied::Resync(ToServer::Resync { screen: "main".into() }));
        assert_eq!(replica.apply(frame(3, Delta { front: 1, back: 0, middle: vec![] })), Applied::Waiting, "asked once");
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(1.0)], "the last good frame");
        assert_eq!(replica.shown("main"), None);
        let three = vec![op(0.5), op(0.75)];
        assert_eq!(replica.apply(frame(4, Delta::whole(&three))), Applied::Changed);
        assert_eq!(replica.prims("main", &mut bitmaps), [Prim::Opacity(0.5), Prim::Opacity(0.75)]);
    }

    #[test]
    fn after_a_reconnect_only_a_whole_frame_is_taken() {
        let mut replica = Replica::default();
        let one = vec![op(1.0)];
        replica.apply(frame(1, Delta::whole(&one)));
        replica.reconnected();
        assert_eq!(replica.apply(frame(1, Delta { front: 1, back: 0, middle: vec![] })), Applied::Waiting);
        assert_eq!(replica.apply(frame(1, Delta::whole(&one))), Applied::Changed);
    }

    #[test]
    fn the_cursor_stays_until_a_frame_changes_it() {
        let mut replica = Replica::default();
        let mut f = frame(1, Delta::whole(&[]));
        f.cursor = Some(Cursor::Named("text".into()));
        replica.apply(f);
        replica.apply(frame(2, Delta::whole(&[])));
        assert_eq!(replica.cursor(), Some(&Cursor::Named("text".into())));
    }

    #[test]
    fn the_clients_own_dock_goes_where_the_frame_says_and_a_dragged_window_moves() {
        use nova_core::WindowId;
        use nova_remote_protocol::scene::local::Dock;
        let mut replica = Replica::default();
        let mut bitmaps = Bitmaps::default();
        let win = Prim::Content { window: WindowId(7) };
        let plate = Prim::Clip(Some(nova_anim::RectF::new(10.0, 10.0, 5.0, 5.0)));
        let mut f = frame(1, Delta::whole(&[Piece::Prim(plate.clone()), Piece::Prim(win.clone()), op(0.5)]));
        f.dock = Some(Dock { at: 2, model: None });
        f.moving = Some(Moving { window: WindowId(7), from: 0, to: 2, seq: 4 });
        replica.apply(f);
        let dock = [Prim::Opacity(0.9)];
        let drawn = replica.compose("main", &mut bitmaps, Local { dock: &dock, shift: Some((3.0, 1.0)), parts: &[] }).to_vec();
        let moved = Prim::Clip(Some(nova_anim::RectF::new(13.0, 11.0, 5.0, 5.0)));
        assert_eq!(drawn, [moved, win.clone(), Prim::Opacity(0.9), Prim::Opacity(0.5)], "the dock before the piece at 2, the window moved");
        let at_end = {
            let mut f = frame(2, Delta::whole(&[Piece::Prim(win.clone())]));
            f.dock = Some(Dock { at: 1, model: None });
            f
        };
        replica.apply(at_end);
        assert_eq!(replica.compose("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &[] }), [win, Prim::Opacity(0.9)], "at the end");
    }

    #[test]
    fn each_part_goes_into_its_slot_with_the_dock() {
        use nova_remote_protocol::scene::local::Dock;
        let mut replica = Replica::default();
        let mut bitmaps = Bitmaps::default();
        let mut f = frame(1, Delta::whole(&[op(0.1), op(0.2), op(0.3)]));
        f.dock = Some(Dock { at: 1, model: None });
        f.slots = vec![Slot { part: Part::Toast, at: 1 }];
        replica.apply(f);
        let (dock, toast) = ([Prim::Opacity(0.9)], vec![Prim::Opacity(0.8)]);
        let parts = [(Part::Toast, toast.clone())];
        let drawn = replica.compose("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &parts }).to_vec();
        assert_eq!(drawn, [Prim::Opacity(0.1), Prim::Opacity(0.9), Prim::Opacity(0.8), Prim::Opacity(0.2), Prim::Opacity(0.3)], "the dock, then the toast over it");
        let mut f = frame(2, Delta::whole(&[op(0.1)]));
        f.slots = vec![Slot { part: Part::Toast, at: 1 }];
        replica.apply(f);
        assert_eq!(replica.compose("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &parts }), [Prim::Opacity(0.1), Prim::Opacity(0.8)], "at the end");
        replica.apply(frame(3, Delta::whole(&[op(0.1)])));
        assert_eq!(replica.compose("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &parts }), [Prim::Opacity(0.1)], "no slot: not drawn");
    }

    /// T29d (3): a window flying into the Dock or out of it is drawn over
    /// the whole screen, the windows, the bar, the Dock and what the frame
    /// has over them (`nova-comp/src/render.rs`: the flights go over the
    /// scene, only the theme it is leaving over them): at the end of its
    /// way into the Dock it lies on its icon, not under the Dock's glass.
    #[test]
    fn a_window_flying_to_the_dock_goes_over_the_dock_and_the_bar() {
        use nova_remote_protocol::scene::local::Dock;
        let mut bitmaps = Bitmaps::default();
        let (dock, windows, bar) = ([Prim::Opacity(0.9)], vec![Prim::Content { window: nova_core::WindowId(5) }], vec![Prim::Opacity(0.7)]);
        let flight = [Prim::Opacity(0.42)];
        let parts = [(Part::Bar, bar.clone()), (Part::Windows, windows.clone())];
        let mut replica = Replica::default();
        let mut f = frame(1, Delta::whole(&[op(0.1), op(0.2), op(0.3)]));
        f.dock = Some(Dock { at: 1, model: None });
        f.slots = vec![Slot { part: Part::Windows, at: 1 }, Slot { part: Part::Bar, at: 1 }, Slot { part: Part::Toast, at: 2 }];
        replica.apply(f);
        let toast = vec![Prim::Opacity(0.8)];
        let parts = [parts[0].clone(), parts[1].clone(), (Part::Toast, toast.clone())];
        let drawn = replica.compose_over("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &parts }, &flight).to_vec();
        let want = [Prim::Opacity(0.1), windows[0].clone(), bar[0].clone(), dock[0].clone(), Prim::Opacity(0.2), toast[0].clone(), Prim::Opacity(0.3), flight[0].clone()];
        assert_eq!(drawn, want, "the flying window last, over the bar, the Dock and the rest of the frame");
        // Nothing flies: the frame as compose has it.
        let still = replica.compose_over("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &parts }, &[]).to_vec();
        assert_eq!(still, want[..7], "nothing over the frame while nothing flies");
    }

    /// T42b (7): the screenshot overlay goes over a window flying into the
    /// Dock, as on NovaOS (`nova-comp/src/render.rs` `PAST_THE_SCENE`: the
    /// dock flights, then the shot overlay): a window minimized as ⇧⊞5
    /// opens flies under the panel, not over it. The overlay's slot is at
    /// the scene's end, over every other part.
    #[test]
    fn a_window_flying_to_the_dock_goes_under_the_screenshot_overlay() {
        use nova_remote_protocol::scene::local::Dock;
        let mut bitmaps = Bitmaps::default();
        let (dock, windows, toast, shot) = ([Prim::Opacity(0.9)], vec![Prim::Content { window: nova_core::WindowId(5) }], vec![Prim::Opacity(0.8)], vec![Prim::Opacity(0.6), Prim::Opacity(0.65)]);
        let flight = [Prim::Opacity(0.42)];
        let mut replica = Replica::default();
        let mut f = frame(1, Delta::whole(&[op(0.1), op(0.2), op(0.3)]));
        f.dock = Some(Dock { at: 1, model: None });
        f.slots = vec![Slot { part: Part::Windows, at: 1 }, Slot { part: Part::Toast, at: 2 }, Slot { part: Part::Shot, at: 3 }];
        replica.apply(f);
        let parts = [(Part::Windows, windows.clone()), (Part::Toast, toast.clone()), (Part::Shot, shot.clone())];
        let drawn = replica.compose_over("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &parts }, &flight).to_vec();
        let want = [Prim::Opacity(0.1), windows[0].clone(), dock[0].clone(), Prim::Opacity(0.2), toast[0].clone(), Prim::Opacity(0.3), flight[0].clone(), shot[0].clone(), shot[1].clone()];
        assert_eq!(drawn, want, "the flying window over the rest of the frame, the screenshot overlay over it");
        // No overlay: the flight is the last thing drawn, as before.
        let mut f = frame(2, Delta::whole(&[op(0.1), op(0.2), op(0.3)]));
        f.dock = Some(Dock { at: 1, model: None });
        f.slots = vec![Slot { part: Part::Windows, at: 1 }, Slot { part: Part::Toast, at: 2 }];
        replica.apply(f);
        let drawn = replica.compose_over("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &parts }, &flight).to_vec();
        assert_eq!(drawn.last(), Some(&flight[0]), "without the overlay the flight goes last");
    }

    /// «Мониторинг» on its own desk, its frame the whole screen, with the
    /// bar and the dock: on NovaOS (`nova_shell_ui::build`) the windows go
    /// first, the bar over them, the dock over that, and nothing of the
    /// frame's own is between them, so all three have the same place.
    #[test]
    fn a_window_as_big_as_the_screen_goes_under_the_bar_and_the_dock() {
        use nova_remote_protocol::scene::local::Dock;
        let mut bitmaps = Bitmaps::default();
        let (dock, windows, bar) = ([Prim::Opacity(0.9)], vec![Prim::Content { window: nova_core::WindowId(5) }], vec![Prim::Opacity(0.7)]);
        let parts = [(Part::Bar, bar.clone()), (Part::Windows, windows.clone())];
        let as_sent = vec![Slot { part: Part::Bar, at: 1 }, Slot { part: Part::Windows, at: 1 }];
        let as_in_the_scene = vec![Slot { part: Part::Windows, at: 1 }, Slot { part: Part::Bar, at: 1 }];
        for slots in [as_sent, as_in_the_scene] {
            let mut replica = Replica::default();
            let mut f = frame(1, Delta::whole(&[op(0.1), op(0.2)]));
            f.dock = Some(Dock { at: 1, model: None });
            f.slots = slots.clone();
            replica.apply(f);
            let drawn = replica.compose("main", &mut bitmaps, Local { dock: &dock, shift: None, parts: &parts }).to_vec();
            let want = [Prim::Opacity(0.1), windows[0].clone(), bar[0].clone(), dock[0].clone(), Prim::Opacity(0.2)];
            assert_eq!(drawn, want, "the window, then the bar, then the dock over them; slots {slots:?}");
        }
    }
}
