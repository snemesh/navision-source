// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Turning to another section: the page left (its title with it) fades out
//! in [`turn::OUT`], and the new one fades in over [`IN`] rising
//! [`turn::RISE`] px from the side its row is on in the sidebar: from below
//! for a row further down, from above for one higher up. With less motion
//! the two only cross-dissolve. It moves on the window's frames and asks
//! for them only while it runs ([`Turn::moving`]). The frame itself is the
//! shell's [`turn::at`], which the Mac draws a turn from too: when the
//! viewer takes `Hint::Turn` ([`Turn::hinted`]), the page is drawn at rest
//! and the turn put as that hint, frame by frame until it is over.

use nova_anim::RectF;
use nova_ipc::SectionId;
use nova_paint::hint::{self, Hint};
use nova_paint::Prim;
use nova_shell_ui::settings::turn::{self, IN};
use nova_shell_ui::settings::{sidebar_row, ASSISTANT_SIDEBAR, CARD, SIDEBAR};
use std::ops::Range;
use std::time::Instant;
#[cfg(test)]
use {nova_shell_ui::settings::turn::RISE, std::time::Duration};

/// What a turn draws over: the page left, laid out as it was last drawn.
struct Leaving {
    prims: Vec<Prim>,
    since: Instant,
    /// The new page comes from below (+1), above (−1), or in place (0).
    side: f32,
}

/// The page drawn last, and the turn running.
#[derive(Default)]
pub struct Turn {
    /// The section and the prims of its page as last drawn.
    last: Option<(SectionId, Vec<Prim>)>,
    leaving: Option<Leaving>,
    /// The turns begun so far: each one's event in its hint.
    turns: u32,
    /// The client takes `Hint::Turn` and turns the page itself: the page is
    /// drawn at rest and the turn put as a hint.
    pub hinted: bool,
    /// The Помощник's own window: its rows are [`ASSISTANT_SIDEBAR`]'s.
    pub assistant: bool,
}

impl Turn {
    /// `drawn` (the prims of a frame showing `section`, its title and page
    /// at `page`, `area` the window right of the sidebar) as it is drawn at
    /// `now`: the page left and the new one over it while a turn runs. A
    /// frame showing another section than the last starts a turn.
    pub fn frame(&mut self, section: SectionId, drawn: &[Prim], page: Range<usize>, area: RectF, now: Instant, motion: bool) -> Vec<Prim> {
        let shown = drawn[page.clone()].to_vec();
        match self.last.take() {
            Some((was, prims)) if was != section => {
                let side = if motion { (place(section, self.assistant) as f32 - place(was, self.assistant) as f32).signum() } else { 0.0 };
                self.leaving = Some(Leaving { prims: turn::renamed(prims), since: now, side });
                self.turns = self.turns.wrapping_add(1);
            }
            _ => {}
        }
        self.last = Some((section, shown));
        let Some(l) = &self.leaving else { return drawn.to_vec() };
        let ago = nova_anim::clock::span(now.saturating_duration_since(l.since));
        if ago >= IN {
            self.leaving = None;
            return drawn.to_vec();
        }
        if self.hinted {
            let page = (page.start as u32, page.end as u32);
            let ago_ms = ago.as_millis() as u32;
            hint::put(Hint::Turn { event: self.turns, ago_ms, page, area, side: l.side, leaving: l.prims.clone() });
            return drawn.to_vec();
        }
        turn::at(ago.as_secs_f32(), &l.prims, drawn, page, area, l.side)
    }

    /// A turn runs here: frames come until it is over. Not when the client
    /// turns the page itself ([`Turn::hinted`]).
    pub fn moving(&self) -> bool {
        self.leaving.is_some() && !self.hinted
    }

    /// When the turn the client runs ([`Turn::hinted`]) is over: the frame
    /// then puts no hint, so the daemon drops the last `Turn` put.
    pub fn redraw_at(&self) -> Option<Instant> {
        let l = self.leaving.as_ref().filter(|_| self.hinted)?;
        Some(l.since + nova_anim::clock::stretch(IN))
    }
}

