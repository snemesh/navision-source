// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the client keeps of each app window's scene: the app's list of
//! pieces as the last frame left it, of the frame's generation (`epoch`),
//! and the hints that lie on it ([`Motion`]). A whole frame starts a new
//! generation, a delta changes the list. A big frame comes in parts and is
//! applied when its last part (`done`) has come: the parts of a whole
//! frame carry the list one after another, the parts of a delta the same
//! `front` and `back` and their `middle`s one after another; the frame's
//! hints are the last part's that has some. A delta that does not fit
//! asks for the whole window once (`Resend`) and the frames of the lost
//! generation still in flight are dropped, not asked about again.

use crate::apps::motion::{At, Motion, Skip};
use nova_remote_protocol::scene::{Lenient, Piece};
use nova_remote_protocol::surface::{AppBody, AppFrame, SurfaceId, ToServer};
use std::collections::HashMap;
use std::time::Instant;

/// One app window as its last frame left it.
#[derive(Debug, Default)]
pub struct Window {
    /// The frame's number, for `Presented`.
    pub serial: u64,
    /// The window in logical points.
    pub size: (f32, f32),
    /// Buffer pixels per logical point.
    pub scale: f64,
    /// Things move («Меньше движения» is off).
    pub moves: bool,
    list: Vec<Lenient<Piece>>,
    /// The generation `list` is of; 0 before any.
    epoch: u64,
    motion: Motion,
    /// A delta did not fit: frames are ignored until a whole one of a
    /// newer generation comes.
    resyncing: bool,
}

impl Window {
    /// The app's pieces, a piece of a kind this client does not know kept
    /// in its place.
    pub fn list(&self) -> &[Lenient<Piece>] {
        &self.list
    }

    /// The generation the list is of.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The hints that lie on the list.
    pub fn motion(&self) -> &Motion {
        &self.motion
    }

    /// The hints, to draw their motions and answer input with.
    pub fn motion_mut(&mut self) -> &mut Motion {
        &mut self.motion
    }
}

/// What a frame (or a part of one) did.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    /// The window has a new frame to draw; the hints left out of it, for
    /// the log ([`Skip`]).
    Changed(Vec<Skip>),
    /// Nothing new to draw: a part of a frame still coming, or a frame of a
    /// lost generation.
    Waiting,
    /// The delta did not fit: send this, draw the last frame meanwhile.
    Resend(ToServer),
}

/// The app windows of a connection.
#[derive(Debug, Default)]
pub struct Scenes {
    windows: HashMap<SurfaceId, Window>,
    /// The parts come so far of a frame not done yet, by window: one
    /// frame, its lists joined.
    parts: HashMap<SurfaceId, AppFrame>,
}

impl Scenes {
    pub fn apply(&mut self, frame: AppFrame) -> Applied {
        let id = frame.id;
        let (epoch, resyncing) = self.windows.get(&id).map_or((0, false), |w| (w.epoch, w.resyncing));
        if frame.epoch < epoch {
            // Laid out on a list the server has since replaced.
            return Applied::Waiting;
        }
        let whole = matches!(frame.body, AppBody::Whole(_));
        // A whole frame of the lost generation was laid out before the
        // server heard the resend; 0 is a server that does not count them.
        let renewed = whole && (frame.epoch > epoch || frame.epoch == 0);
        if resyncing && !renewed {
            return Applied::Waiting;
        }
        let frame = match self.parts.remove(&id) {
            Some(mut held) if held.serial == frame.serial && held.epoch == frame.epoch => {
                if !join(&mut held, frame) {
                    return self.lost(id);
                }
                held
            }
            // A frame begun anew drops the one never finished.
            _ => frame,
        };
        if !frame.done {
            self.parts.insert(id, frame);
            return Applied::Waiting;
        }
        let AppFrame { serial, epoch, size, scale, motion, body, hints, .. } = frame;
        let window = self.windows.entry(id).or_default();
        let fits = match body {
            AppBody::Whole(list) => {
                window.list = list;
                true
            }
            AppBody::Delta(delta) => delta.apply(&mut window.list).is_ok(),
            // Unpacked by the window's stream (`nova-remote-app` net.rs)
            // before it gets here: one that was not is lost.
            AppBody::Packed(_) => false,
        };
        if !fits {
            return self.lost(id);
        }
        window.resyncing = false;
        window.epoch = epoch;
        window.serial = serial;
        window.size = size;
        window.scale = scale;
        window.moves = motion;
        let skipped = match hints {
            Some(hints) => window.motion.bind(&hints, &window.list),
            None => window.motion.keep(&window.list),
        };
        window.motion.of_frame(serial, motion, size);
        Applied::Changed(skipped)
    }

