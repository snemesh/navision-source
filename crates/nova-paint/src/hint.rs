// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Hints: what an app's frame says about how its parts move, so that the
//! client of Remote Navision moves them on its own clock (a button's
//! press, a segment's plate, a list's scroll, a Settings page turning,
//! the launcher's wave) instead of waiting for the server's next frames
//! (`docs/REMOTE.md`).
//!
//! The recording — a switch of this thread, off unless
//! [`record`] runs: `nova-app`'s scene turns it on for the app's `draw`
//! and takes what was put ([`put`]); [`crate::Glass::prims`] puts a
//! [`Hint::Press`] for a glass made pressable ([`crate::Glass::pressed`]).

use crate::{Bitmap, Glass, Icon, Prim};
use nova_anim::RectF;
use nova_theme::Color;
use std::cell::{Cell, RefCell};

/// The kinds of hints, in the order of their bits in the client's
/// `Draws.hints` (bit `1 << n` for the `n`-th).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HintKind {
    Press,
    Segment,
    Scroll,
    Turn,
    Wave,
}

impl HintKind {
    /// Every kind, in the order of their bits.
    pub const ALL: &'static [HintKind] = &[HintKind::Press, HintKind::Segment, HintKind::Scroll, HintKind::Turn, HintKind::Wave];
}

/// The axis a list scrolls along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Axis {
    Vertical,
    Horizontal,
}

/// One hint of an app's frame. `L` is what [`Hint::Turn`] holds of the
/// page left: the program's prims, or on the wire the pieces of a frame's
/// body, a picture by the hash of its pixels (`nova_remote_protocol`'s
/// `surface::Hint`).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Hint<L = Vec<Prim>> {
    /// A glass button the client may press itself.
    Press { id: String, rect: RectF, glass: Glass },
    /// A row of segments whose plate the client slides itself.
    Segment { id: String, glass: Glass, rects: Vec<RectF>, chosen: u16 },
    /// A list the client scrolls itself: the prims `range` of the frame
    /// are its content, seen through `view`, laid out at offset `laid`.
    Scroll { key: String, axis: Axis, range: (u32, u32), view: RectF, laid: f32, max: f32, serial: u32, stiff: bool },
    /// A Settings page turning: the new page is `page` of the frame's
    /// prims, `leaving` what the old one was.
    Turn { event: u32, ago_ms: u32, page: (u32, u32), area: RectF, side: f32, leaving: L },
    /// The launcher's icons coming in as a wave.
    Wave { event: u32, ago_ms: u32, cells: Vec<WaveCell> },
}

impl<L> Hint<L> {
    /// Its kind.
    pub fn kind(&self) -> HintKind {
        match self {
            Hint::Press { .. } => HintKind::Press,
            Hint::Segment { .. } => HintKind::Segment,
            Hint::Scroll { .. } => HintKind::Scroll,
            Hint::Turn { .. } => HintKind::Turn,
            Hint::Wave { .. } => HintKind::Wave,
        }
    }

    /// The same hint with the page left of a [`Hint::Turn`] made by `f`.
    pub fn map_leaving<M>(self, f: impl FnOnce(L) -> M) -> Hint<M> {
        match self {
            Hint::Press { id, rect, glass } => Hint::Press { id, rect, glass },
            Hint::Segment { id, glass, rects, chosen } => Hint::Segment { id, glass, rects, chosen },
            Hint::Scroll { key, axis, range, view, laid, max, serial, stiff } => Hint::Scroll { key, axis, range, view, laid, max, serial, stiff },
            Hint::Turn { event, ago_ms, page, area, side, leaving } => Hint::Turn { event, ago_ms, page, area, side, leaving: f(leaving) },
            Hint::Wave { event, ago_ms, cells } => Hint::Wave { event, ago_ms, cells },
        }
    }
}

/// One cell of the launcher's wave.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WaveCell {
    /// Its prims in the frame, from the first of its icon to its name.
    pub range: (u32, u32),
    pub row: u16,
    pub col: u16,
    /// Its icon at rest.
    pub rect: RectF,
    /// Its tile's id (`apps-{i}`), as the launcher names it.
    pub id: String,
    pub face: Face,
}

