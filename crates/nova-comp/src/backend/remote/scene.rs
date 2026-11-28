// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's scene for the client (`nova_remote_protocol::scene`): what
//! a screen's monitor drew last ([`crate::chrome::shell::Shell::scene`]),
//! as pieces, with where windows' pixels go, the wallpaper and the cursor.
//! The client draws it on its own GPU, so the shell is there whole, as
//! laid out here.
//!
//! A screen gets a frame only while it has fewer frames the client has not
//! shown (`Shown`) than the daemon's pace allows (`Pace{scene_frames}`, one
//! until it says), and something changed since: a screen gets no more
//! frames than cross the network meanwhile, and none while nothing
//! changes. A frame sends only what changed in the list since the frame
//! sent before it ([`scene::diff`]); after `Resync`, all of it.
//! Each whole frame starts a new generation of the screen (`Frame::epoch`),
//! so the client drops what is still in flight of the lost one.
//! A bitmap's pixels go to the daemon once, by hash (the daemon serves them
//! on the blob channel); the hash is kept per [`Bitmap::id`], since a
//! bitmap never changes. A program's own cursor picture goes the same way.
//! A line with a letter the Mac's bundle has no glyph for (an emoji) goes
//! as its picture in its place, as such a bitmap ([`nova_raster::cover`]),
//! rastered at the screen's scale (`Now::scale`).

use super::local::{self, Kept, LocalNow};
use nova_paint::{Bitmap, Prim};
use nova_raster::cover::Pictures;
use nova_remote_feed::ToDaemon;
use nova_remote_protocol::{
    blob::BlobId,
    scene::{self, AgentPointer, BitmapRef, Cursor, Delta, Frame, LayerPlace, Piece, Place, ToClient, ToServer, Wall},
    wire,
};
use std::collections::{HashMap, HashSet, VecDeque};

/// How many bitmaps' hashes are kept, and how many blobs the daemon is
/// remembered to have: an app icon each in the Dock and «Программы», a
/// cover, screenshots' thumbnails — hundreds. Past this both are
/// forgotten whole: hashes are made again (a 64 px icon in microseconds)
/// and blobs sent again, which the daemon takes as a refresh.
const BITMAPS: usize = 4096;

/// What a screen shows now, gathered from the compositor.
pub(super) struct Now<'a> {
    pub screen: &'a str,
    /// The screen in logical points.
    pub size: (f32, f32),
    /// Pixels per point of the screen: a line's picture is rastered at it.
    pub scale: f64,
    pub prims: &'a [Prim],
    pub wall: Option<Wall>,
    pub places: Vec<Place>,
    /// Where other programs' layer surfaces go ([`Frame::layers`]), each
    /// slot's bottom first: for a client that draws them (`Draws.layers`).
    pub layers: Vec<LayerPlace>,
    pub cursor: Pointer,
    /// The parts the client draws itself ([`local`]).
    pub local: LocalNow<'a>,
    /// The agent's pointer, for a client that draws its halo.
    pub agent_pointer: Option<AgentPointer>,
}

/// The pointer's shape as the compositor has it: a program's own picture
/// still as pixels, which go by hash as the scene's bitmaps do.
#[derive(Clone)]
pub(super) enum Pointer {
    Shape(Cursor),
    /// `hotspot` in the bitmap's pixels; `scale` buffer pixels per logical one.
    Picture { bitmap: Bitmap, hotspot: (u32, u32), scale: f64 },
}

/// What a screen was sent.
#[derive(Default)]
struct Sent {
    serial: u64,
    /// The last frame the client showed.
    shown: u64,
    /// The client asked for all of it (`Resync`): the next frame is whole.
    whole: bool,
    pieces: Vec<Piece>,
    size: (f32, f32),
    wall: Option<Wall>,
    places: Vec<Place>,
    layers: Vec<LayerPlace>,
    cursor: Option<Cursor>,
    agent_pointer: Option<AgentPointer>,
    local: Kept,
    /// `local` and `cursor` as the client has them after each frame from
    /// the last shown on, by serial, oldest first. On `Resync` the client drops every frame it
    /// has not shown, so it has what the last shown one told.
    told: VecDeque<(u64, Kept, Option<Cursor>)>,
}

impl Sent {
    /// Frames sent the client has not shown yet.
    fn ahead(&self) -> u64 {
        self.serial - self.shown
    }
}

#[derive(Default)]
pub(super) struct Scenes {
    screens: HashMap<String, Sent>,
    hashes: HashMap<u64, BlobId>,
    /// Blobs the daemon has from this compositor.
    given: HashSet<BlobId>,
    /// Each screen's generation, the last whole frame's. Kept past
    /// `Resync` and a new client: it only grows, so a client never takes a
    /// new whole frame for one of an old generation.
    epochs: HashMap<String, u64>,
    /// The daemon's `Pace{scene_frames}`: how many frames a screen may
    /// have that the client has not shown. Below one (not told, or a
    /// daemon's mistake) it is one.
    pace: u32,
    /// The pictures of lines the Mac's bundle does not cover.
    pictures: Pictures,
}

impl Scenes {
    /// A client attached (or went): every screen starts anew, whole.
    /// The pace too starts at one: the daemon tells its own after `Attached`.
    pub fn reset(&mut self) {
        self.screens.clear();
        self.pace = 1;
    }

    /// The daemon is new: it has no blobs, and may be one that never tells
    /// a pace.
    pub fn new_daemon(&mut self) {
        self.screens.clear();
        self.given.clear();
        self.pace = 1;
    }

    /// The daemon's `Pace{scene_frames}`: a screen may have up to
    /// `scene_frames` frames the client has not shown yet; the screens that
    /// may get a frame now and could not before.
    pub fn pace(&mut self, scene_frames: u32) -> Vec<String> {
        let held: Vec<String> = self.screens.keys().filter(|s| !self.ready(s)).cloned().collect();
        self.pace = scene_frames.max(1);
        held.into_iter().filter(|s| self.ready(s)).collect()
    }

    fn frames_ahead(&self) -> u64 {
        u64::from(self.pace.max(1))
    }

    /// Whether `screen` may get a frame now: fewer frames not shown than the pace.
    pub fn ready(&self, screen: &str) -> bool {
        self.screens.get(screen).is_none_or(|s| s.ahead() < self.frames_ahead())
    }