    /// The window's state is lost: it waits for a whole frame and asks
    /// for it once, its last frame drawn meanwhile (a delta that did not
    /// fit left the list as it was).
    fn lost(&mut self, id: SurfaceId) -> Applied {
        self.parts.remove(&id);
        let window = self.windows.entry(id).or_default();
        window.resyncing = true;
        Applied::Resend(ToServer::Resend { id })
    }

    pub fn window(&self, id: SurfaceId) -> Option<&Window> {
        self.windows.get(&id)
    }

    pub fn window_mut(&mut self, id: SurfaceId) -> Option<&mut Window> {
        self.windows.get_mut(&id)
    }

    /// What to tell the server at `now` of the lists scrolled here, window
    /// by window ([`Motion::scroll_at`]).
    pub fn scroll_at(&mut self, now: Instant) -> Vec<(SurfaceId, At)> {
        let mut out = Vec::new();
        for (id, w) in &mut self.windows {
            out.extend(w.motion.scroll_at(now).into_iter().map(|at| (*id, at)));
        }
        out
    }

    /// How many frames of the windows were drawn with a list moved past
    /// what the app laid out of it, all told ([`Motion::past_reach`]).
    pub fn past_reach(&self) -> u64 {
        self.windows.values().map(|w| w.motion.past_reach()).sum()
    }

    /// What to tell the server once the window's frame is on the glass.
    pub fn presented(&self, id: SurfaceId) -> Option<ToServer> {
        let w = self.windows.get(&id)?;
        (!w.resyncing).then_some(ToServer::Presented { id, serial: w.serial })
    }

    /// A new connection: every window starts again from a whole frame,
    /// its last frame drawn meanwhile.
    pub fn reconnected(&mut self) {
        self.parts.clear();
        for window in self.windows.values_mut() {
            window.resyncing = true;
            // The new connection's server counts from its own start.
            window.epoch = 0;
        }
    }

    /// A window that is gone.
    pub fn gone(&mut self, id: SurfaceId) {
        self.windows.remove(&id);
        self.parts.remove(&id);
    }
}