/// What a launcher cell shows, as `nova_shell_ui::launcher::Face` has it.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Face {
    /// A picture of `width`×`height` by its `blob`, as a frame names it:
    /// the program by its own number of the bitmap ([`Face::picture`]),
    /// the daemon by the hash of its pixels.
    Picture { blob: [u8; 32], width: u32, height: u32 },
    /// One of NovaOS's own apps: its glyph on its disc.
    Own { icon: Icon, fill: [Color; 2], fg: Color },
    /// The first letter of its name on a tile.
    Letter { letter: String, fill: [Color; 2] },
}

impl Face {
    /// `bitmap` as the program names it: its own number ([`Bitmap::id`])
    /// in the first 8 bytes, little-endian, the rest zeros (`nova-app`'s
    /// `blob_of`).
    pub fn picture(bitmap: &Bitmap) -> Self {
        let mut blob = [0; 32];
        blob[..8].copy_from_slice(&bitmap.id().to_le_bytes());
        Face::Picture { blob, width: bitmap.width, height: bitmap.height }
    }
}

thread_local! {
    /// The hints put since [`record`] began; `None` while it is off.
    static RECORDING: RefCell<Option<Vec<Hint>>> = const { RefCell::new(None) };
    /// The kinds taken for the recording on now, a bit each ([`HintKind::ALL`]).
    static ACCEPTED: Cell<u32> = const { Cell::new(0) };
    /// The segmented controls whose plate is awaited, by the rect it rests
    /// at: their segments and choice ([`await_segment`]).
    static AWAITED: RefCell<Vec<(RectF, Vec<RectF>, u16)>> = const { RefCell::new(Vec::new()) };
}

/// Runs `draw` with the recording of this thread on, and gives back what
/// it returned and the hints put meanwhile, in the order they were put.
/// Off again after it.
pub fn record<R>(draw: impl FnOnce() -> R) -> (R, Vec<Hint>) {
    RECORDING.with_borrow_mut(|hints| *hints = Some(Vec::new()));
    AWAITED.with_borrow_mut(Vec::clear);
    let drawn = draw();
    AWAITED.with_borrow_mut(Vec::clear);
    (drawn, RECORDING.with_borrow_mut(Option::take).unwrap_or_default())
}

/// [`record`] for a window whose viewer took the hints of `kinds` (bit
/// `1 << n` for the `n`-th of [`HintKind::ALL`]): meanwhile [`accepted`]
/// says which.
pub fn record_taking<R>(kinds: u32, draw: impl FnOnce() -> R) -> (R, Vec<Hint>) {
    ACCEPTED.set(kinds);
    let recorded = record(draw);
    ACCEPTED.set(0);
    recorded
}

/// The recording of this thread is on: [`put`] keeps what it gets.
pub fn recording() -> bool {
    RECORDING.with_borrow(Option::is_some)
}

/// The daemon took hints of `kind` for the window drawing on this thread
/// now: the app draws that motion at rest and puts its hint, the client
/// moves it. `false` outside a recording and for a kind not taken: the app
/// moves it itself, as locally. `nova-app`'s scene sets it from the kinds
/// `Welcome` took, for the length of the app's `draw` ([`record_taking`]).
pub fn accepted(kind: HintKind) -> bool {
    let bit = HintKind::ALL.iter().position(|k| *k == kind).map_or(0, |n| 1 << n);
    recording() && ACCEPTED.get() & bit != 0
}

/// Puts `hint` into the recording of this thread; nothing while it is off.
pub fn put(hint: Hint) {
    RECORDING.with_borrow_mut(|hints| {
        if let Some(hints) = hints {
            hints.push(hint);
        }
    });
}

/// A segmented control, its segments laid out at `rects`, `chosen` chosen,
/// has its plate drawn at rest at `rect` next: the glass drawn there puts
/// its [`Hint::Segment`] ([`segment_at`]). Nothing while the recording is
/// off.
pub fn await_segment(rect: RectF, rects: &[RectF], chosen: u16) {
    if recording() {
        AWAITED.with_borrow_mut(|awaited| awaited.push((rect, rects.to_vec(), chosen)));
    }
}

