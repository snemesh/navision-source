// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A list the client scrolls itself (`Hint::Scroll`). It lies on its
//! frame by the range of its content. The wheel and the fingers over its
//! view, with nothing on top of it there (the same walk as a press's), go
//! to the Mac's copy of the app's `nova_anim::Scroller` of its key: each
//! frame of the Mac it moves on, clamped to `[0, max]`, and the content of
//! its range is drawn `mac_offset + over − laid` further. The server hears
//! where it is (`ScrollAt`) at most every 50 ms while it moves, at once
//! when it rests and before a press; the app's frame laid out elsewhere
//! than the Mac told under its serial is the app's own move, and wins.

use super::{range, span, Motion, Skip};
use nova_anim::scroll::{ScrollSource as Source, Scroller};
use nova_anim::RectF;
use nova_paint::hint::{Axis, HintKind};
use nova_paint::Prim;
use nova_remote_protocol::input::ScrollSource;
use nova_remote_protocol::surface::Hint;
use std::time::Instant;

/// While a list moves the server hears of it at most this often, ms (an
/// input's pace, not motion).
const TELL_EVERY_MS: u128 = 50;
/// Below this the app laid the list out where the Mac told it.
const SAME: f32 = 1e-3;

/// Whether the content `range` lies in a list of `len` pieces.
pub(super) fn lies(content: (u32, u32), len: usize) -> Result<(), Skip> {
    range(HintKind::Scroll, content, len)
}

/// What the client tells the server of a list it scrolled: the app's
/// list `key` is at `offset` now, the client's `serial`-th scroll of it,
/// begun from the app's frame `frame` (`AppFrame.serial`). The window's
/// session puts it in an `Input::ScrollAt` of its window.
#[derive(Debug, Clone, PartialEq)]
pub struct At {
    pub key: String,
    pub offset: f32,
    pub serial: u32,
    pub frame: u64,
}

/// One list the Mac scrolls, by its key.
#[derive(Debug)]
struct List {
    key: String,
    axis: Axis,
    range: (u32, u32),
    view: RectF,
    max: f32,
    sc: Scroller,
    /// Where the Mac has it, clamped.
    offset: f32,
    /// Where the app laid out its last frame.
    laid: f32,
    /// What the server was told last, under which serial and when.
    told: f32,
    serial: u32,
    told_at: Option<Instant>,
    /// What was told under each serial the app may not have taken yet.
    sent: Vec<(u32, f32)>,
    /// How much further than laid out the last frame drew it.
    drawn: f32,
    /// The fingers are on it.
    held: bool,
}

impl List {
    fn new(key: &str, laid: f32, serial: u32, stiff: bool) -> Self {
        Self {
            key: key.to_owned(),
            axis: Axis::Vertical,
            range: (0, 0),
            view: RectF::new(0.0, 0.0, 0.0, 0.0),
            max: 0.0,
            sc: if stiff { Scroller::stiff() } else { Scroller::default() },
            offset: laid,
            laid,
            told: laid,
            serial,
            told_at: None,
            sent: Vec::new(),
            drawn: 0.0,
            held: false,
        }
    }

    /// The app's frame laid the list out at `laid`, the client's last
    /// scroll it took `serial`: where the Mac told under that serial (or,
    /// none told, where the last frame had it) it stays where the Mac has
    /// it; elsewhere the app moved it itself and wins.
    fn reconcile(&mut self, laid: f32, serial: u32) {
        let expected = self.sent.iter().find(|(s, _)| *s == serial).map_or(self.laid, |(_, o)| *o);
        self.sent.retain(|(s, _)| *s >= serial);
        self.serial = self.serial.max(serial);
        self.laid = laid;
        if (laid - expected).abs() > SAME {
            self.sc.halt();
            (self.offset, self.told) = (laid, laid);
            self.sent.clear();
        }
    }

    /// The length of the view along the axis, and of `size`.
    fn along(&self, (w, h): (f32, f32)) -> f32 {
        match self.axis {
            Axis::Vertical => h,
            Axis::Horizontal => w,
        }
    }

    /// Where a prim of the list is drawn now from where the app laid it.
    fn by(&self) -> (f32, f32) {
        match self.axis {
            Axis::Vertical => (0.0, -self.drawn),
            Axis::Horizontal => (-self.drawn, 0.0),
        }
    }
}

/// The lists of one window scrolled on the Mac's clock.
#[derive(Debug, Default)]
pub(super) struct Clock {
    lists: Vec<List>,
    /// The app's frame bound last, things moving or not, the window's size.
    frame: u64,
    pub(super) moves: bool,
    size: (f32, f32),
    /// The fingers' gesture under way: the list it began over (none: the
    /// server's).
    gesture: Option<Option<String>>,
    /// A press came: what moved is told at once.
    urgent: bool,
    /// The events' clock in ms counts from this.
    epoch: Option<Instant>,
    past_reach: u64,
}

impl Clock {
    /// The frame `laid` hints lie on: a list of a new key starts where the
    /// app laid it, one no hint names any more goes.
    fn lay(&mut self, laid: &[Hint]) {
        let mut lists = Vec::new();
        for hint in laid {
            let Hint::Scroll { key, axis, range, view, laid, max, serial, stiff } = hint else { continue };
            let mut list = match self.lists.iter().position(|l| l.key == *key) {
                Some(i) => {
                    let mut list = self.lists.swap_remove(i);
                    list.reconcile(*laid, *serial);
                    list
                }
                None => List::new(key, *laid, *serial, *stiff),
            };
            (list.axis, list.range, list.view, list.max) = (*axis, *range, *view, *max);
            lists.push(list);
        }
        self.lists = lists;
        if self.gesture.as_ref().is_some_and(|g| g.as_ref().is_some_and(|k| !self.lists.iter().any(|l| l.key == *k))) {
            self.gesture = Some(None);
        }
    }