/// Where `section`'s row is in the window's sidebar, top first: in
/// Settings the card, then the groups' rows; in the Помощник's window
/// (`assistant`) its own rows, where «Голос» is the last and not, as in
/// Settings, among the first.
fn place(section: SectionId, assistant: bool) -> usize {
    let row = sidebar_row(section);
    let (card, groups) = if assistant { (None, ASSISTANT_SIDEBAR) } else { (Some(CARD), SIDEBAR) };
    card.into_iter().chain(groups.iter().flat_map(|g| g.rows.iter().copied())).position(|s| s == row).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::hint::Hint;
    use nova_paint::PlateStyle;
    use nova_theme::Color;

    const AREA: RectF = RectF { x: 200.0, y: 0.0, w: 600.0, h: 500.0 };

    fn plate(id: &str, y: f32) -> Prim {
        let c = Color::hex(0x336699);
        Prim::Plate { id: id.into(), rect: RectF::new(220.0, y, 100.0, 30.0), style: PlateStyle::fill(4.0, c, c) }
    }

    /// The sidebar's plate, then a page of one row at `y`.
    fn frame(y: f32) -> Vec<Prim> {
        vec![plate("side", 0.0), plate("row", y)]
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    fn row_y(prims: &[Prim], id: &str) -> Option<f32> {
        prims.iter().find_map(|p| match p {
            Prim::Plate { id: i, rect, .. } if i == id => Some(rect.y),
            _ => None,
        })
    }

    #[test]
    fn the_same_section_is_drawn_as_it_is() {
        let t0 = Instant::now();
        let mut turn = Turn::default();
        assert_eq!(turn.frame(SectionId::Wifi, &frame(100.0), 1..2, AREA, t0, true), frame(100.0));
        assert_eq!(turn.frame(SectionId::Wifi, &frame(120.0), 1..2, AREA, at(t0, 16), true), frame(120.0));
        assert!(!turn.moving(), "nothing to wake for");
    }

    #[test]
    fn a_row_further_down_brings_its_page_up_from_below_over_the_one_left() {
        let t0 = Instant::now();
        let mut turn = Turn::default();
        turn.frame(SectionId::Appearance, &frame(100.0), 1..2, AREA, t0, true);
        assert!(place(SectionId::Keyboard, false) > place(SectionId::Appearance, false));
        let drawn = turn.frame(SectionId::Keyboard, &frame(100.0), 1..2, AREA, at(t0, 16), true);
        assert!(turn.moving());
        assert_eq!(row_y(&drawn, "left-row"), Some(100.0), "the page left stays where it was");
        assert_eq!(row_y(&drawn, "row"), Some(100.0 + RISE), "the new one starts below its place");
        let mid = turn.frame(SectionId::Keyboard, &frame(100.0), 1..2, AREA, at(t0, 16 + 100), true);
        let y = row_y(&mid, "row").unwrap();
        assert!(y > 100.0 && y < 100.0 + RISE, "on its way up: {y}");
        let late = turn.frame(SectionId::Keyboard, &frame(100.0), 1..2, AREA, at(t0, 16 + 200), true);
        assert!(row_y(&late, "left-row").is_none(), "the page left is gone by then");
        let done = turn.frame(SectionId::Keyboard, &frame(100.0), 1..2, AREA, at(t0, 16 + 300), true);
        assert_eq!(done, frame(100.0), "then it is drawn as it is");
        assert!(!turn.moving());
    }

    #[test]
    fn a_row_higher_up_brings_its_page_from_above_and_less_motion_only_dissolves() {
        let t0 = Instant::now();
        let mut turn = Turn::default();
        turn.frame(SectionId::Keyboard, &frame(100.0), 1..2, AREA, t0, true);
        let drawn = turn.frame(SectionId::Appearance, &frame(100.0), 1..2, AREA, t0, true);
        assert_eq!(row_y(&drawn, "row"), Some(100.0 - RISE));
        let mut still = Turn::default();
        still.frame(SectionId::Keyboard, &frame(100.0), 1..2, AREA, t0, false);
        let drawn = still.frame(SectionId::Appearance, &frame(100.0), 1..2, AREA, t0, false);
        assert_eq!(row_y(&drawn, "row"), Some(100.0), "in place");
        assert!(drawn.contains(&Prim::Opacity(0.0)), "fading in from nothing: {drawn:?}");
    }

    /// The frames of a turn are those of `nova_shell_ui::settings::turn::at`
    /// (the Mac draws a turn from it), `t` seconds after the frame that
    /// started it, from the page left renamed, its side as the rows are.
    #[test]
    fn a_turn_draws_the_frames_of_the_shells_turn() {
        use nova_shell_ui::settings::turn;
        let cases = [(SectionId::Appearance, SectionId::Keyboard, true, 1.0), (SectionId::Keyboard, SectionId::Appearance, true, -1.0), (SectionId::Keyboard, SectionId::Appearance, false, 0.0)];
        for (was, now, motion, side) in cases {
            let t0 = Instant::now();
            let mut turn = Turn::default();
            turn.frame(was, &frame(80.0), 1..2, AREA, t0, motion);
            let start = at(t0, 16);
            let left = turn::renamed(vec![plate("row", 80.0)]);
            for ms in [0, 16, 70, 150, 299, 300, 400] {
                let drawn = turn.frame(now, &frame(100.0), 1..2, AREA, at(start, ms), motion);
                let t = Duration::from_millis(ms).as_secs_f32();
                assert_eq!(drawn, turn::at(t, &left, &frame(100.0), 1..2, AREA, side), "{was:?} → {now:?}, motion {motion}, {ms} ms");
            }
        }
    }

    // T39: remotely, with a client that takes `Hint::Turn`, the page is
    // drawn at rest and the turn goes to the Mac as a hint, which draws it
    // from the same `turn::at`.

    /// The sidebar's plate, a page of a row at `y` and a picture, and the
    /// title strip's plate after it.
    fn with_picture(y: f32) -> Vec<Prim> {
        let picture = nova_paint::Bitmap::new(2, 2, vec![255; 16]);
        vec![plate("side", 0.0), plate("row", y), Prim::Bitmap { rect: RectF::new(240.0, y + 40.0, 2.0, 2.0), bitmap: picture, src: None }, plate("strip", 0.0)]
    }

    /// `Turn::frame` while the frame's hints are recorded: what it drew and
    /// the hints it put.
    fn recorded(turn: &mut Turn, section: SectionId, drawn: &[Prim], page: Range<usize>, now: Instant, motion: bool) -> (Vec<Prim>, Vec<Hint>) {
        nova_paint::hint::record(|| turn.frame(section, drawn, page, AREA, now, motion))
    }

    /// The one `Hint::Turn` put, with its event.
    fn the_turn(hints: &[Hint]) -> (u32, Hint) {
        match hints {
            [hint @ Hint::Turn { event, .. }] => (*event, hint.clone()),
            other => panic!("one Hint::Turn is put: {other:?}"),
        }
    }

    fn hint(event: u32, ago_ms: u32, page: (u32, u32), side: f32, leaving: Vec<Prim>) -> Hint {
        Hint::Turn { event, ago_ms, page, area: AREA, side, leaving }
    }

    /// T39: the new page is drawn at rest, from the frame that starts the
    /// turn on, and `Turn{event, ago_ms, page, area, side, leaving}` is put
    /// with each frame of it: `leaving` the page left as it was last drawn
    /// at rest (renamed, as `turn::at` takes it; its pictures by the
    /// program's own bitmaps, which the daemon names), `ago_ms` how long
    /// since the turn began, `side` as the rows are. The program asks for
    /// no frames of its own for it. Once over, no hint; a new section is a
    /// new event, also in the middle of a turn.
    #[test]
    fn remote_draws_rest_and_hint() {
        let t0 = Instant::now();
        let mut turn = Turn { hinted: true, ..Turn::default() };
        let old = with_picture(80.0);
        let (drawn, hints) = recorded(&mut turn, SectionId::Appearance, &old, 1..3, t0, true);
        assert_eq!((drawn, hints), (old.clone(), vec![]), "the same section: as it is, nothing to hint");

        let new = frame(100.0);
        let start = at(t0, 16);
        let (drawn, hints) = recorded(&mut turn, SectionId::Keyboard, &new, 1..2, start, true);
        assert_eq!(drawn, new, "the new page at rest, not the turn's frame");
        let (first, put) = the_turn(&hints);
        assert_eq!(put, hint(first, 0, (1, 2), 1.0, turn::renamed(old[1..3].to_vec())), "the turn as it begins");
        assert!(!turn.moving(), "the Mac turns the page: the program asks for no frames of its own");

        let (drawn, hints) = recorded(&mut turn, SectionId::Keyboard, &new, 1..2, at(start, 125), true);
        assert_eq!(drawn, new, "at rest in its middle too");
        assert_eq!(hints, [hint(first, 125, (1, 2), 1.0, turn::renamed(old[1..3].to_vec()))], "the same event, 125 ms on");

        let (drawn, hints) = recorded(&mut turn, SectionId::Keyboard, &new, 1..2, at(start, 300), true);
        assert_eq!((drawn, hints), (new.clone(), vec![]), "over at IN: no hint");

        let side = (place(SectionId::Wifi, false) as f32 - place(SectionId::Keyboard, false) as f32).signum();
        let wifi = frame(120.0);
        let (drawn, hints) = recorded(&mut turn, SectionId::Wifi, &wifi, 1..2, at(start, 400), true);
        assert_eq!(drawn, wifi);
        let (second, put) = the_turn(&hints);
        assert_ne!(second, first, "another turn, another event");
        assert_eq!(put, hint(second, 0, (1, 2), side, turn::renamed(new[1..2].to_vec())));

        let (drawn, hints) = recorded(&mut turn, SectionId::Appearance, &old, 1..3, at(start, 450), false);
        assert_eq!(drawn, old, "a turn in the middle of one: at rest too");
        let (third, put) = the_turn(&hints);
        assert!(third != first && third != second, "a new event: {third} after {first}, {second}");
        assert_eq!(put, hint(third, 0, (1, 3), 0.0, turn::renamed(wifi[1..2].to_vec())), "from the page left as last drawn at rest; less motion: in place");
    }

    /// T39: remotely, with a client that does not take `Hint::Turn` (an
    /// older one, or one that took other kinds), the program turns the page
    /// itself, frame by frame as locally, and puts no hint of it.
    #[test]
    fn no_hint_kind_moves_itself() {
        let t0 = Instant::now();
        let mut turn = Turn { hinted: false, ..Turn::default() };
        recorded(&mut turn, SectionId::Appearance, &frame(80.0), 1..2, t0, true);
        let start = at(t0, 16);
        let left = turn::renamed(vec![plate("row", 80.0)]);
        for ms in [0, 70, 150, 299, 300] {
            let (drawn, hints) = recorded(&mut turn, SectionId::Keyboard, &frame(100.0), 1..2, at(start, ms), true);
            let t = Duration::from_millis(ms).as_secs_f32();
            assert_eq!(drawn, turn::at(t, &left, &frame(100.0), 1..2, AREA, 1.0), "{ms} ms: the turn's own frame");
            assert!(hints.iter().all(|h| !matches!(h, Hint::Turn { .. })), "{ms} ms: no Hint::Turn: {hints:?}");
            assert_eq!(turn.moving(), ms < 300, "{ms} ms: frames come while it turns");
        }
    }

    // T40b: when the Mac turns the page, the program draws one frame more
    // at the turn's end, without the hint: else the daemon keeps the last
    // `Turn` put and a Mac connecting later turns a page long gone again.

    /// T40b: remotely the turn asks for a frame at its end (begun + `IN`)
    /// from its first frame on, a new turn moves it, and the frame drawn
    /// then puts no hint and asks for none more.
    #[test]
    fn remote_asks_for_a_frame_at_the_end() {
        let t0 = Instant::now();
        let mut turn = Turn { hinted: true, ..Turn::default() };
        recorded(&mut turn, SectionId::Appearance, &frame(80.0), 1..2, t0, true);
        assert_eq!(turn.redraw_at(), None, "no turn: nothing to wake for");

        let start = at(t0, 16);
        recorded(&mut turn, SectionId::Keyboard, &frame(100.0), 1..2, start, true);
        assert!(!turn.moving(), "the Mac turns it: no frames of the program's own");
        assert_eq!(turn.redraw_at(), Some(start + IN), "one frame at the turn's end");
        recorded(&mut turn, SectionId::Keyboard, &frame(100.0), 1..2, at(start, 125), true);
        assert_eq!(turn.redraw_at(), Some(start + IN), "the same end in its middle");

        let again = at(start, 200);
        recorded(&mut turn, SectionId::Wifi, &frame(120.0), 1..2, again, true);
        assert_eq!(turn.redraw_at(), Some(again + IN), "a new turn: its own end");

        let end = turn.redraw_at().expect("an end to wake for");
        let (_, hints) = recorded(&mut turn, SectionId::Wifi, &frame(120.0), 1..2, end, true);
        assert!(hints.iter().all(|h| !matches!(h, Hint::Turn { .. })), "the frame at the end puts no Turn: {hints:?}");
        assert_eq!(turn.redraw_at(), None, "and asks for no more");
    }

    /// T40b: a turn the program draws itself asks for its frames by
    /// [`Turn::moving`], not by a time.
    #[test]
    fn a_turn_drawn_here_asks_for_no_time() {
        let t0 = Instant::now();
        let mut turn = Turn::default();
        turn.frame(SectionId::Appearance, &frame(80.0), 1..2, AREA, t0, true);
        turn.frame(SectionId::Keyboard, &frame(100.0), 1..2, AREA, at(t0, 16), true);
        assert!(turn.moving());
        assert_eq!(turn.redraw_at(), None);
    }

    /// In the Помощник's window «Голос» is the last row, under «Охрана»: its page rises from below, though in
    /// Settings' sidebar the same section is among the first (#2672).
    #[test]
    fn in_the_assistant_window_speech_comes_from_below() {
        let t0 = Instant::now();
        let mut turn = Turn { assistant: true, ..Turn::default() };
        turn.frame(SectionId::Security, &frame(100.0), 1..2, AREA, t0, true);
        let drawn = turn.frame(SectionId::Speech, &frame(100.0), 1..2, AREA, at(t0, 16), true);
        assert_eq!(row_y(&drawn, "row"), Some(100.0 + RISE), "the new page starts below its place");
        let mut turn = Turn::default();
        turn.frame(SectionId::Keyboard, &frame(100.0), 1..2, AREA, t0, true);
        let drawn = turn.frame(SectionId::Speech, &frame(100.0), 1..2, AREA, at(t0, 16), true);
        assert_eq!(row_y(&drawn, "row"), Some(100.0 - RISE), "in Settings it is above Клавиатура, as before");
    }
}