    /// The client said something of its scene; the screen whose frame may
    /// go now, if one may.
    pub fn heard(&mut self, msg: ToServer) -> Option<String> {
        match msg {
            ToServer::Shown { screen, serial } => {
                let most = self.frames_ahead();
                let sent = self.screens.get_mut(&screen)?;
                let was = sent.ahead() >= most;
                sent.shown = sent.shown.max(serial.min(sent.serial));
                while sent.told.front().is_some_and(|(n, ..)| *n < sent.shown) {
                    sent.told.pop_front();
                }
                (was && sent.ahead() < most).then_some(screen)
            }
            ToServer::Resync { screen } => {
                // Sent whole next, at once, numbered on: the client tells
                // only frames newer than the last it told. Of its parts and
                // the cursor the client keeps what the frames it showed told,
                // so only that is not told again.
                let (serial, (local, cursor)) = match self.screens.remove(&screen) {
                    Some(s) => {
                        let shown = s.told.into_iter().find(|(n, ..)| *n == s.shown).map(|(_, local, cursor)| (local, cursor));
                        (s.serial, shown.unwrap_or_default())
                    }
                    None => (0, (Kept::default(), None)),
                };
                let told = VecDeque::from([(serial, local.clone(), cursor.clone())]);
                self.screens.insert(screen.clone(), Sent { serial, shown: serial, whole: true, local, cursor, told, ..Sent::default() });
                Some(screen)
            }
        }
    }

    /// The frame of `now` for the daemon, with the blobs it shows that the
    /// daemon does not have; nothing when the screen is not ready or
    /// nothing changed.
    pub fn frame(&mut self, now: Now, out: &mut Vec<ToDaemon>) {
        if !self.ready(now.screen) {
            return;
        }
        if self.hashes.len() > BITMAPS {
            self.hashes.clear();
        }
        if self.given.len() > BITMAPS {
            self.given.clear();
        }
        let (hashes, given) = (&mut self.hashes, &mut self.given);
        let mut blob_of = |bitmap: &Bitmap| {
            let id = *hashes.entry(bitmap.id()).or_insert_with(|| BlobId::of(&bitmap.rgba));
            if given.insert(id) {
                out.push(ToDaemon::Blob { id, bytes: bitmap.rgba.to_vec() });
            }
            id
        };
        let sent = self.screens.entry(now.screen.to_string()).or_default();
        let parts = local::parts(&now.local, &sent.local, &mut blob_of);
        let pictures = &mut self.pictures;
        let mut piece = |prim: &Prim, blob_of: &mut dyn FnMut(&Bitmap) -> BlobId| match prim {
            Prim::Text { pos, text, style } => match pictures.of(text, style, now.scale) {
                Some((bitmap, (w, h))) => Piece::of(&Prim::Bitmap { rect: nova_anim::RectF::new(pos.0, pos.1, w, h), bitmap, src: None }, blob_of),
                None => Piece::of(prim, blob_of),
            },
            _ => Piece::of(prim, blob_of),
        };
        let pieces: Vec<Piece> = now.prims.iter().enumerate().filter(|(i, _)| !parts.skips(*i)).map(|(_, p)| piece(p, &mut blob_of)).collect();
        self.pictures.end_frame();
        let fresh = sent.serial == 0 || sent.whole;
        let shape = match &now.cursor {
            Pointer::Shape(cursor) => cursor.clone(),
            Pointer::Picture { bitmap, hotspot, scale } => {
                let bitmap = BitmapRef { width: bitmap.width, height: bitmap.height, blob: blob_of(bitmap) };
                Cursor::Image { bitmap, hotspot: *hotspot, scale: *scale }
            }
        };
        let cursor = (sent.cursor.as_ref() != Some(&shape)).then_some(shape);
        // Only a client that draws the layers itself is told where they go.
        let layers = if now.local.draws.layers { now.layers } else { Vec::new() };
        let same = pieces == sent.pieces
            && now.places == sent.places
            && layers == sent.layers
            && now.wall.map(timeless_wall) == sent.wall.map(timeless_wall)
            && now.size == sent.size
            && now.agent_pointer.map(timeless_pointer) == sent.agent_pointer.map(timeless_pointer);
        if !fresh && cursor.is_none() && same && !parts.changed(&sent.local) {
            return;
        }
        let prims = if fresh { Delta::whole(&pieces) } else { scene::diff(&sent.pieces, &pieces) };
        sent.serial += 1;
        let epoch = self.epochs.entry(now.screen.to_string()).or_default();
        if fresh {
            *epoch += 1;
        }
        let frame = Frame {
            screen: now.screen.to_string(),
            serial: sent.serial,
            epoch: *epoch,
            size: now.size,
            wall: now.wall,
            prims,
            places: now.places.clone(),
            layers: layers.clone(),
            cursor: cursor.clone(),
            dock: parts.dock.clone(),
            look: parts.look.clone(),
            moving: parts.moving,
            slots: parts.slots.clone(),
            models: parts.models.clone(),
            reveal: parts.reveal,
            agent_pointer: now.agent_pointer,
        };
        match wire::encode(&ToClient::Frame(frame)) {
            Ok(cbor) => out.push(ToDaemon::Model(cbor)),
            Err(err) => {
                tracing::warn!(screen = now.screen, %err, "remote: a scene does not encode");
                sent.serial -= 1;
                return;
            }
        }
        parts.keep(&mut sent.local);
        sent.whole = false;
        sent.pieces = pieces;
        sent.places = now.places;
        sent.layers = layers;
        sent.wall = now.wall;
        sent.size = now.size;
        sent.agent_pointer = now.agent_pointer;
        if cursor.is_some() {
            sent.cursor = cursor;
        }
        sent.told.push_back((sent.serial, sent.local.clone(), sent.cursor.clone()));
    }
}

/// `wall` without its change's time ([`Wall::ago_ms`]): the client runs the
/// dissolve from the change, so its time alone is no reason for a frame; a
/// whole frame tells it as it is then.
fn timeless_wall(wall: Wall) -> Wall {
    Wall { ago_ms: 0, ..wall }
}