    /// The events' time in ms (never 0: an event without a time).
    fn ms(&mut self, now: Instant) -> u32 {
        let epoch = *self.epoch.get_or_insert(now);
        (now.saturating_duration_since(epoch).as_millis() as u32).wrapping_add(1).max(1)
    }

    /// How far the prims at position `at` of the frame's list are drawn
    /// from where the app laid them.
    pub(super) fn by(&self, at: u32) -> (f32, f32) {
        self.lists.iter().rev().find(|l| (l.range.0..l.range.1).contains(&at)).map_or((0.0, 0.0), List::by)
    }

    /// The list whose view is at `pos`, `top` the position in the frame's
    /// list of what takes the pointer there: none when that is on top of
    /// the list (a popover over it).
    pub(super) fn under(&self, pos: (f32, f32), top: Option<u32>) -> Option<usize> {
        self.lists.iter().rposition(|l| inside(l.view, pos) && top.is_none_or(|at| at < l.range.1))
    }

    /// The wheel or the fingers moved by `by` at `pos`, `top` the position
    /// in the frame's list of what takes the pointer there: the list's
    /// (true) or the server's. The fingers stay with the list they began
    /// over to their lift.
    pub(super) fn wheel(&mut self, pos: (f32, f32), by: (f32, f32), source: ScrollSource, stop: bool, top: Option<u32>, now: Instant) -> bool {
        let under = self.under(pos, top);
        let at = if source == ScrollSource::Finger {
            let held = match &self.gesture {
                Some(held) => held.clone(),
                None => under.map(|i| self.lists[i].key.clone()),
            };
            let at = held.as_ref().and_then(|k| self.lists.iter().position(|l| l.key == *k));
            self.gesture = (!stop).then_some(held);
            at
        } else {
            under
        };
        let Some(i) = at else { return false };
        let time = self.ms(now);
        let list = &mut self.lists[i];
        let d = match list.axis {
            Axis::Vertical => by.1,
            Axis::Horizontal => by.0,
        };
        let source = match source {
            ScrollSource::Wheel => Source::Wheel,
            ScrollSource::Finger => Source::Finger,
            ScrollSource::Continuous => Source::Continuous,
        };
        list.sc.scroll(d, source, time, stop);
        list.held = source == Source::Finger && !stop;
        true
    }

    /// A press came: what moved is told at once.
    pub(super) fn press(&mut self) {
        self.urgent = true;
    }

    /// The frame at `now`: each list moves on, clamped, its content drawn
    /// where the Mac has it.
    pub(super) fn frame(&mut self, prims: &mut [(u32, Prim)], now: Instant) {
        let mut past = false;
        for list in &mut self.lists {
            let want = list.sc.advance(now, self.moves, list.along((list.view.w, list.view.h)), list.offset);
            let at = want.clamp(0.0, list.max.max(0.0));
            list.sc.laid(at);
            list.offset = at;
            list.drawn = at + list.sc.over() - list.laid;
            past |= list.drawn.abs() > list.along(self.size);
            if list.drawn != 0.0 {
                let by = -list.drawn;
                let span = span(prims, list.range);
                for (_, p) in &mut prims[span] {
                    shift(p, list.axis, by);
                }
            }
        }
        if past {
            self.past_reach += 1;
        }
    }

    /// Whether a list moves on by itself.
    pub(super) fn moving(&self) -> bool {
        self.lists.iter().any(|l| l.sc.moving())
    }
}

/// `p` drawn `by` further along `axis`.
fn shift(p: &mut Prim, axis: Axis, by: f32) {
    match axis {
        Axis::Vertical => nova_shell_ui::shift_prim(p, by),
        Axis::Horizontal => match p {
            Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Icon { rect, .. } => rect.x += by,
            Prim::Orb { rect, .. } | Prim::Bitmap { rect, .. } | Prim::Wallpaper { rect, .. } => rect.x += by,
            Prim::Shadow { frame, .. } => frame.x += by,
            Prim::Text { pos, .. } => pos.0 += by,
            Prim::Content { .. } | Prim::Layers(_) | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => {}
        },
    }
}