/// A glass drawn at `rect` as `id`: when a control's plate is awaited
/// there, the glass is it and puts the control's [`Hint::Segment`].
pub(crate) fn segment_at(id: &str, rect: RectF, glass: Glass) {
    let found = AWAITED.with_borrow_mut(|awaited| {
        let i = awaited.iter().position(|(at, ..)| *at == rect)?;
        Some(awaited.remove(i))
    });
    let Some((_, rects, chosen)) = found else { return };
    put(Hint::Segment { id: id.to_owned(), glass, rects, chosen });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ground, Press, Tint};

    fn glass() -> Glass {
        Glass::button(32.0, Tint::Clear, &Ground::designed(false, Color::rgba(0.0, 0.0, 0.0, 0.3), Color::rgba(0.0, 0.0, 0.0, 0.12), Color::WHITE))
    }

    fn one_of_each() -> Vec<Hint> {
        let r = RectF::new(10.0, 20.0, 80.0, 32.0);
        vec![
            Hint::Press { id: "save".into(), rect: r, glass: glass() },
            Hint::Segment { id: "mode".into(), glass: glass(), rects: vec![r, RectF::new(90.0, 20.0, 80.0, 32.0)], chosen: 1 },
            Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (3, 40), view: r, laid: 120.0, max: 900.0, serial: 7, stiff: false },
            Hint::Turn { event: 2, ago_ms: 16, page: (5, 30), area: r, side: 1.0, leaving: vec![] },
            Hint::Wave { event: 1, ago_ms: 0, cells: vec![WaveCell { range: (0, 4), row: 0, col: 2, rect: r, id: "apps-2".into(), face: Face::Letter { letter: "Ф".into(), fill: [Color::WHITE; 2] } }] },
        ]
    }

    #[test]
    fn hint_kinds_are_five_in_the_order_of_their_bits() {
        assert_eq!(HintKind::ALL, [HintKind::Press, HintKind::Segment, HintKind::Scroll, HintKind::Turn, HintKind::Wave]);
    }

    #[test]
    fn every_hint_says_its_kind() {
        let kinds: Vec<HintKind> = one_of_each().iter().map(Hint::kind).collect();
        assert_eq!(kinds, [HintKind::Press, HintKind::Segment, HintKind::Scroll, HintKind::Turn, HintKind::Wave]);
    }

    // T27: the recording of hints (`record`, `put`, `Glass::prims` of a
    // glass made pressable by `Glass::pressed`).

    const SAVE: RectF = RectF { x: 10.0, y: 20.0, w: 80.0, h: 32.0 };
    const OPEN: RectF = RectF { x: 100.0, y: 20.0, w: 80.0, h: 32.0 };

    /// A glass button as an app lays it out: pressable, at rest.
    fn button() -> Glass {
        glass().pressed(Press::REST)
    }

    fn presses(hints: &[Hint]) -> Vec<(String, RectF, Glass)> {
        hints.iter().filter_map(|h| if let Hint::Press { id, rect, glass } = h { Some((id.clone(), *rect, *glass)) } else { None }).collect()
    }

    /// Off unless `record` runs: a pressable glass drawn and a hint put
    /// outside it go nowhere, and a record after them starts empty.
    #[test]
    fn off_by_default() {
        assert!(!recording(), "the recording of a thread is off by default");
        assert_eq!(button().prims("save", SAVE).len(), 2, "a pressable glass draws as any glass");
        put(Hint::Press { id: "lost".into(), rect: SAVE, glass: button() });
        assert!(!recording(), "drawing does not turn it on");
        let ((), hints) = record(|| ());
        assert!(hints.is_empty(), "what was drawn and put before the record is not in it: {hints:?}");
    }

    /// `put` keeps a hint only while `record` runs, in the order they come;
    /// the recording is on inside it, off again after it, and `record`
    /// gives back what its closure returned.
    #[test]
    fn put_is_kept_only_while_recording() {
        let scroll = Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (3, 40), view: SAVE, laid: 120.0, max: 900.0, serial: 7, stiff: false };
        let turn = Hint::Turn { event: 2, ago_ms: 0, page: (5, 30), area: SAVE, side: 1.0, leaving: vec![] };
        let (n, hints) = record(|| {
            assert!(recording(), "on while the record runs");
            put(scroll.clone());
            put(turn.clone());
            7
        });
        assert_eq!(n, 7, "record gives back what the draw returned");
        assert_eq!(hints, [scroll.clone(), turn], "each hint put, in order");
        assert!(!recording(), "off again after the record");
        put(scroll);
        assert!(record(|| ()).1.is_empty(), "a put after the record went nowhere");
    }

    /// While recording, each glass made pressable puts `Press{id, rect,
    /// glass}` when it lays out its prims — `rect` the one asked for, not
    /// the grown frame; `glass` the one drawn — in the order drawn; a plain
    /// glass puts nothing; the prims are the same as without recording. A
    /// lens over content (`nova-shell-ui` chrome/buttons.rs: `pressed`, then
    /// `over_content`) and a hover keep it pressable.
    #[test]
    fn pressable_glass_records_press() {
        let held = glass().hovered().pressed(Press { depth: 1.0, light: 1.0, at: (0.3, 0.6) });
        let lens = button().over_content(Color::WHITE);
        let alone = (button().prims("save", SAVE), glass().prims("plain", OPEN), held.prims("open", OPEN), lens.prims("bar", SAVE));
        let (drawn, hints) = record(|| (button().prims("save", SAVE), glass().prims("plain", OPEN), held.prims("open", OPEN), lens.prims("bar", SAVE)));
        assert_eq!(drawn, alone, "the prims do not change while recording");
        assert_eq!(hints.len(), 3, "one hint per pressable glass, none for the plain one: {hints:?}");
        assert_eq!(
            presses(&hints),
            [("save".to_owned(), SAVE, button()), ("open".to_owned(), OPEN, held), ("bar".to_owned(), SAVE, lens)],
            "Press{{id, rect, glass}} of each, in the order drawn"
        );
    }

    /// A dead button is not pressed: `disabled` glass puts nothing, also
    /// when it was made pressable before it died, nor does a glass that
    /// was never made pressable (a segment's plate, a tile).
    #[test]
    fn disabled_glass_does_not() {
        let (_, hints) = record(|| {
            glass().disabled().prims("dead", SAVE);
            button().disabled().prims("died", SAVE);
            glass().prims("plain", SAVE);
            Glass::in_groove(24.0, Tint::Clear, &Ground::designed(false, Color::rgba(0.0, 0.0, 0.0, 0.3), Color::rgba(0.0, 0.0, 0.0, 0.12), Color::WHITE)).prims("seg", OPEN);
        });
        assert!(hints.is_empty(), "no Press for a dead or a plain glass: {hints:?}");
        let (_, alive) = record(|| button().prims("save", SAVE));
        assert_eq!(presses(&alive).len(), 1, "while a pressable one in the same place puts its Press");
    }

    /// T38: no kind is taken outside a recording, before it and after it:
    /// an app drawn locally moves everything itself.
    #[test]
    fn nothing_accepted_outside_a_recording() {
        assert!(HintKind::ALL.iter().all(|k| !accepted(*k)), "before any record");
        record(|| ());
        assert!(HintKind::ALL.iter().all(|k| !accepted(*k)), "after a record");
        let off = std::thread::spawn(|| HintKind::ALL.iter().any(|k| accepted(*k))).join().unwrap();
        assert!(!off, "nor on another thread");
    }

    /// The recording is this thread's: another thread drawing a pressable
    /// glass meanwhile puts nothing into it and does not see it on.
    #[test]
    fn recording_is_per_thread() {
        let (other, hints) = record(|| {
            assert!(recording());
            std::thread::spawn(|| {
                let on = recording();
                button().prims("elsewhere", OPEN);
                put(Hint::Press { id: "put-elsewhere".into(), rect: OPEN, glass: button() });
                on
            })
            .join()
            .unwrap()
        });
        assert!(!other, "another thread's recording stays off");
        assert!(hints.is_empty(), "what another thread drew is not in this record: {hints:?}");
        let (_, mine) = record(|| button().prims("here", SAVE));
        assert_eq!(presses(&mine), [("here".to_owned(), SAVE, button())], "this thread's own glass is");
    }
}