/// `pointer` without the halo's time (`ago_ms`, `left_ms`), but with whether
/// the agent drives: the client runs the fade from the event.
fn timeless_pointer(pointer: AgentPointer) -> AgentPointer {
    let left_ms = if pointer.left_ms == u32::MAX { u32::MAX } else { 0 };
    AgentPointer { ago_ms: 0, left_ms, ..pointer }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;
    use nova_core::WindowId;

    /// A prim with no bitmap: a window's content.
    fn plate(id: u64) -> Prim {
        Prim::Content { window: WindowId(id) }
    }

    fn now<'a>(prims: &'a [Prim]) -> Now<'a> {
        let cursor = Pointer::Shape(Cursor::Named("default".into()));
        Now { screen: "a", size: (100.0, 50.0), scale: 1.0, prims, wall: None, places: Vec::new(), layers: Vec::new(), cursor, local: LocalNow::default(), agent_pointer: None }
    }

    fn frames(out: &[ToDaemon]) -> Vec<Frame> {
        out.iter()
            .filter_map(|m| match m {
                ToDaemon::Model(cbor) => match wire::decode::<ToClient>(cbor).unwrap() {
                    ToClient::Frame(f) => Some(f),
                    ToClient::Packed(_) => None,
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_frame_waits_for_the_last_to_be_shown_and_sends_what_changed() {
        let mut scenes = Scenes::default();
        let mut out = Vec::new();
        let one = [plate(1), plate(2)];
        scenes.frame(now(&one), &mut out);
        let first = frames(&out);
        assert_eq!(first.len(), 1);
        assert_eq!((first[0].serial, first[0].prims.middle.len()), (1, 2));
        assert_eq!(first[0].cursor, Some(Cursor::Named("default".into())));
        // Not shown yet: nothing goes.
        let two = [plate(1), plate(3)];
        out.clear();
        scenes.frame(now(&two), &mut out);
        assert!(out.is_empty());
        assert_eq!(scenes.heard(ToServer::Shown { screen: "a".into(), serial: 1 }), Some("a".into()));
        scenes.frame(now(&two), &mut out);
        let second = frames(&out);
        assert_eq!((second[0].serial, second[0].prims.front, second[0].prims.middle.len()), (2, 1, 1));
        assert_eq!(second[0].cursor, None, "the cursor goes only when it changed");
        // Shown, and nothing changed: nothing goes.
        scenes.heard(ToServer::Shown { screen: "a".into(), serial: 2 });
        out.clear();
        scenes.frame(now(&two), &mut out);
        assert!(out.is_empty());
        // A resync sends it whole.
        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        scenes.frame(now(&two), &mut out);
        assert_eq!(frames(&out)[0].prims.middle.len(), 2);
    }

    #[test]
    fn whole_frame_bumps_epoch() {
        let mut scenes = Scenes::default();
        let mut out = Vec::new();
        let (one, two) = ([plate(1), plate(2)], [plate(1), plate(3)]);
        let whole = |f: &Frame| (f.prims.front, f.prims.back);

        scenes.frame(now(&one), &mut out);
        let first = frames(&out).remove(0);
        assert_eq!(whole(&first), (0, 0), "the first frame is whole");
        assert!(first.epoch > 0, "a whole frame starts a generation: 0 is a server that does not count them");

        scenes.heard(ToServer::Shown { screen: "a".into(), serial: first.serial });
        out.clear();
        scenes.frame(now(&two), &mut out);
        let delta = frames(&out).remove(0);
        assert_eq!(delta.prims.front, 1, "a delta");
        assert_eq!(delta.epoch, first.epoch, "a delta keeps the generation");

        // The client lost track: the next frame is whole, of a new generation.
        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        out.clear();
        scenes.frame(now(&two), &mut out);
        let again = frames(&out).remove(0);
        assert_eq!((whole(&again), again.prims.middle.len()), ((0, 0), 2), "whole after the resync");
        assert!(again.epoch > first.epoch, "a whole frame after a resync bumps the generation: {} then {}", first.epoch, again.epoch);

        scenes.heard(ToServer::Shown { screen: "a".into(), serial: again.serial });
        out.clear();
        scenes.frame(now(&one), &mut out);
        let next = frames(&out).remove(0);
        assert_eq!((next.prims.front, next.epoch), (1, again.epoch), "deltas after it keep the new generation");

        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        out.clear();
        scenes.frame(now(&one), &mut out);
        let third = frames(&out).remove(0);
        assert!(third.epoch > again.epoch, "each whole frame bumps it: {} then {}", again.epoch, third.epoch);

        // Another screen counts its own, from its own whole frame.
        out.clear();
        scenes.frame(Now { screen: "b", ..now(&one) }, &mut out);
        let b = frames(&out).remove(0);
        assert_eq!((b.screen.as_str(), whole(&b)), ("b", (0, 0)));
        assert!(b.epoch > 0, "screen b's first whole frame has a generation");
    }

    /// T6c. The client lost track of a delta still in flight and asked for
    /// the whole list: the next frame goes at once, whole, numbered on from
    /// the last one (`Frame::serial` grows by one per frame of the screen).
    /// The Mac tells only frames newer than the last it told, so a count
    /// that starts again would never be told shown, and the screen would
    /// get no frame more until a reconnect.
    #[test]
    fn after_a_resync_the_next_frame_is_whole_and_numbered_on() {
        let mut scenes = Scenes::default();
        let mut out = Vec::new();
        let (one, two, three) = ([plate(1), plate(2)], [plate(1), plate(3)], [plate(4), plate(3)]);
        let whole = |f: &Frame| (f.prims.front, f.prims.back, f.prims.middle.len());

        scenes.frame(now(&one), &mut out);
        let first = frames(&out).remove(0);
        scenes.heard(ToServer::Shown { screen: "a".into(), serial: first.serial });
        out.clear();
        scenes.frame(now(&two), &mut out);
        let lost = frames(&out).remove(0);
        assert_eq!(lost.prims.front, 1, "a delta, which the client finds does not fit");

        // Not shown: the client asks for all of it instead.
        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()), "the screen may get a frame at once");
        out.clear();
        scenes.frame(now(&two), &mut out);
        let sent = frames(&out);
        assert_eq!(sent.len(), 1, "the whole frame goes at once, not after a Shown of the lost one");
        let renewed = &sent[0];
        assert_eq!(whole(renewed), (0, 0, 2), "the frame after the resync is whole");
        assert!(renewed.epoch > lost.epoch, "of a new generation: {} after {}", renewed.epoch, lost.epoch);
        assert!(renewed.serial > lost.serial, "numbered on from the last frame sent, not from 1: {} after {}", renewed.serial, lost.serial);

        // Shown: the screen goes on from it with deltas, numbered on.
        assert_eq!(scenes.heard(ToServer::Shown { screen: "a".into(), serial: renewed.serial }), Some("a".into()), "the whole frame shown, the next may go");
        out.clear();
        scenes.frame(now(&three), &mut out);
        let next = frames(&out).remove(0);
        assert_eq!((next.prims.front, next.epoch), (0, renewed.epoch), "a delta of the new generation");
        assert_eq!(next.prims.back, 1, "it keeps the last piece");
        assert_eq!(next.serial, renewed.serial + 1, "one more than the whole frame");
    }

    /// The scene of the T6d tests: the window the pointer drags (0..2), the
    /// dock (2..4), a toast (4..5) and one piece the server draws.
    fn prims() -> [Prim; 6] {
        [plate(1), plate(2), plate(3), plate(4), plate(5), plate(6)]
    }

    fn theme() -> nova_theme::Theme {
        nova_theme::Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap()
    }

    /// What the shell shows of the parts the client draws itself: the dock
    /// grown to `peak`, the look in `mode`, theme change `reveal` opening,
    /// toast `toast` and the window the pointer drags.
    fn parts_now(theme: &nova_theme::Theme, peak: f32, mode: nova_theme::Mode, reveal: u64, toast: u64) -> LocalNow<'_> {
        use nova_remote_protocol::scene::local::{toast::ToastModel, DockModel, Draws, Model, RevealModel};
        let zone = RectF::new(0.0, 0.0, 100.0, 50.0);
        let dock = DockModel {
            zone,
            windows: vec![(WindowId(1), "foot".into())],
            minimized: vec![],
            elsewhere: vec![],
            looks: vec![],
            starting: vec![],
            away: (0.0, 1.0),
            toast: false,
            peak,
        };
        LocalNow {
            draws: Draws::ALL,
            dock: Some(local::DockNow { span: 2..4, model: dock, icons: vec![] }),
            look: Some(local::LookNow { theme, mode, solid: false, motion: true, recolor: None }),
            moving: Some((WindowId(1), 0..2, 7)),
            parts: vec![local::PartNow { span: 4..5, model: Model::Toast(ToastModel { serial: toast, text: "Скоро".into(), zone }), pictures: vec![] }],
            reveal: Some(RevealModel { serial: reveal, x: 10.0, y: 10.0, r0: 4.0, secs: 0.42, ago_ms: 0 }),
        }
    }

    fn pointer(name: &str) -> Pointer {
        Pointer::Shape(Cursor::Named(name.into()))
    }

    /// What a frame tells the client as new of its parts and the cursor:
    /// the theme change to open, the dock's model (its peak), the look (its
    /// mode), the parts' models and the cursor.
    type News = (Option<u64>, Option<f32>, Option<nova_theme::Mode>, usize, Option<Cursor>);

    fn news(f: &Frame) -> News {
        let peak = f.dock.as_ref().and_then(|d| d.model.as_ref()).map(|m| m.peak);
        (f.reveal.map(|r| r.serial), peak, f.look.as_ref().map(|l| l.mode), f.models.len(), f.cursor.clone())
    }

    /// The one frame `scenes` lays out of `now`.
    fn one_frame(scenes: &mut Scenes, now: Now) -> Frame {
        let mut out = Vec::new();
        scenes.frame(now, &mut out);
        let mut sent = frames(&out);
        assert_eq!(sent.len(), 1, "one frame goes");
        sent.remove(0)
    }

    /// T6d. The client lost track of a delta and asked for the whole list
    /// while a theme change opens and an app's icon hops in the dock. On
    /// `Resync` the Mac drops only the list; its dock, look, parts, theme
    /// change and cursor stay as they were told. The whole frame that
    /// follows must not tell them again as new: the same `RevealModel`
    /// would open the theme from the start (the half-open frame taken as
    /// the old theme), the same `DockModel` restarts the icon's hop
    /// (`LocalDock::model` sets `came`). What says where they go (the
    /// dock's place, the slots, the dragged window) is in it all the same.
    #[test]
    fn after_a_resync_the_parts_told_before_are_not_told_again() {
        use nova_theme::Mode;
        let (t, all) = (theme(), prims());
        let mut scenes = Scenes::default();
        let first = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        assert_eq!(news(&first), (Some(3), Some(1.5), Some(Mode::Dark), 1, Some(Cursor::Named("default".into()))), "the first frame tells all of it");
        scenes.heard(ToServer::Shown { screen: "a".into(), serial: first.serial });

        // A delta of the server's own pieces only, which the client finds does not fit.
        let other = [plate(1), plate(2), plate(3), plate(4), plate(5), plate(7)];
        let lost = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&other) });
        assert_eq!((lost.prims.front, lost.prims.back), (2, 0), "a delta: the two pieces of the dragged window kept");
        assert_eq!(news(&lost), (None, None, None, 0, None), "nothing of the parts changed");

        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        let renewed = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&other) });
        assert_eq!((renewed.prims.front, renewed.prims.back), (0, 0), "whole");
        assert!(renewed.epoch > lost.epoch, "of a new generation");
        assert_eq!(
            news(&renewed),
            (None, None, None, 0, None),
            "(reveal, dock model's peak, look's mode, part models, cursor) told before the resync go again as new: \
             the Mac opens the theme change from the start and the dock's icon hops again"
        );
        let dock_at = |f: &Frame| f.dock.as_ref().map(|d| d.at);
        assert_eq!(dock_at(&renewed), dock_at(&first), "the whole frame says where the dock goes");
        assert!(dock_at(&renewed).is_some());
        assert_eq!(renewed.slots, first.slots, "and where the toast goes");
        assert!(!renewed.slots.is_empty());
        assert_eq!(renewed.moving, first.moving, "and which pieces are the dragged window");
        assert!(renewed.moving.is_some());
    }

    /// T6d. What changed while the resync was on its way is told with the
    /// whole frame: the next theme change, the dock, the look, the toast
    /// and the cursor.
    #[test]
    fn after_a_resync_a_part_that_changed_meanwhile_is_told() {
        use nova_theme::Mode;
        let (t, all) = (theme(), prims());
        let mut scenes = Scenes::default();
        let first = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        scenes.heard(ToServer::Shown { screen: "a".into(), serial: first.serial });
        let other = [plate(1), plate(2), plate(3), plate(4), plate(5), plate(7)];
        one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&other) });

        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        let renewed = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Light, 4, 2), cursor: pointer("text"), ..now(&other) });
        assert_eq!(
            news(&renewed),
            (Some(4), Some(2.0), Some(Mode::Light), 1, Some(Cursor::Named("text".into()))),
            "(reveal, dock model's peak, look's mode, part models, cursor) changed during the resync are told"
        );
    }

    /// T6d. The frame the client lost was the first to tell some news (the
    /// dock grew, the pointer became a text cursor): the Mac dropped that
    /// frame whole, its news with it (`Applied::Resync` takes none of its
    /// models), so the whole frame tells that news again. What the frames
    /// before it told, which the Mac showed, it does not.
    #[test]
    fn after_a_resync_the_news_of_the_lost_frame_is_told_again() {
        use nova_theme::Mode;
        let (t, all) = (theme(), prims());
        let mut scenes = Scenes::default();
        let first = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        scenes.heard(ToServer::Shown { screen: "a".into(), serial: first.serial });
        let lost = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("text"), ..now(&all) });
        assert_eq!(news(&lost), (None, Some(2.0), None, 0, Some(Cursor::Named("text".into()))), "the lost frame tells the dock and the cursor");

        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        let renewed = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("text"), ..now(&all) });
        assert_eq!(
            (renewed.dock.as_ref().and_then(|d| d.model.as_ref()).map(|m| m.peak), renewed.cursor.clone()),
            (Some(2.0), Some(Cursor::Named("text".into()))),
            "the dock and the cursor the Mac never took are told again: else its dock stays small and its cursor an arrow"
        );
        assert_eq!(news(&renewed), (None, Some(2.0), None, 0, Some(Cursor::Named("text".into()))), "but not the theme change, the look or the toast it showed");
    }

    /// T6d, guard: a new client (or a new daemon, and so a new connection)
    /// has none of the parts: its first frame tells all of them. (Whether
    /// it opens a theme change already on its way is not asked here.)
    #[test]
    fn a_new_client_is_told_every_part() {
        use nova_theme::Mode;
        let (t, all) = (theme(), prims());
        for new in [Scenes::reset as fn(&mut Scenes), Scenes::new_daemon] {
            let mut scenes = Scenes::default();
            let first = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
            scenes.heard(ToServer::Shown { screen: "a".into(), serial: first.serial });
            new(&mut scenes);
            let again = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
            let told = |f: &Frame| {
                let (_, peak, mode, models, cursor) = news(f);
                (peak, mode, models, cursor)
            };
            assert_eq!(told(&again), told(&first), "(dock model's peak, look's mode, part models, cursor) go to the new client");
        }
    }

    // ---- T24: frames ahead by the daemon's `Pace{scene_frames}` ----

    fn shown(scenes: &mut Scenes, serial: u64) -> Option<String> {
        scenes.heard(ToServer::Shown { screen: "a".into(), serial })
    }

    /// The frame `scenes` lays out of `now`, if one goes.
    fn maybe_frame(scenes: &mut Scenes, now: Now) -> Option<Frame> {
        let mut out = Vec::new();
        scenes.frame(now, &mut out);
        let mut sent = frames(&out);
        assert!(sent.len() <= 1, "one frame of a screen at a time");
        sent.pop()
    }

    /// Lists of one, two, three and four pieces, each the one before and one more.
    fn growing() -> [Vec<Prim>; 4] {
        [vec![plate(1)], vec![plate(1), plate(2)], vec![plate(1), plate(2), plate(3)], vec![plate(1), plate(2), plate(3), plate(4)]]
    }

    /// T24. Under `Pace{3}` a screen has up to three frames the client has
    /// not shown: the shell's scene goes on while the last frames cross the
    /// network, not one frame a round trip (~20 fps at 30 ms). Each frame is
    /// the delta from the frame sent before it, which the client applies
    /// first, not from the one it showed.
    #[test]
    fn frames_ahead_by_pace() {
        let mut scenes = Scenes::default();
        let lists = growing();
        scenes.pace(3);
        let first = maybe_frame(&mut scenes, now(&lists[0])).expect("the first frame goes");
        let second = maybe_frame(&mut scenes, now(&lists[1])).expect("Pace{3}: the second frame goes before the first is shown");
        let third = maybe_frame(&mut scenes, now(&lists[2])).expect("Pace{3}: the third frame goes with two not shown");
        assert_eq!([first.serial, second.serial, third.serial], [1, 2, 3], "numbered one by one");
        assert_eq!([second.epoch, third.epoch], [first.epoch; 2], "deltas keep the generation");
        assert_eq!((third.prims.front, third.prims.back, third.prims.middle.len()), (2, 0, 1), "the delta from the frame sent before, not from the one shown");
        assert!(!scenes.ready("a"), "three frames not shown: Pace{{3}} is full");
        assert_eq!(maybe_frame(&mut scenes, now(&lists[3])).map(|f| f.serial), None, "a fourth frame waits");

        assert_eq!(shown(&mut scenes, 1), Some("a".into()), "the first shown: room for one more, the screen may go");
        let fourth = maybe_frame(&mut scenes, now(&lists[3])).expect("the fourth frame goes once the first is shown");
        assert_eq!((fourth.serial, fourth.prims.front, fourth.prims.middle.len()), (4, 3, 1), "numbered on, the delta from the third");

        // All shown and nothing changed: nothing goes, as with one frame.
        shown(&mut scenes, 4);
        assert!(scenes.ready("a"));
        assert_eq!(maybe_frame(&mut scenes, now(&lists[3])).map(|f| f.serial), None, "nothing changed: no frame");
    }

    /// T24, guard: with no `Pace` (a daemon before T24) a screen keeps to
    /// the old rule, one frame not shown; so too after a new daemon
    /// connects, whatever the one before said.
    #[test]
    fn no_pace_one_frame() {
        let lists = growing();
        let mut paced_then_new = Scenes::default();
        paced_then_new.pace(3);
        paced_then_new.new_daemon();
        for (what, mut scenes) in [("no Pace", Scenes::default()), ("a new daemon after Pace{3}", paced_then_new)] {
            let first = maybe_frame(&mut scenes, now(&lists[0])).unwrap_or_else(|| panic!("{what}: the first frame goes"));
            assert!(!scenes.ready("a"), "{what}: one frame not shown, no more");
            assert_eq!(maybe_frame(&mut scenes, now(&lists[1])).map(|f| f.serial), None, "{what}: the second waits for the first's Shown");
            assert_eq!(shown(&mut scenes, first.serial), Some("a".into()), "{what}");
            assert_eq!(maybe_frame(&mut scenes, now(&lists[1])).map(|f| f.serial), Some(2), "{what}: the second goes once the first is shown");
        }
    }

    /// T24. The pace grows while a screen waits for `Shown`: the screen may
    /// go at once (`pace` names it, as `heard` does), not when the client
    /// shows the last frame a round trip later.
    #[test]
    fn a_pace_that_grows_lets_a_waiting_screen_go() {
        let mut scenes = Scenes::default();
        let lists = growing();
        maybe_frame(&mut scenes, now(&lists[0])).expect("the first frame goes");
        assert!(!scenes.ready("a"), "one frame, no pace yet");
        assert_eq!(scenes.pace(3), vec!["a".to_string()], "Pace{{3}}: the waiting screen may go now");
        assert!(scenes.ready("a"));
        assert_eq!(maybe_frame(&mut scenes, now(&lists[1])).map(|f| f.serial), Some(2), "the second frame goes before the first is shown");
    }

    /// T24. The pace falls below the frames in flight (the least RTT fell):
    /// no frame goes until the client has shown enough of them.
    #[test]
    fn a_pace_that_falls_holds_the_screen_until_shown() {
        let mut scenes = Scenes::default();
        let lists = growing();
        scenes.pace(3);
        for list in &lists[..3] {
            maybe_frame(&mut scenes, now(list)).expect("Pace{3}: three frames go");
        }
        assert!(scenes.pace(1).is_empty(), "Pace{{1}} with three in flight: no screen may go");
        assert!(!scenes.ready("a"));
        shown(&mut scenes, 2);
        assert!(!scenes.ready("a"), "Pace{{1}}: one frame still not shown");
        assert_eq!(maybe_frame(&mut scenes, now(&lists[3])).map(|f| f.serial), None, "one frame not shown under Pace{{1}}: none more");
        assert_eq!(shown(&mut scenes, 3), Some("a".into()), "all shown: the screen may go");
        assert_eq!(maybe_frame(&mut scenes, now(&lists[3])).map(|f| f.serial), Some(4));
    }

    /// T24, a daemon's mistake: `Pace{0}` would hold every screen for good
    /// (no screen ever has fewer than 0 frames not shown); it is taken as one.
    #[test]
    fn a_pace_of_none_is_one_frame() {
        let mut scenes = Scenes::default();
        let lists = growing();
        scenes.pace(0);
        let first = maybe_frame(&mut scenes, now(&lists[0])).expect("Pace{0}: the first frame goes all the same");
        assert_eq!(maybe_frame(&mut scenes, now(&lists[1])).map(|f| f.serial), None, "one frame not shown");
        shown(&mut scenes, first.serial);
        assert_eq!(maybe_frame(&mut scenes, now(&lists[1])).map(|f| f.serial), Some(2), "Pace{{0}}: the scene goes on frame by frame");
    }

    /// T24 (T6d with frames ahead). Under `Pace{3}` the client lost two
    /// frames, each the first to tell some news: the dock grew, then the
    /// pointer became a text cursor. On `Resync` the Mac drops every frame
    /// not shown with its news, so the whole frame tells the news of both;
    /// of what the frame it showed told, nothing.
    #[test]
    fn after_a_resync_the_news_of_every_lost_frame_is_told_again() {
        use nova_theme::Mode;
        let (t, all) = (theme(), prims());
        let mut scenes = Scenes::default();
        scenes.pace(3);
        let first = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        shown(&mut scenes, first.serial);
        let dock = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        assert_eq!(news(&dock), (None, Some(2.0), None, 0, None), "the first lost frame tells the dock");
        let text = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("text"), ..now(&all) });
        assert_eq!(news(&text), (None, None, None, 0, Some(Cursor::Named("text".into()))), "the second lost frame tells the cursor");

        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        let renewed = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("text"), ..now(&all) });
        assert_eq!((renewed.prims.front, renewed.prims.back), (0, 0), "whole");
        assert!(renewed.epoch > text.epoch, "of a new generation: the client drops what is still in flight");
        assert!(renewed.serial > text.serial, "numbered on");
        assert_eq!(
            news(&renewed),
            (None, Some(2.0), None, 0, Some(Cursor::Named("text".into()))),
            "(reveal, dock model's peak, look's mode, part models, cursor): the dock of the first lost frame and the cursor \
             of the second are told again, the theme change, look and toast the Mac showed are not"
        );
    }

    /// T24 (T6d with frames ahead). Of the frames in flight the client
    /// showed one (the dock grew) before it lost track; the two after it
    /// (the cursor, then a new toast) it lost. The dock is not told again,
    /// the cursor and the toast are: what counts is the last frame shown,
    /// not the one before the last sent.
    #[test]
    fn after_a_resync_the_news_of_a_frame_shown_meanwhile_is_not_told_again() {
        use nova_theme::Mode;
        let (t, all) = (theme(), prims());
        let mut scenes = Scenes::default();
        scenes.pace(3);
        let first = one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        shown(&mut scenes, first.serial);
        let dock = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("text"), ..now(&all) });
        shown(&mut scenes, dock.serial);
        let toast = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 2), cursor: pointer("text"), ..now(&all) });
        assert_eq!(news(&toast), (None, None, None, 1, None), "the last lost frame tells the toast");

        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        let renewed = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 2), cursor: pointer("text"), ..now(&all) });
        assert_eq!(
            news(&renewed),
            (None, None, None, 1, Some(Cursor::Named("text".into()))),
            "(reveal, dock model's peak, look's mode, part models, cursor): the cursor and the toast of the lost frames are \
             told again; the dock the Mac showed is not (its icon would hop again)"
        );
    }

    /// T24, the edge of it: frames went ahead and the client showed none of
    /// them, the first included: it has none of the parts, and the whole
    /// frame tells every one.
    #[test]
    fn after_a_resync_with_nothing_shown_every_part_is_told() {
        use nova_theme::Mode;
        let (t, all) = (theme(), prims());
        let mut scenes = Scenes::default();
        scenes.pace(3);
        one_frame(&mut scenes, Now { local: parts_now(&t, 1.5, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });

        assert_eq!(scenes.heard(ToServer::Resync { screen: "a".into() }), Some("a".into()));
        let renewed = one_frame(&mut scenes, Now { local: parts_now(&t, 2.0, Mode::Dark, 3, 1), cursor: pointer("default"), ..now(&all) });
        assert_eq!(
            news(&renewed),
            (Some(3), Some(2.0), Some(Mode::Dark), 1, Some(Cursor::Named("default".into()))),
            "(reveal, dock model's peak, look's mode, part models, cursor): nothing was shown, so all of it is told"
        );
    }

    #[test]
    fn a_bitmap_goes_once_by_hash() {
        let mut scenes = Scenes::default();
        let icon = Bitmap::new(2, 1, vec![9; 8]);
        let prims = [Prim::Bitmap { rect: RectF::new(0.0, 0.0, 2.0, 1.0), bitmap: icon.clone(), src: None }];
        let mut out = Vec::new();
        scenes.frame(now(&prims), &mut out);
        let blobs: Vec<_> = out.iter().filter_map(|m| if let ToDaemon::Blob { id, bytes } = m { Some((*id, bytes.len())) } else { None }).collect();
        assert_eq!(blobs, [(BlobId::of(&[9; 8]), 8)]);
        // The same pixels on another screen are not sent again.
        out.clear();
        scenes.frame(Now { screen: "b", ..now(&prims) }, &mut out);
        assert_eq!(out.iter().filter(|m| matches!(m, ToDaemon::Blob { .. })).count(), 0);
        assert_eq!(frames(&out).len(), 1);
        // A new daemon has none.
        scenes.new_daemon();
        out.clear();
        scenes.frame(now(&prims), &mut out);
        assert_eq!(out.iter().filter(|m| matches!(m, ToDaemon::Blob { .. })).count(), 1);
    }

    #[test]
    fn a_programs_cursor_picture_goes_once_by_hash_as_an_image() {
        let mut scenes = Scenes::default();
        let picture = Bitmap::new(2, 2, vec![7; 16]);
        let cursor = Pointer::Picture { bitmap: picture.clone(), hotspot: (2, 0), scale: 2.0 };
        let mut out = Vec::new();
        scenes.frame(Now { cursor: cursor.clone(), ..now(&[]) }, &mut out);
        let blob = BlobId::of(&[7; 16]);
        let blobs: Vec<_> = out.iter().filter_map(|m| if let ToDaemon::Blob { id, .. } = m { Some(*id) } else { None }).collect();
        assert_eq!(blobs, [blob]);
        let image = Cursor::Image { bitmap: BitmapRef { width: 2, height: 2, blob }, hotspot: (2, 0), scale: 2.0 };
        assert_eq!(frames(&out)[0].cursor, Some(image));
        // The same picture again: neither its pixels nor the cursor go.
        scenes.heard(ToServer::Shown { screen: "a".into(), serial: 1 });
        out.clear();
        scenes.frame(Now { cursor, ..now(&[plate(1)]) }, &mut out);
        assert_eq!(out.iter().filter(|m| matches!(m, ToDaemon::Blob { .. })).count(), 0);
        assert_eq!(frames(&out)[0].cursor, None);
    }

    /// The fonts the Mac's bundle carries are on this machine (the server
    /// has them; a CI runner may not, and says it skips).
    fn bundle_fonts_here() -> bool {
        let has = |family: &str| {
            let out = std::process::Command::new("fc-list").arg(format!(":family={family}")).arg("file").output();
            out.is_ok_and(|out| out.status.success() && !out.stdout.is_empty())
        };
        let here = has("Inter") && has("JetBrains Mono");
        if !here {
            eprintln!("skipped: this system has no Inter or JetBrains Mono");
        }
        here
    }

    fn line(pos: (f32, f32), text: &str) -> Prim {
        let style = nova_paint::TextStyle { size: 13.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        Prim::Text { pos, text: text.into(), style }
    }

    /// T49: in the shell's scene too, a line with a letter the Mac's
    /// bundle has no glyph for (an emoji) goes as a picture in its place,
    /// its pixels once by hash; a Cyrillic line stays text. The next frame
    /// with the same line has the same piece and sends no pixels again.
    #[test]
    fn emoji_line_goes_as_picture() {
        use nova_remote_protocol::scene::Lenient;
        if !bundle_fonts_here() {
            return;
        }
        let mut scenes = Scenes::default();
        let prims = [line((10.0, 20.0), "Готово 😀"), line((10.0, 40.0), "Привет")];
        let mut out = Vec::new();
        scenes.frame(now(&prims), &mut out);
        let blobs: Vec<_> = out.iter().filter_map(|m| if let ToDaemon::Blob { id, bytes } = m { Some((*id, bytes.clone())) } else { None }).collect();
        assert_eq!(blobs.len(), 1, "the emoji line's pixels go once, by hash");
        assert!(blobs[0].1.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "the picture has the line's glyphs");
        let frame = &frames(&out)[0];
        assert_eq!(frame.prims.middle.len(), 2, "one piece per prim: {:?}", frame.prims.middle);
        let Lenient::Known(Piece::Bitmap { rect, bitmap, src: None }) = &frame.prims.middle[0] else { panic!("the emoji line is a picture: {:?}", frame.prims.middle[0]) };
        assert_eq!(bitmap.blob, blobs[0].0, "the piece names the pixels sent");
        assert_eq!(blobs[0].1.len(), (bitmap.width * bitmap.height * 4) as usize, "its pixels are its size");
        assert_eq!((rect.x, rect.y), (10.0, 20.0), "in the line's place");
        assert!(rect.w > 13.0 && rect.h >= 13.0, "the line's size in points: {rect:?}");
        assert_eq!(frame.prims.middle[1], Lenient::Known(Piece::Prim(line((10.0, 40.0), "Привет"))), "the Cyrillic line stays text");

        scenes.heard(ToServer::Shown { screen: "a".into(), serial: 1 });
        out.clear();
        scenes.frame(now(&[line((10.0, 20.0), "Готово 😀"), line((10.0, 40.0), "Привет"), plate(1)]), &mut out);
        assert_eq!(out.iter().filter(|m| matches!(m, ToDaemon::Blob { .. })).count(), 0, "the same line's pixels are not sent again");
        let next = &frames(&out)[0];
        assert_eq!((next.prims.front, next.prims.middle.len()), (2, 1), "the picture's piece is the same as before");
    }

    // T51b(1): the client runs the halo's fade and the wallpaper's dissolve
    // itself from the event and the change it is told (`agent_pointer` goes
    // only to a client that draws the halo, `Wall::before`/`ago_ms` only to
    // one that dissolves). A frame that differs from the one sent only in
    // their time (`ago_ms`, `left_ms`) tells it nothing: none goes, else the
    // fade and the dissolve cost a frame per refresh.

    fn agent(pos: (f32, f32), event: u32, ago_ms: u32, left_ms: u32) -> AgentPointer {
        AgentPointer { pos, event, ago_ms, left_ms }
    }

    fn with_agent(prims: &[Prim], pointer: Option<AgentPointer>) -> Now<'_> {
        Now { agent_pointer: pointer, ..now(prims) }
    }

    #[test]
    fn t51b_halo_time_alone_sends_no_frame() {
        let mut scenes = Scenes::default();
        let one = [plate(1)];
        let first = maybe_frame(&mut scenes, with_agent(&one, Some(agent((10.0, 20.0), 2, 0, 1500)))).expect("the first frame");
        assert_eq!(first.agent_pointer, Some(agent((10.0, 20.0), 2, 0, 1500)));
        shown(&mut scenes, first.serial);
        // The halo holds and fades on the server: the same event, its time on.
        for (ago, left) in [(16, 1484), (500, 1000), (1100, 400), (1400, 100)] {
            let sent = maybe_frame(&mut scenes, with_agent(&one, Some(agent((10.0, 20.0), 2, ago, left))));
            assert_eq!(sent, None, "{ago} ms after the event, only its time changed: no frame");
        }
        // The pointer moved: a frame, with the time as it is now.
        let moved = maybe_frame(&mut scenes, with_agent(&one, Some(agent((30.0, 20.0), 2, 1420, 80)))).expect("the pointer moved: a frame");
        assert_eq!(moved.agent_pointer, Some(agent((30.0, 20.0), 2, 1420, 80)), "the time as it is now, not as first sent");
        shown(&mut scenes, moved.serial);
        // A new event (a gesture again): a frame.
        let again = maybe_frame(&mut scenes, with_agent(&one, Some(agent((30.0, 20.0), 3, 0, u32::MAX)))).expect("a new event: a frame");
        assert_eq!(again.agent_pointer.map(|p| p.event), Some(3));
        shown(&mut scenes, again.serial);
        // Gone: a frame without it.
        let gone = maybe_frame(&mut scenes, with_agent(&one, None)).expect("the agent's pointer gone: a frame");
        assert_eq!(gone.agent_pointer, None);
    }

    #[test]
    fn t51b_a_whole_frame_tells_the_halos_time_as_it_is_now() {
        let mut scenes = Scenes::default();
        let one = [plate(1)];
        let first = maybe_frame(&mut scenes, with_agent(&one, Some(agent((10.0, 20.0), 2, 0, 1500)))).expect("the first frame");
        shown(&mut scenes, first.serial);
        assert_eq!(maybe_frame(&mut scenes, with_agent(&one, Some(agent((10.0, 20.0), 2, 300, 1200)))), None);
        // The client lost track: the whole frame tells where the halo is now.
        scenes.heard(ToServer::Resync { screen: "a".into() });
        let whole = maybe_frame(&mut scenes, with_agent(&one, Some(agent((10.0, 20.0), 2, 320, 1180)))).expect("whole after the resync");
        assert_eq!(whole.agent_pointer, Some(agent((10.0, 20.0), 2, 320, 1180)));
    }

    fn look(base: u32) -> nova_paint::WallpaperLook {
        let base = nova_theme::Color::hex(base);
        nova_paint::WallpaperLook::new(nova_theme::WallStyle::Satin, base, &[base; 3], true)
    }

    /// The wallpaper `look`, `ago_ms` (motion time) into its change
    /// `change` from `before`.
    fn changing(look: nova_paint::WallpaperLook, change: u64, before: Option<nova_paint::WallpaperLook>, ago_ms: u32) -> Wall {
        Wall { look, phase: 0.5, dust: false, time: 0.0, runs: Default::default(), change, before, ago_ms }
    }

    fn with_wall(prims: &[Prim], wall: Wall) -> Now<'_> {
        Now { wall: Some(wall), ..now(prims) }
    }

    #[test]
    fn t51b_dissolve_time_alone_sends_no_frame() {
        let mut scenes = Scenes::default();
        let one = [plate(1)];
        let (a, b, c) = (look(0x101020), look(0x204030), look(0x302010));
        let first = maybe_frame(&mut scenes, with_wall(&one, changing(b, 1, Some(a), 0))).expect("the first frame");
        shown(&mut scenes, first.serial);
        for ago in [16, 100, 225, 449] {
            let sent = maybe_frame(&mut scenes, with_wall(&one, changing(b, 1, Some(a), ago)));
            assert_eq!(sent, None, "{ago} ms into the same change, only its time changed: no frame");
        }
        // A new change: a frame, with its time.
        let next = maybe_frame(&mut scenes, with_wall(&one, changing(c, 2, Some(b), 20))).expect("a new change: a frame");
        assert_eq!(next.wall, Some(changing(c, 2, Some(b), 20)));
        shown(&mut scenes, next.serial);
        // The same change, its look before it otherwise (flattened anew): a frame.
        let other = maybe_frame(&mut scenes, with_wall(&one, changing(c, 2, Some(a), 40))).expect("another look before it: a frame");
        assert_eq!(other.wall.and_then(|w| w.before), Some(a));
        shown(&mut scenes, other.serial);
        // The drift moved (a wallpaper the server runs): a frame, as before.
        let drift = maybe_frame(&mut scenes, with_wall(&one, Wall { phase: 0.75, ..changing(c, 2, Some(a), 60) }));
        assert!(drift.is_some(), "anything but the change's time still sends a frame");
    }

    // ---- T58: other programs' layer surfaces (Monitoring's widgets) ----

    fn layer(slot: nova_paint::LayerSlot, surface: u64, x: f32) -> LayerPlace {
        LayerPlace { slot, surface: nova_remote_protocol::surface::SurfaceId(surface), rect: RectF::new(x, 10.0, 60.0, 40.0) }
    }

    /// `prims` with `layers`, for a client that asks for layers or not.
    fn with_layers(prims: &[Prim], layers: Vec<LayerPlace>, asks: bool) -> Now<'_> {
        use nova_remote_protocol::scene::local::Draws;
        let draws = Draws { layers: asks, ..Draws::default() };
        Now { layers, local: LocalNow { draws, ..LocalNow::default() }, ..now(prims) }
    }

    /// Acceptance T58: for a client with `Draws.layers` the frame carries
    /// where each layer surface goes (`Frame.layers`), in the order
    /// gathered (each slot's bottom first); a layer that moved, came or
    /// went is a reason for a frame of its own, and nothing that did not
    /// change is.
    #[test]
    fn layers_in_frame() {
        use nova_paint::LayerSlot::{Below, Top};
        let mut scenes = Scenes::default();
        let prims = [Prim::Layers(Below), plate(1), Prim::Layers(Top)];
        let first_layers = vec![layer(Below, 1 << 62, 0.0), layer(Below, (1 << 62) + 1, 200.0), layer(Top, (1 << 62) + 2, 0.0)];
        let first = maybe_frame(&mut scenes, with_layers(&prims, first_layers.clone(), true)).expect("the first frame");
        assert_eq!(first.layers, first_layers, "the frame says where the widgets and the panel go, bottom first, as gathered");
        shown(&mut scenes, first.serial);

        let same = maybe_frame(&mut scenes, with_layers(&prims, first_layers.clone(), true));
        assert_eq!(same, None, "nothing changed, the layers neither: no frame");

        // The widgets moved and nothing else did: a frame, with the new place.
        let mut moved = first_layers.clone();
        moved[0].rect.x = 40.0;
        let next = maybe_frame(&mut scenes, with_layers(&prims, moved.clone(), true)).expect("a layer moved: a frame");
        assert_eq!(next.layers, moved, "where it is now");
        shown(&mut scenes, next.serial);

        // The panel closed: a frame without it.
        let gone = moved[..2].to_vec();
        let without = maybe_frame(&mut scenes, with_layers(&prims, gone.clone(), true)).expect("a layer went: a frame");
        assert_eq!(without.layers, gone, "the panel is no longer placed");
        shown(&mut scenes, without.serial);

        // The client lost track: the whole frame says the layers again.
        scenes.heard(ToServer::Resync { screen: "a".into() });
        let whole = maybe_frame(&mut scenes, with_layers(&prims, gone.clone(), true)).expect("a whole frame after the resync");
        assert_eq!(whole.layers, gone, "a whole frame has every layer place");
    }

    /// A client that does not draw layers (`Draws.layers` false, an older
    /// Mac) is told no layer places, and a layer that moves sends it no frame.
    #[test]
    fn t58_a_client_without_layers_is_told_none() {
        use nova_paint::LayerSlot::Below;
        let mut scenes = Scenes::default();
        let prims = [Prim::Layers(Below), plate(1)];
        let first = maybe_frame(&mut scenes, with_layers(&prims, vec![layer(Below, 1 << 62, 0.0)], false)).expect("the first frame");
        assert!(first.layers.is_empty(), "no layer places for a client that does not ask for them: {:?}", first.layers);
        shown(&mut scenes, first.serial);
        let moved = maybe_frame(&mut scenes, with_layers(&prims, vec![layer(Below, 1 << 62, 80.0)], false));
        assert_eq!(moved, None, "a layer it is not told of moved: no frame");
    }
}