/// Whether `pos` is on `rect`.
fn inside(rect: RectF, (x, y): (f32, f32)) -> bool {
    x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

impl Motion {
    /// The frame bound last is the app's frame `serial` (`AppFrame.serial`)
    /// of a window `size` logical points, things moving or not
    /// (`AppFrame.motion`): the lists' scrolls are told from it, coast or
    /// jump by it, and the app laid out a window's height more of them each
    /// way (`nova_app::reach`).
    pub fn of_frame(&mut self, serial: u64, moves: bool, size: (f32, f32)) {
        let clock = &mut self.scroll;
        (clock.frame, clock.moves, clock.size) = (serial, moves, size);
        clock.lay(&self.laid);
    }

    /// What to tell the server at `now` of the lists scrolled here: while a
    /// list moves at most once every 50 ms, at once when it comes to rest
    /// and before a press.
    pub fn scroll_at(&mut self, now: Instant) -> Vec<At> {
        let clock = &mut self.scroll;
        let urgent = std::mem::take(&mut clock.urgent);
        let mut out = Vec::new();
        for list in &mut clock.lists {
            if list.offset == list.told {
                continue;
            }
            let resting = !list.sc.moving() && !list.held;
            let due = list.told_at.is_none_or(|t| now.saturating_duration_since(t).as_millis() >= TELL_EVERY_MS);
            if resting || due || urgent {
                list.serial += 1;
                (list.told, list.told_at) = (list.offset, Some(now));
                list.sent.push((list.serial, list.offset));
                out.push(At { key: list.key.clone(), offset: list.offset, serial: list.serial, frame: clock.frame });
            }
        }
        out
    }

    /// How many frames were drawn with a list moved past what the app laid
    /// out of it (the `METRIC` line's `past_reach`).
    pub fn past_reach(&self) -> u64 {
        self.scroll.past_reach
    }
}

#[cfg(test)]
mod tests {
    //! T48: the lists the Mac scrolls itself, by the
    //! acceptance of T48 in the backlog: a wheel over a list moves it in the
    //! same frame as the app's own scroller would; the server is told at
    //! most every 50 ms; the app's own move wins; frames past what the app
    //! laid out are counted; the places to press move with the list.

    use super::super::tests::{glass, known, press as press_hint};
    use super::super::{Input, Motion, Route};
    use super::At;
    use nova_anim::scroll::{ScrollSource as Source, Scroller};
    use nova_anim::RectF;
    use nova_paint::hint::Axis;
    use nova_paint::{PlateStyle, Prim, TextStyle};
    use nova_remote_protocol::input::ScrollSource;
    use nova_remote_protocol::scene::{Lenient, Piece};
    use nova_remote_protocol::surface::Hint;
    use nova_theme::Color;
    use std::time::{Duration, Instant};

    /// Within this the Mac draws a list where the app would (1/256 px).
    const EPS: f32 = 1.0 / 256.0;
    /// The list «files»: where it is seen, its rows, how far it scrolls.
    const VIEW: RectF = RectF { x: 0.0, y: 40.0, w: 300.0, h: 200.0 };
    const ROW: f32 = 30.0;
    const ROWS: usize = 40;
    const MAX: f32 = 1000.0;
    /// The window, logical points: the app lays out its height more of a
    /// list each way (`nova_app::reach`).
    const SIZE: (f32, f32) = (300.0, 600.0);
    /// Over the list's rows; above the list, over the window's title.
    const IN_VIEW: (f32, f32) = (200.0, 150.0);
    const ABOVE_VIEW: (f32, f32) = (150.0, 20.0);
    /// The app's frame the Mac scrolls from (`AppFrame.serial`).
    const FRAME: u64 = 77;
    /// A frame of the Mac every this many ms.
    const TICK: u64 = 16;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() <= EPS
    }

    fn plate(id: &str, rect: RectF) -> Piece {
        let c = Color::hex(0x336699);
        Piece::Prim(Prim::Plate { id: id.into(), rect, style: PlateStyle::fill(8.0, c, c) })
    }

    fn text(pos: (f32, f32), text: &str) -> Piece {
        let style = TextStyle { size: 13.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        Piece::Prim(Prim::Text { pos, text: text.into(), style })
    }

    /// A list as the app lays it out at `laid` through `view`: its clip,
    /// `ROWS` rows (a plate and its line each), the clip's end; and the
    /// range of its rows, the list starting at position `at`.
    fn list(tag: &str, view: RectF, laid: f32, at: u32) -> (Vec<Piece>, (u32, u32)) {
        let mut out = vec![Piece::Prim(Prim::Clip(Some(view)))];
        for i in 0..ROWS {
            let y = view.y + ROW * i as f32 - laid;
            out.push(plate(&format!("{tag}-{i}"), RectF::new(view.x, y, view.w, ROW - 2.0)));
            out.push(text((view.x + 8.0, y + 6.0), &format!("{tag} {i}")));
        }
        out.push(Piece::Prim(Prim::Clip(None)));
        (out, (at + 1, at + 1 + 2 * ROWS as u32))
    }

    /// A window: its card under everything, the list «files» laid out at
    /// `laid`, its title above the list, and `over` on top of all (a
    /// popover's plate).
    fn window(laid: f32, over: Option<RectF>) -> (Vec<Piece>, (u32, u32)) {
        let mut pieces = vec![plate("card", RectF::new(0.0, 0.0, SIZE.0, SIZE.1))];
        let (rows, range) = list("files", VIEW, laid, 1);
        pieces.extend(rows);
        pieces.push(text((10.0, 10.0), "Файлы"));
        pieces.extend(over.map(|r| plate("popover", r)));
        (pieces, range)
    }

    fn scroll_hint(key: &str, view: RectF, range: (u32, u32), laid: f32, serial: u32, stiff: bool) -> Hint {
        Hint::Scroll { key: key.into(), axis: Axis::Vertical, range, view, laid, max: MAX, serial, stiff }
    }

    fn told(key: &str, offset: f32, serial: u32, frame: u64) -> At {
        At { key: key.into(), offset, serial, frame }
    }

    fn rest(list: &[Piece]) -> Vec<Prim> {
        list.iter().map(|p| p.prim(&mut |_| None).expect("no bitmaps here")).collect()
    }

    /// Where a prim is drawn along the list's axis.
    fn y(p: &Prim) -> Option<f32> {
        match p {
            Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Icon { rect, .. } | Prim::Bitmap { rect, .. } => Some(rect.y),
            Prim::Shadow { frame, .. } => Some(frame.y),
            Prim::Text { pos, .. } => Some(pos.1),
            _ => None,
        }
    }

    /// How far up the prims `from..to` of `drawn` are from `rest` (the
    /// frame as the app laid it out): all of them alike, the rest of the
    /// frame where the app laid it.
    fn moved_up(drawn: &[(u32, Prim)], rest: &[Prim], (from, to): (u32, u32)) -> f32 {
        assert_eq!(drawn.len(), rest.len(), "the Mac draws the frame's prims, none more, none less");
        let mut by: Option<f32> = None;
        for (i, ((pos, d), r)) in drawn.iter().zip(rest).enumerate() {
            assert_eq!(*pos, i as u32, "prim {i} keeps its position in the list");
            assert_eq!(std::mem::discriminant(d), std::mem::discriminant(r), "prim {i}: {d:?}, laid out {r:?}");
            match (y(d), y(r)) {
                (Some(dy), Some(ry)) if (from..to).contains(&(i as u32)) => {
                    let up = ry - dy;
                    match by {
                        None => by = Some(up),
                        Some(b) => assert!((up - b).abs() <= EPS, "prim {i} of the list moves with the rest of it: {up} and {b}"),
                    }
                }
                _ => assert_eq!(d, r, "prim {i}, outside the list, stays as the app laid it"),
            }
        }
        by.unwrap_or(0.0)
    }

    /// The Mac's side of one window with the list «files»: its motion and
    /// the app's last frame, on the test's clock.
    struct Mac {
        motion: Motion,
        pieces: Vec<Piece>,
        range: (u32, u32),
        laid: f32,
        moves: bool,
        size: (f32, f32),
        over: Option<RectF>,
        stiff: bool,
        t0: Instant,
    }

    impl Mac {
        /// Nothing bound yet: set what differs, then [`Mac::frame`].
        fn new(moves: bool) -> Self {
            let t0 = Instant::now();
            Self { motion: Motion::default(), pieces: vec![], range: (0, 0), laid: 0.0, moves, size: SIZE, over: None, stiff: false, t0 }
        }

        /// The app's frame `FRAME` laid out at `laid`, the client's last
        /// scroll it took `serial`.
        fn at_rest(laid: f32, serial: u32, moves: bool) -> Self {
            let mut mac = Self::new(moves);
            mac.frame(FRAME, laid, serial);
            mac
        }

        /// The app's frame `frame` laid out at `laid`, under `serial`.
        fn frame(&mut self, frame: u64, laid: f32, serial: u32) {
            let (pieces, range) = window(laid, self.over);
            let hints = vec![Lenient::Known(scroll_hint("files", VIEW, range, laid, serial, self.stiff))];
            assert_eq!(self.motion.bind(&hints, &known(&pieces)), [], "the harness: the list's hint lies on its frame");
            self.motion.of_frame(frame, self.moves, self.size);
            (self.pieces, self.range, self.laid) = (pieces, range, laid);
        }

        fn at(&self, ms: u64) -> Instant {
            self.t0 + Duration::from_millis(ms)
        }

        fn wheel(&mut self, ms: u64, pos: (f32, f32), dy: f32, source: ScrollSource, stop: bool) -> Route {
            let now = self.at(ms);
            self.motion.input(Input::Wheel { pos, by: (0.0, dy), source, stop }, now)
        }

        fn notch(&mut self, ms: u64, dy: f32) -> Route {
            self.wheel(ms, IN_VIEW, dy, ScrollSource::Wheel, false)
        }

        fn finger(&mut self, ms: u64, dy: f32) -> Route {
            self.wheel(ms, IN_VIEW, dy, ScrollSource::Finger, false)
        }

        fn lift(&mut self, ms: u64) -> Route {
            self.wheel(ms, IN_VIEW, 0.0, ScrollSource::Finger, true)
        }

        /// The Mac's frame at `ms`: where the list is seen, as the offset
        /// the app would lay it out at to draw it so (its offset and how
        /// far past an edge).
        fn draw(&mut self, ms: u64) -> f32 {
            let rest = rest(&self.pieces);
            let mut placed: Vec<(u32, Prim)> = (0..).zip(rest.clone()).collect();
            let now = self.at(ms);
            self.motion.frame_at(&mut placed, now, None);
            self.laid + moved_up(&placed, &rest, self.range)
        }

        fn sent(&mut self, ms: u64) -> Vec<At> {
            let now = self.at(ms);
            self.motion.scroll_at(now)
        }
    }

    /// The app's own scroller on NovaOS (`nova_app::Scroller`, which this
    /// crate cannot build on): the same events at the same times, each
    /// frame advanced, clamped to `[0, MAX]` and laid; seen at its offset
    /// and how far past an edge.
    struct Local {
        sc: Scroller,
        at: f32,
        moves: bool,
        t0: Instant,
    }

    impl Local {
        fn new(at: f32, moves: bool, stiff: bool, t0: Instant) -> Self {
            Self { sc: if stiff { Scroller::stiff() } else { Scroller::default() }, at, moves, t0 }
        }

        fn scroll(&mut self, ms: u64, dy: f32, source: Source, stop: bool) {
            self.sc.scroll(dy, source, ms as u32, stop);
        }

        fn frame(&mut self, ms: u64) -> f32 {
            let want = self.sc.advance(self.t0 + Duration::from_millis(ms), self.moves, VIEW.h, self.at);
            let laid = want.clamp(0.0, MAX);
            self.sc.laid(laid);
            self.at = laid;
            laid + self.sc.over()
        }
    }

    /// The person's scroll, as the Mac's window hears it.
    #[derive(Debug, Clone, Copy)]
    enum Ev {
        Notch(f32),
        Finger(f32),
        Lift,
    }

    /// `events` (each at its ms) and a frame every [`TICK`] ms from 0 to
    /// `until`, on the Mac and locally: each frame's ms, where the Mac and
    /// the app see the list, and whether the app's is past an edge.
    fn run(mac: &mut Mac, local: &mut Local, events: &[(u64, Ev)], until: u64) -> Vec<(u64, f32, f32, bool)> {
        let mut next = events.iter().peekable();
        let mut frames = Vec::new();
        for f in (0..=until).step_by(TICK as usize) {
            while let Some(&&(ms, ev)) = next.peek() {
                if ms > f {
                    break;
                }
                next.next();
                let route = match ev {
                    Ev::Notch(d) => {
                        local.scroll(ms, d, Source::Wheel, false);
                        mac.notch(ms, d)
                    }
                    Ev::Finger(d) => {
                        local.scroll(ms, d, Source::Finger, false);
                        mac.finger(ms, d)
                    }
                    Ev::Lift => {
                        local.scroll(ms, 0.0, Source::Finger, true);
                        mac.lift(ms)
                    }
                };
                assert_eq!(route, Route::Own, "{ev:?} at {ms} ms over the list is the Mac's");
            }
            let seen = local.frame(f);
            frames.push((f, mac.draw(f), seen, local.sc.stretched()));
        }
        frames
    }

    /// Acceptance (1): a notch or the fingers over the list are the Mac's
    /// (not the server's) and move the list in the very frame they came
    /// in, as the app's scroller would there; it is drawn again while it
    /// catches up.
    #[test]
    fn wheel_moves_in_the_same_frame() {
        let mut mac = Mac::at_rest(0.0, 0, true);
        assert_eq!(mac.draw(0), 0.0, "at rest where the app laid it out");
        assert!(!mac.motion.moving(mac.at(0)), "nothing moves before the wheel");
        assert_eq!(mac.notch(16, 40.0), Route::Own, "a notch over the list is the Mac's, not the server's");
        let mut local = Local::new(0.0, true, false, mac.t0);
        local.scroll(16, 40.0, Source::Wheel, false);
        let seen = mac.draw(16);
        assert!(seen > 0.0 && seen <= 40.0, "the frame the notch came in already shows some of it: {seen}");
        let there = local.frame(16);
        assert!(close(seen, there), "as far as the app's scroller would: {seen} and {there}");
        assert!(mac.motion.moving(mac.at(16)), "it catches up in the next frames: the window is drawn again");

        // Fingers: one to one, in the same frame.
        let mut mac = Mac::at_rest(100.0, 0, true);
        assert_eq!(mac.finger(0, 12.0), Route::Own, "the fingers over the list are the Mac's");
        let seen = mac.draw(0);
        assert!(close(seen, 112.0), "12 px further at once: {seen}");
    }

    /// Acceptance (1), where: only over the list's view and with nothing
    /// on top of it there (the same walk as a press's: a popover over the
    /// list takes the wheel), the card under the list is no cover.
    #[test]
    fn a_wheel_off_the_list_or_under_another_layer_goes_to_the_server() {
        let mut mac = Mac::new(true);
        mac.over = Some(RectF::new(150.0, 100.0, 140.0, 100.0));
        mac.frame(FRAME, 0.0, 0);
        assert_eq!(mac.wheel(0, ABOVE_VIEW, 40.0, ScrollSource::Wheel, false), Route::Server, "above the list, over the title");
        assert_eq!(mac.wheel(0, (200.0, 150.0), 40.0, ScrollSource::Wheel, false), Route::Server, "over the popover on top of the list");
        assert_eq!(mac.wheel(0, (200.0, 400.0), 40.0, ScrollSource::Wheel, false), Route::Server, "below the list's view");
        assert_eq!(mac.draw(16), 0.0, "none of them moved it");
        assert!(mac.sent(16).is_empty(), "nor is the server told of a scroll");
        assert_eq!(mac.wheel(32, (50.0, 150.0), 40.0, ScrollSource::Wheel, false), Route::Own, "beside the popover, the card under the list: the list's");
        assert!(mac.draw(32) > 0.0);
    }

    /// Acceptance (1): the fingers stay with the list they began over to
    /// their lift, the pointer leaving its view on the way; the next
    /// gesture begun off the list is the server's.
    #[test]
    fn the_fingers_keep_their_list_to_the_lift() {
        let mut mac = Mac::at_rest(0.0, 0, true);
        assert_eq!(mac.finger(0, 10.0), Route::Own);
        assert_eq!(mac.wheel(8, ABOVE_VIEW, 10.0, ScrollSource::Finger, false), Route::Own, "the pointer left the list mid-gesture: still the list's");
        let seen = mac.draw(16);
        assert!(close(seen, 20.0), "both moves are the list's: {seen}");
        assert_eq!(mac.wheel(24, ABOVE_VIEW, 0.0, ScrollSource::Finger, true), Route::Own, "and the lift: the list coasts on here");
        assert_eq!(mac.wheel(3000, ABOVE_VIEW, 10.0, ScrollSource::Finger, false), Route::Server, "the next gesture, begun off the list");
    }

    /// Acceptance (1): two lists side by side (Settings' sidebar and page)
    /// each have their own scroller, by key: a notch over one moves it
    /// alone, and the server hears of that one.
    #[test]
    fn each_list_scrolls_by_its_key() {
        let left = RectF::new(0.0, 40.0, 150.0, 200.0);
        let right = RectF::new(150.0, 40.0, 150.0, 200.0);
        let mut pieces = vec![plate("card", RectF::new(0.0, 0.0, SIZE.0, SIZE.1))];
        let (side, side_range) = list("sidebar", left, 0.0, 1);
        pieces.extend(side);
        let (page, page_range) = list("page", right, 0.0, pieces.len() as u32);
        pieces.extend(page);
        let hints = [scroll_hint("sidebar", left, side_range, 0.0, 0, false), scroll_hint("page", right, page_range, 0.0, 0, false)];
        let mut motion = Motion::default();
        assert_eq!(motion.bind(&hints.map(Lenient::Known), &known(&pieces)), [], "the harness: both lists lie on the frame");
        motion.of_frame(FRAME, false, SIZE);
        let now = Instant::now();
        let notch = Input::Wheel { pos: (220.0, 150.0), by: (0.0, 40.0), source: ScrollSource::Wheel, stop: false };
        assert_eq!(motion.input(notch, now), Route::Own, "over the page");
        let rest = rest(&pieces);
        let mut placed: Vec<(u32, Prim)> = (0..).zip(rest.clone()).collect();
        motion.frame_at(&mut placed, now, None);
        let up = moved_up(&placed, &rest, page_range);
        assert!(close(up, 40.0), "the page jumps by the notch, the sidebar stays (moved_up checks it): {up}");
        assert_eq!(motion.scroll_at(now), [told("page", 40.0, 1, FRAME)], "the server hears of the page");
    }

    /// Acceptance (2): while the list moves the server hears where it is
    /// at most once every 50 ms (and at least every 50 ms and a frame),
    /// each with the next serial and the frame it was scrolled from; when
    /// it comes to rest, at once (even 20 ms after the last); before a
    /// press, at once; nothing when nothing was scrolled.
    #[test]
    fn scroll_at_every_50ms() {
        let mut mac = Mac::at_rest(0.0, 4, true);
        for ms in (0..200).step_by(TICK as usize) {
            mac.draw(ms);
            assert!(mac.sent(ms).is_empty(), "nothing scrolled at {ms} ms, nothing told");
        }
        // A series of notches: the list moves for a while, then rests.
        let mut local = Local::new(0.0, true, false, mac.t0);
        let mut notches: Vec<u64> = (0..8).map(|i| 200 + 30 * i).collect();
        notches.reverse();
        let mut sent: Vec<(u64, At)> = Vec::new();
        let mut rest_at = None;
        for f in (200..3000).step_by(TICK as usize) {
            while notches.last().is_some_and(|&n| n <= f) {
                let n = notches.pop().unwrap();
                local.scroll(n, 40.0, Source::Wheel, false);
                assert_eq!(mac.notch(n, 40.0), Route::Own);
            }
            mac.draw(f);
            local.frame(f);
            for at in mac.sent(f) {
                assert!(close(at.offset, local.at), "at {f} ms the server hears where the list is now: {} and {}", at.offset, local.at);
                sent.push((f, at));
            }
            if notches.is_empty() && !local.sc.moving() {
                rest_at = Some(f);
                break;
            }
        }
        let rest_at = rest_at.expect("the harness: the notches come to rest");
        assert!(!sent.is_empty(), "the server hears of the scroll");
        assert!(sent[0].0 <= 200 + 50 + TICK, "the first within 50 ms and a frame of the first notch: at {} ms", sent[0].0);
        for (i, (_, at)) in sent.iter().enumerate() {
            assert_eq!((at.key.as_str(), at.serial, at.frame), ("files", 5 + i as u32, FRAME), "ScrollAt {i}: the next serial, from the app's frame");
        }
        let moving = &sent[..sent.len() - 1];
        for pair in moving.windows(2) {
            let gap = pair[1].0 - pair[0].0;
            assert!((50..=50 + TICK).contains(&gap), "while it moves, every 50 ms and no more often: {gap} ms between {} and {}", pair[0].0, pair[1].0);
        }
        let (last_ms, last) = sent.last().unwrap();
        assert_eq!(*last_ms, rest_at, "the frame it comes to rest in tells the server at once");
        assert!(close(last.offset, local.at), "where it rests: {} and {}", last.offset, local.at);
        for ms in (rest_at + TICK..rest_at + 300).step_by(TICK as usize) {
            mac.draw(ms);
            assert!(mac.sent(ms).is_empty(), "at rest, nothing more at {ms} ms");
        }

        // «Меньше движения»: a notch jumps and the list rests at once; the
        // second, 20 ms after the first, is told at once too.
        let mut mac = Mac::at_rest(0.0, 0, false);
        let mut local = Local::new(0.0, false, false, mac.t0);
        for (i, ms) in [0, 20].into_iter().enumerate() {
            mac.notch(ms, 40.0);
            local.scroll(ms, 40.0, Source::Wheel, false);
            mac.draw(ms);
            local.frame(ms);
            let got = mac.sent(ms);
            assert_eq!(got.len(), 1, "notch {i}, at rest at once: told at once: {got:?}");
            assert!(close(got[0].offset, local.at) && got[0].serial == i as u32 + 1, "notch {i}: {got:?}, the app's {}", local.at);
        }

        // A press while it moves: told at once, before it, where it is.
        let mut mac = Mac::at_rest(0.0, 0, true);
        mac.notch(0, 400.0);
        let mut first = None;
        for f in (0..200).step_by(TICK as usize) {
            mac.draw(f);
            if !mac.sent(f).is_empty() {
                first = Some(f);
                break;
            }
        }
        let first = first.expect("a scroll under way is told");
        let f = first + TICK;
        let seen = mac.draw(f);
        assert!(mac.motion.moving(mac.at(f)), "the harness: still moving {TICK} ms later");
        assert_eq!(mac.motion.input(Input::Press { pos: IN_VIEW }, mac.at(f)), Route::Server, "the press goes to the server");
        let got = mac.sent(f);
        assert_eq!(got.len(), 1, "{TICK} ms after the last, a press has it told at once: {got:?}");
        assert!(close(got[0].offset, seen), "where the list is drawn: {} and {seen}", got[0].offset);
    }

    /// Acceptance (3): the app's frame says where it laid the list out and
    /// the client's last scroll it took (`serial`). Laid out where the
    /// client told under that serial: the list stays where the Mac has it
    /// (also for a frame laid out before the client's next scroll came).
    /// Elsewhere: the app moved it itself and wins: the Mac stops (its
    /// coasting too) and stands where the app laid it, does not tell the
    /// server that back, and the next scroll goes on from there.
    #[test]
    fn program_move_wins() {
        let mut mac = Mac::at_rest(0.0, 0, false);
        mac.notch(0, 40.0);
        assert!(close(mac.draw(0), 40.0));
        assert_eq!(mac.sent(0), [told("files", 40.0, 1, FRAME)]);
        // The app took it: laid out there under serial 1.
        mac.frame(FRAME + 1, 40.0, 1);
        assert!(close(mac.draw(16), 40.0), "taken: it stays");
        assert!(mac.sent(16).is_empty(), "nothing new to tell");
        // The next notch, and a frame the app laid out before it heard of it.
        mac.notch(200, 40.0);
        assert!(close(mac.draw(200), 80.0));
        assert_eq!(mac.sent(200), [told("files", 80.0, 2, FRAME + 1)]);
        mac.frame(FRAME + 2, 40.0, 1);
        let seen = mac.draw(216);
        assert!(close(seen, 80.0), "a frame of the scroll before does not pull the list back: {seen}");
        assert!(mac.sent(216).is_empty());
        mac.frame(FRAME + 3, 80.0, 2);
        assert!(close(mac.draw(232), 80.0), "the second taken");
        // The app moves the list itself (a row brought into sight, a new
        // section at the top): under the client's last serial, elsewhere.
        mac.frame(FRAME + 4, 500.0, 2);
        let seen = mac.draw(248);
        assert!(close(seen, 500.0), "the app's own move wins: {seen}");
        assert!(!mac.motion.moving(mac.at(248)));
        assert!(mac.sent(248).is_empty(), "the app's own offset is not told back");
        // Its offset is not lost: the fingers go on from it.
        assert_eq!(mac.finger(400, 10.0), Route::Own);
        let seen = mac.draw(400);
        assert!(close(seen, 510.0), "from where the app put it: {seen}");
        assert_eq!(mac.sent(400), [told("files", 510.0, 3, FRAME + 4)]);

        // While it coasts: the app's move stops it there.
        let mut mac = Mac::at_rest(0.0, 0, true);
        mac.notch(0, 300.0);
        let mut serial = 0;
        for f in (0..=48).step_by(TICK as usize) {
            mac.draw(f);
            serial = mac.sent(f).last().map_or(serial, |at| at.serial);
        }
        assert!(mac.motion.moving(mac.at(48)), "the harness: still under way");
        mac.frame(FRAME + 1, 300.0, serial);
        for f in (64..400).step_by(TICK as usize) {
            let seen = mac.draw(f);
            assert!(close(seen, 300.0), "at {f} ms it stands where the app put it: {seen}");
            assert!(!mac.motion.moving(mac.at(f)), "at {f} ms nothing moves on");
            assert!(mac.sent(f).is_empty(), "at {f} ms nothing is told");
        }
    }

    /// Acceptance (5): the Mac draws the list where the app's own scroller
    /// would, frame by frame, within 1/256 px: at the start, in the middle
    /// and at the end of notches, of a flick into the end and a pull past
    /// the start (the rubber band and its spring back), with «Меньше
    /// движения», and stiff (no band).
    #[test]
    fn matches_local_scroller() {
        let fingers = |from: u64, n: u64, d: f32| -> Vec<(u64, Ev)> {
            let mut out: Vec<(u64, Ev)> = (1..=n).map(|i| (from + 8 * i, Ev::Finger(d))).collect();
            out.push((from + 8 * (n + 1), Ev::Lift));
            out
        };
        let notches = vec![(0, Ev::Notch(40.0)), (30, Ev::Notch(40.0)), (60, Ev::Notch(40.0))];
        let mut slow = vec![(0, Ev::Notch(40.0)), (30, Ev::Notch(40.0))];
        slow.extend(fingers(100, 1, 10.0));
        // (what, from, moves, stiff, events, until, past an edge on the way)
        type Case = (&'static str, f32, bool, bool, Vec<(u64, Ev)>, u64, Option<bool>);
        let cases: Vec<Case> = vec![
            ("notches", 0.0, true, false, notches, 1200, Some(false)),
            ("a flick into the end", 900.0, true, false, fingers(0, 10, 15.0), 3000, Some(true)),
            ("a pull past the start", 0.0, true, false, fingers(0, 8, -10.0), 3000, Some(true)),
            ("less motion", 0.0, false, false, slow, 600, Some(false)),
            ("stiff, a flick into the end", 900.0, true, true, fingers(0, 10, 15.0), 3000, Some(false)),
        ];
        for (what, from, moves, stiff, events, until, edge) in cases {
            let mut mac = Mac::new(moves);
            mac.stiff = stiff;
            mac.frame(FRAME, from, 0);
            let mut local = Local::new(from, moves, stiff, mac.t0);
            let frames = run(&mut mac, &mut local, &events, until);
            assert!(!local.sc.moving(), "{what}: the harness: at rest by {until} ms");
            assert!(frames.iter().any(|f| !close(f.2, from)), "{what}: the harness: it scrolled");
            if let Some(edge) = edge {
                assert_eq!(frames.iter().any(|f| f.3), edge, "{what}: the harness: past an edge on the way or not");
            }
            let middle = frames.len() / 2;
            for (i, &(ms, mac, app, _)) in frames.iter().enumerate() {
                let when = match i {
                    0 => "the start",
                    i if i == middle => "the middle",
                    i if i == frames.len() - 1 => "the end",
                    _ => "on the way",
                };
                assert!(close(mac, app), "{what}, {when} ({ms} ms): the Mac draws the list at {mac}, the app at {app}");
            }
        }
    }

    /// Acceptance (4): the app lays out the window's height more of a list
    /// each way; a frame the Mac draws with the list moved further from
    /// where the app laid it is counted (`METRIC past_reach`); within
    /// that, or once the app laid it out where it is seen, not.
    #[test]
    fn past_reach_counted() {
        let mut mac = Mac::new(true);
        mac.size = (300.0, 300.0);
        mac.frame(FRAME, 0.0, 0);
        let mut told = Vec::new();
        for k in 1..=10u64 {
            assert_eq!(mac.finger(8 * k, 40.0), Route::Own);
            let seen = mac.draw(8 * k);
            assert!(close(seen, 40.0 * k as f32), "the harness: one to one: {seen}");
            told.extend(mac.sent(8 * k));
            assert_eq!(mac.motion.past_reach(), k.saturating_sub(7), "{} px from where the app laid it, 300 laid out more", 40 * k);
        }
        // A press has it told at once; the app lays it out there.
        assert_eq!(mac.motion.input(Input::Press { pos: IN_VIEW }, mac.at(84)), Route::Server);
        told.extend(mac.sent(84));
        let last = told.last().expect("a press tells where the list is");
        assert!(close(last.offset, 400.0), "{last:?}");
        mac.frame(FRAME + 1, 400.0, last.serial);
        assert!(close(mac.draw(96), 400.0));
        assert_eq!(mac.motion.past_reach(), 3, "laid out where it is seen: no more counted");
    }

    /// The places to press move with the list (observer of T45+T49+T50):
    /// a glass button in the list, scrolled up on the Mac, is pressed
    /// where it is drawn now, not where the app laid it out, and drawn
    /// pressed there.
    #[test]
    fn presses_follow_the_scroll() {
        const OPEN: RectF = RectF { x: 20.0, y: 140.0, w: 80.0, h: 32.0 };
        let (mut rows, (from, to)) = list("files", VIEW, 0.0, 1);
        let button: Vec<Piece> = glass().prims("open", OPEN).into_iter().map(Piece::Prim).collect();
        let n = button.len() as u32;
        let end = rows.len() - 1;
        rows.splice(end..end, button);
        let mut pieces = vec![plate("card", RectF::new(0.0, 0.0, SIZE.0, SIZE.1))];
        pieces.extend(rows);
        let range = (from, to + n);
        let hints = [scroll_hint("files", VIEW, range, 0.0, 0, false), press_hint("open", OPEN)];
        let mut motion = Motion::default();
        assert_eq!(motion.bind(&hints.map(Lenient::Known), &known(&pieces)), [], "the harness: both lie on the frame");
        motion.of_frame(FRAME, true, SIZE);
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let rest = rest(&pieces);
        let draw = |motion: &mut Motion, ms: u64| {
            let mut placed: Vec<(u32, Prim)> = (0..).zip(rest.clone()).collect();
            motion.frame_at(&mut placed, at(ms), None);
            placed
        };
        let fingers = Input::Wheel { pos: (250.0, 150.0), by: (0.0, 60.0), source: ScrollSource::Finger, stop: false };
        assert_eq!(motion.input(fingers, at(0)), Route::Own);
        let up = moved_up(&draw(&mut motion, 0), &rest, range);
        assert!(close(up, 60.0), "the harness: the list is 60 px up: {up}");
        assert!(!motion.moving(at(16)), "the harness: the fingers rest, nothing moves");
        // Where the button was laid out: a row is there now.
        motion.input(Input::Press { pos: (60.0, 156.0) }, at(20));
        assert!(!motion.moving(at(20)), "a press where the button no longer is presses nothing");
        motion.input(Input::Release, at(24));
        // Where it is drawn now.
        motion.input(Input::Press { pos: (60.0, 96.0) }, at(40));
        assert!(motion.moving(at(40)), "a press where the button is drawn now presses it");
        let drawn = draw(&mut motion, 56);
        let plate = drawn.iter().find_map(|(_, p)| match p {
            Prim::Plate { id, rect, .. } if id == "open" => Some(*rect),
            _ => None,
        });
        let plate = plate.expect("the button is drawn");
        assert!(close(plate.y, OPEN.y - 60.0) && plate.x == OPEN.x, "drawn pressed where the list has it: {plate:?}");
    }
}