/// `part`, the next part of the frame `held`, put after it: the lists of
/// a whole frame one after another, the `middle`s of a delta whose `front`
/// and `back` are the same; the hints the last part's that has some.
/// False when the part is not of the same frame's kind.
fn join(held: &mut AppFrame, part: AppFrame) -> bool {
    match (&mut held.body, part.body) {
        (AppBody::Whole(list), AppBody::Whole(more)) => list.extend(more),
        (AppBody::Delta(delta), AppBody::Delta(more)) if (delta.front, delta.back) == (more.front, more.back) => delta.middle.extend(more.middle),
        _ => return false,
    }
    if part.hints.is_some() {
        held.hints = part.hints;
    }
    held.done = part.done;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::motion::tests::{known, op, press, scroll, segment, turn, wave, with_button};
    use nova_anim::RectF;
    use nova_paint::hint::HintKind;
    use nova_remote_protocol::surface::Hint;
    use nova_remote_protocol::scene::{diff, Delta};
    use nova_remote_protocol::surface::AppBody;
    use std::collections::VecDeque;

    const A: SurfaceId = SurfaceId(5);
    const B: SurfaceId = SurfaceId(9);

    fn frame(id: SurfaceId, serial: u64, epoch: u64, body: AppBody, hints: Option<Vec<Lenient<Hint>>>, done: bool) -> AppFrame {
        AppFrame { id, serial, epoch, at_us: 0, size: (800.0, 600.0), scale: 2.0, motion: true, body, hints, done }
    }

    fn whole(id: SurfaceId, serial: u64, epoch: u64, list: &[Piece]) -> AppFrame {
        frame(id, serial, epoch, AppBody::Whole(known(list)), None, true)
    }

    fn delta(id: SurfaceId, serial: u64, epoch: u64, delta: Delta) -> AppFrame {
        frame(id, serial, epoch, AppBody::Delta(delta), None, true)
    }

    fn hinted(mut frame: AppFrame, hints: &[Hint]) -> AppFrame {
        frame.hints = Some(hints.iter().cloned().map(Lenient::Known).collect());
        frame
    }

    fn list(scenes: &Scenes, id: SurfaceId) -> &[Lenient<Piece>] {
        scenes.window(id).expect("the window has a frame").list()
    }

    /// T38c (3), guard: the window moves as its frame says, «Меньше
    /// движения» of NovaOS (`motion: false`) from that frame, things moving
    /// again from the frame that says so; a delta says it as a whole frame.
    #[test]
    fn the_window_moves_as_its_frame_says() {
        let mut scenes = Scenes::default();
        let one = [op(0.1), op(0.2)];
        let mut still = whole(A, 1, 1, &one);
        still.motion = false;
        scenes.apply(still);
        assert!(!scenes.window(A).unwrap().moves, "less motion: the window's motions do not glide");
        let two = [op(0.1), op(0.3)];
        scenes.apply(delta(A, 2, 1, diff(&one, &two)));
        assert!(scenes.window(A).unwrap().moves, "a frame with motion on: they move again");
        let mut still = delta(A, 3, 1, diff(&two, &one));
        still.motion = false;
        scenes.apply(still);
        assert!(!scenes.window(A).unwrap().moves, "and a delta says it too");
    }

    /// T26 (1): a whole frame, then deltas on it; each window keeps a list
    /// of its own; hints come with a frame and stay until a frame brings
    /// others; `Presented` names the frame shown.
    #[test]
    fn whole_then_deltas() {
        let mut scenes = Scenes::default();
        let one = [op(0.1), op(0.2), op(0.3)];
        assert_eq!(scenes.apply(hinted(whole(A, 1, 1, &one), &[scroll("files", (0, 2))])), Applied::Changed(vec![]));
        assert_eq!(scenes.apply(whole(B, 1, 1, &[op(0.9)])), Applied::Changed(vec![]));
        let a = scenes.window(A).expect("the first frame makes the window");
        assert_eq!(a.list(), known(&one));
        assert_eq!((a.serial, a.size, a.scale, a.moves), (1, (800.0, 600.0), 2.0, true));
        assert_eq!(a.motion().laid(), [scroll("files", (0, 2))]);

        let two = [op(0.1), op(0.25), op(0.3), op(0.4)];
        assert_eq!(scenes.apply(delta(A, 2, 1, diff(&one, &two))), Applied::Changed(vec![]));
        assert_eq!(list(&scenes, A), known(&two));
        assert_eq!(scenes.window(A).unwrap().motion().laid(), [scroll("files", (0, 2))], "a frame without hints keeps the last");

        let three = [op(0.25), op(0.3), op(0.4)];
        let mut cleared = delta(A, 3, 1, diff(&two, &three));
        cleared.hints = Some(vec![]);
        assert_eq!(scenes.apply(cleared), Applied::Changed(vec![]));
        assert_eq!(list(&scenes, A), known(&three));
        assert_eq!(scenes.window(A).unwrap().motion().laid(), [], "an empty list of hints clears them");

        assert_eq!(list(&scenes, B), known(&[op(0.9)]), "the other window's list is its own");
        assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial: 3 }));
        assert_eq!(scenes.presented(B), Some(ToServer::Presented { id: B, serial: 1 }));
        assert_eq!(scenes.presented(SurfaceId(77)), None, "a window with no frame");
    }

    /// The server's side of a window for the long run below: its list,
    /// changed a little each frame, sent as deltas; every 97th frame's
    /// delta fits no list the client has (its state is lost); after the
    /// client's `Resend` the next frame goes whole, of a new generation.
    struct Server {
        list: Vec<Piece>,
        serial: u64,
        epoch: u64,
        whole: bool,
        seed: u64,
        lost: usize,
    }

    impl Server {
        fn new() -> Self {
            Self { list: (0..8).map(|i| op(i as f32)).collect(), serial: 0, epoch: 0, whole: true, seed: 7, lost: 0 }
        }

        fn below(&mut self, n: usize) -> usize {
            self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.seed >> 33) as usize % n
        }

        /// The next frame and the list it makes.
        fn next(&mut self) -> (AppFrame, Vec<Piece>) {
            self.serial += 1;
            let old = self.list.clone();
            let at = self.below(self.list.len());
            let new = op(self.serial as f32);
            match self.below(3) {
                0 if self.list.len() < 30 => self.list.insert(at, new),
                1 if self.list.len() > 3 => {
                    self.list.remove(at);
                }
                _ => self.list[at] = new,
            }
            let body = if std::mem::take(&mut self.whole) {
                self.epoch += 1;
                AppBody::Whole(known(&self.list))
            } else if self.serial.is_multiple_of(97) {
                self.lost += 1;
                AppBody::Delta(Delta { front: old.len() as u32 + 1, ..diff(&old, &self.list) })
            } else {
                AppBody::Delta(diff(&old, &self.list))
            };
            (frame(A, self.serial, self.epoch, body, None, true), self.list.clone())
        }
    }

    /// T26 (1): a thousand frames, six in flight. Each loss asks for the
    /// window once; the five frames of the lost generation behind it are
    /// dropped without asking again; the whole frame of the next
    /// generation goes on at once. Every frame drawn is the server's list.
    #[test]
    fn thousand_frames_six_in_flight_resends_per_loss() {
        let mut server = Server::new();
        let mut scenes = Scenes::default();
        let mut flight: VecDeque<(AppFrame, Vec<Piece>)> = VecDeque::new();
        let (mut resends, mut drawn) = (0, 0);
        let mut arrive = |scenes: &mut Scenes, server: &mut Server, (frame, made): (AppFrame, Vec<Piece>)| {
            let serial = frame.serial;
            match scenes.apply(frame) {
                Applied::Changed(skipped) => {
                    assert_eq!(skipped, [], "frame {serial}: no hints");
                    assert_eq!(list(scenes, A), known(&made), "frame {serial} is the server's list");
                    assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial }));
                    drawn += 1;
                }
                Applied::Waiting => {}
                Applied::Resend(ask) => {
                    assert_eq!(ask, ToServer::Resend { id: A }, "frame {serial}");
                    assert_eq!(scenes.presented(A), None, "frame {serial}: nothing of a lost generation is reported shown");
                    resends += 1;
                    server.whole = true;
                }
            }
        };
        for _ in 0..1000 {
            flight.push_back(server.next());
            if flight.len() == 6 {
                arrive(&mut scenes, &mut server, flight.pop_front().unwrap());
            }
        }
        while let Some(sent) = flight.pop_front() {
            arrive(&mut scenes, &mut server, sent);
        }
        assert!(server.lost >= 9, "the run loses state {} times", server.lost);
        assert_eq!(resends, server.lost, "one resend per loss");
        assert_eq!(drawn, 1000 - 6 * server.lost, "per loss the broken frame and the five behind it are dropped, no more");
        assert_eq!(list(&scenes, A), known(&server.list), "the client ends with the server's list");
        assert_eq!(scenes.window(A).unwrap().epoch(), server.epoch);
    }

    /// T26 (1): a frame in parts is applied when its last part has come;
    /// until then the window keeps its last frame. The hints of a part
    /// lie on the whole frame.
    #[test]
    fn parts_apply_on_done() {
        let mut scenes = Scenes::default();
        let one = [op(0.1), op(0.2)];
        assert_eq!(scenes.apply(whole(A, 1, 1, &one)), Applied::Changed(vec![]));

        let first = frame(A, 2, 2, AppBody::Whole(known(&[op(0.3)])), Some(vec![Lenient::Known(scroll("files", (0, 3)))]), false);
        assert_eq!(scenes.apply(first), Applied::Waiting, "a part of a frame");
        assert_eq!(scenes.apply(frame(A, 2, 2, AppBody::Whole(known(&[op(0.4)])), None, false)), Applied::Waiting);
        assert_eq!(list(&scenes, A), known(&one), "the last frame meanwhile");
        assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial: 1 }));
        assert_eq!(scenes.apply(frame(A, 2, 2, AppBody::Whole(known(&[op(0.5)])), None, true)), Applied::Changed(vec![]));
        assert_eq!(list(&scenes, A), known(&[op(0.3), op(0.4), op(0.5)]), "the parts one after another");
        assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial: 2 }));
        assert_eq!(scenes.window(A).unwrap().motion().laid(), [scroll("files", (0, 3))], "the hint lies on the whole frame");

        let part = |middle: f32, done: bool| frame(A, 3, 2, AppBody::Delta(Delta { front: 1, back: 1, middle: known(&[op(middle)]) }), None, done);
        assert_eq!(scenes.apply(part(0.6, false)), Applied::Waiting);
        assert_eq!(list(&scenes, A), known(&[op(0.3), op(0.4), op(0.5)]));
        assert_eq!(scenes.apply(part(0.7, true)), Applied::Changed(vec![]));
        assert_eq!(list(&scenes, A), known(&[op(0.3), op(0.6), op(0.7), op(0.5)]), "a delta's middles one after another");
        assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial: 3 }));
    }

    /// T26 (2): a hint that does not lie on its frame (a range past the
    /// end of the list, a glass that is not there) is left out and said;
    /// the frame is drawn as it is and the hints that lie are kept. Hints
    /// kept from an earlier frame lie on each new list or are left out.
    #[test]
    fn hint_out_of_range_is_skipped() {
        let mut scenes = Scenes::default();
        let rect = RectF::new(20.0, 10.0, 80.0, 32.0);
        let pieces = with_button(2, "save", rect);
        let (len, end) = (pieces.len(), pieces.len() as u32);
        let hints = [
            scroll("files", (0, 4)),
            scroll("long", (3, end + 5)),
            press("save", rect),
            press("gone", rect),
            segment("mode", rect),
            turn((2, end + 1)),
            wave(&[(0, 2), (5, end + 3)]),
        ];
        let Applied::Changed(skipped) = scenes.apply(hinted(whole(A, 1, 1, &pieces), &hints)) else {
            panic!("a frame whose hints do not lie is still drawn");
        };
        assert_eq!(
            skipped,
            [
                Skip::PastEnd { kind: HintKind::Scroll, range: (3, end + 5), len },
                Skip::NoGlass { kind: HintKind::Press, id: "gone".into() },
                Skip::NoGlass { kind: HintKind::Segment, id: "mode".into() },
                Skip::PastEnd { kind: HintKind::Turn, range: (2, end + 1), len },
                Skip::PastEnd { kind: HintKind::Wave, range: (5, end + 3), len },
            ],
            "each hint left out is said, with its kind and why"
        );
        assert_eq!(list(&scenes, A), known(&pieces), "the frame as it is");
        assert_eq!(scenes.window(A).unwrap().motion().laid(), [scroll("files", (0, 4)), press("save", rect)]);
        assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial: 1 }));

        assert_eq!(scenes.apply(hinted(delta(A, 2, 1, diff(&pieces, &pieces)), &[scroll("files", (0, 4))])), Applied::Changed(vec![]));
        let short = pieces[..3].to_vec();
        let Applied::Changed(skipped) = scenes.apply(delta(A, 3, 1, diff(&pieces, &short))) else {
            panic!("the shorter frame is drawn");
        };
        assert_eq!(skipped, [Skip::PastEnd { kind: HintKind::Scroll, range: (0, 4), len: 3 }], "the kept hint no longer lies");
        assert_eq!(list(&scenes, A), known(&short));
        assert_eq!(scenes.window(A).unwrap().motion().laid(), []);
    }

    /// T26b: the window's state is lost (a delta that fits no list, a part
    /// of another kind than the frame's), it asks for the window once and
    /// draws the last frame meanwhile, as `Applied::Resend` says: its list
    /// stays the last frame's through the frames of the lost generation
    /// still in flight, until a whole frame of a newer one comes.
    #[test]
    fn a_lost_window_keeps_its_last_frame_until_a_whole_one() {
        let mut scenes = Scenes::default();
        let one = [op(0.1), op(0.2), op(0.3)];
        assert_eq!(scenes.apply(whole(A, 1, 1, &one)), Applied::Changed(vec![]));
        assert_eq!(scenes.apply(whole(B, 1, 1, &[op(0.9)])), Applied::Changed(vec![]));

        let two = [op(0.1), op(0.4)];
        let broken = Delta { front: one.len() as u32 + 1, ..diff(&one, &two) };
        assert_eq!(scenes.apply(delta(A, 2, 1, broken)), Applied::Resend(ToServer::Resend { id: A }));
        assert_eq!(list(&scenes, A), known(&one), "a delta that did not fit: the last frame meanwhile");
        assert_eq!(scenes.apply(delta(A, 3, 1, diff(&two, &[op(0.5)]))), Applied::Waiting, "a delta of the lost generation");
        assert_eq!(list(&scenes, A), known(&one), "still the last frame while the whole one is on its way");
        assert_eq!(list(&scenes, B), known(&[op(0.9)]), "the other window keeps its own");

        let three = [op(0.6), op(0.7)];
        assert_eq!(scenes.apply(whole(A, 4, 2, &three)), Applied::Changed(vec![]));
        assert_eq!(list(&scenes, A), known(&three), "the whole frame of the new generation replaces it");
        assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial: 4 }));

        // A frame in parts whose next part is of another kind: lost too.
        assert_eq!(scenes.apply(frame(A, 5, 2, AppBody::Whole(known(&[op(0.8)])), None, false)), Applied::Waiting);
        let other_kind = frame(A, 5, 2, AppBody::Delta(Delta { front: 1, back: 0, middle: known(&[op(0.85)]) }), None, true);
        assert_eq!(scenes.apply(other_kind), Applied::Resend(ToServer::Resend { id: A }));
        assert_eq!(list(&scenes, A), known(&three), "parts that do not join: the last frame meanwhile");
        assert_eq!(scenes.apply(whole(A, 6, 3, &[op(1.0)])), Applied::Changed(vec![]));
        assert_eq!(list(&scenes, A), known(&[op(1.0)]));
    }

    /// T36c (guard): the daemon sends a placeholder (`Lenient::Unknown`)
    /// where it left a piece of the program's out, so that the hints'
    /// positions are the program's. The client keeps it in its place: the
    /// hints over it lie (no `Skip`), a delta that counts it in `front`
    /// fits (no `Resend`), and what is drawn is every piece but it.
    #[test]
    fn a_placeholder_keeps_its_place_and_is_not_drawn() {
        let mut scenes = Scenes::default();
        let k = |a: f32| Lenient::Known(op(a));
        let one = vec![k(0.1), Lenient::Unknown, k(0.2), k(0.3), Lenient::Unknown, k(0.4)];
        let hints = [scroll("files", (1, 5)), turn((0, 6)), wave(&[(4, 5), (5, 6)])];
        let first = frame(A, 1, 1, AppBody::Whole(one.clone()), Some(hints.iter().cloned().map(Lenient::Known).collect()), true);
        assert_eq!(scenes.apply(first), Applied::Changed(vec![]), "hints over the placeholders lie on the program's positions");
        assert_eq!(list(&scenes, A), one, "the placeholders in their places");
        assert_eq!(scenes.window(A).unwrap().motion().laid(), hints);

        // The program changes 0.3: 3 kept in front, counting a placeholder.
        let two = Delta { front: 3, back: 2, middle: vec![k(0.35)] };
        assert_eq!(scenes.apply(delta(A, 2, 1, two)), Applied::Changed(vec![]), "the hints still lie");
        let want = vec![k(0.1), Lenient::Unknown, k(0.2), k(0.35), Lenient::Unknown, k(0.4)];
        assert_eq!(list(&scenes, A), want);
        assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial: 2 }));
        let drawn: Vec<&Piece> = list(&scenes, A).iter().filter_map(Lenient::known).collect();
        assert_eq!(drawn, [&op(0.1), &op(0.2), &op(0.35), &op(0.4)], "what is drawn: every piece but the placeholders");
    }

    /// T26b: a new connection starts every window again from a whole frame,
    /// and each draws its last frame meanwhile: the list stays through
    /// `reconnected()` and the new server's deltas before its whole frame,
    /// a frame in parts of the old connection is dropped.
    #[test]
    fn reconnected_keeps_the_last_frame_until_a_whole_one() {
        let mut scenes = Scenes::default();
        let one = [op(0.1), op(0.2), op(0.3)];
        assert_eq!(scenes.apply(whole(A, 7, 3, &one)), Applied::Changed(vec![]));
        assert_eq!(scenes.apply(whole(B, 4, 2, &[op(0.9)])), Applied::Changed(vec![]));
        assert_eq!(scenes.apply(frame(A, 8, 3, AppBody::Whole(known(&[op(0.4)])), None, false)), Applied::Waiting, "a part of the old connection");

        scenes.reconnected();
        assert_eq!(list(&scenes, A), known(&one), "after a reconnect: the last frame meanwhile");
        assert_eq!(list(&scenes, B), known(&[op(0.9)]), "every window keeps its own");
        assert_eq!(scenes.presented(A), None, "nothing is reported shown before the new connection's whole frame");

        // The new connection's server counts from its own start.
        assert_eq!(scenes.apply(delta(A, 1, 1, diff(&one, &[op(0.5)]))), Applied::Waiting, "a delta before the whole frame");
        assert_eq!(list(&scenes, A), known(&one), "still the last frame");

        let fresh = [op(0.6), op(0.7)];
        assert_eq!(scenes.apply(whole(A, 2, 1, &fresh)), Applied::Changed(vec![]));
        assert_eq!(list(&scenes, A), known(&fresh), "the old connection's parts are not joined to it");
        assert_eq!(scenes.presented(A), Some(ToServer::Presented { id: A, serial: 2 }));
        assert_eq!(list(&scenes, B), known(&[op(0.9)]), "a window with no new frame yet still draws its last");
    }
}
