// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Scrolling that moves as macOS's does, for any scrolled part of an app:
//! [`nova_anim::scroll`]'s, which Remote Navision's client on the Mac runs
//! too, taking its length and clock from the app's [`Look`].
//!
//! The app keeps its own offset (others move it too: a key bringing a row
//! into sight, a new folder starting at the top) and its layout clamps it.
//! A [`Scroller`] moves it on in each frame and learns the edges from the
//! clamping, so it needs to know nothing of the content:
//!
//! ```ignore
//! fn event(&mut self, cx: &mut Cx, event: Event) {
//!     if let Event::Scroll { dy, source, time, stop, .. } = event {
//!         self.scroller.scroll(dy, source, time, stop);
//!         cx.redraw();
//!     }
//! }
//! fn draw(&mut self, look: &Look, m: &mut dyn Measure, out: &mut Vec<Prim>) {
//!     self.offset = self.scroller.frame(look, self.offset);
//!     // …the layout clamps `self.offset` and draws at `self.offset + self.scroller.over()`…
//!     self.scroller.laid(self.offset);
//! }
//! fn animating(&self) -> bool {
//!     self.scroller.moving()
//! }
//! ```
//!
//! Each frame that moves something logs where it went at `debug`
//! (`RUST_LOG=nova_app::scroll=debug`): the offset the frame asked for
//! before the layout clamped it, how far it moved, how far past an edge
//! it is drawn. A check reads the glide from there.

use crate::Look;
use nova_anim::RectF;
use nova_paint::hint::{self, Axis, Hint};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

pub use nova_anim::scroll::{within, ScrollSource};

/// What of a scrolled part an app lays out when it lays out only what is
/// seen through `view` (a long list cut to its visible rows): locally the
/// view itself; while the window's viewer scrolls its parts on its own,
/// the view and the window's height more above and below it, so the
/// viewer moves the list that far before the app's next frame without an
/// empty band. The part is still clipped to `view`.
pub fn reach(view: RectF) -> RectF {
    let far = VIEWER.with_borrow(|viewer| viewer.as_ref().map_or(0.0, |viewer| viewer.far));
    RectF::new(view.x, view.y - far, view.w, view.h + 2.0 * far)
}

/// Offsets by key, each with its serial.
pub(crate) type Offsets = HashMap<String, (f32, u32)>;

/// The window's viewer scrolls its keyed parts itself, for the length of
/// the app's draw ([`moved_by_viewer`]).
struct Viewer {
    /// How much more than the view [`reach`] lays out each way.
    far: f32,
    /// The keys the viewer scrolls: those whose hint it was sent. The
    /// scroller of another key moves itself.
    keys: HashSet<String>,
    /// The offsets the viewer scrolled parts to, by key, with their serial.
    put: Offsets,
    /// What the keyed scrollers did in this draw.
    viewed: Viewed,
}

/// What the keyed scrollers did in one draw of [`moved_by_viewer`].
#[derive(Default)]
pub(crate) struct Viewed {
    /// What of `put` no scroller took.
    pub left: Offsets,
    /// The serials of the offsets the parts took, by key.
    pub taken: HashMap<String, u32>,
    /// The keys whose scroller was laid out ([`Scroller::frame`]).
    pub worked: HashSet<String>,
    /// The keys the viewer scrolls whose part the app put elsewhere
    /// itself: at another offset than the one laid last, none put by the
    /// viewer.
    pub moved: HashSet<String>,
}

thread_local! {
    /// Set while the app draws a window whose viewer scrolls its parts.
    static VIEWER: RefCell<Option<Viewer>> = const { RefCell::new(None) };
}

/// Runs `draw` while the window's viewer scrolls the keyed parts of
/// `keys` itself: their scrollers make no motion of their own and lay out
/// at the offsets of `put` (key: offset, serial), [`reach`] lays out `far`
/// px more each way. Gives back what `draw` returned and what the keyed
/// scrollers did.
pub(crate) fn moved_by_viewer<R>(far: f32, keys: HashSet<String>, put: Offsets, draw: impl FnOnce() -> R) -> (R, Viewed) {
    VIEWER.with_borrow_mut(|viewer| *viewer = Some(Viewer { far, keys, put, viewed: Viewed::default() }));
    let drawn = draw();
    let viewer = VIEWER.with_borrow_mut(Option::take);
    let viewed = viewer.map(|viewer| Viewed { left: viewer.put, ..viewer.viewed }).unwrap_or_default();
    (drawn, viewed)
}

/// One scrolled part of an app along one axis: [`nova_anim::scroll::Scroller`]
/// that logs its frames. See the module.
#[derive(Debug, Clone, Default)]
pub struct Scroller {
    inner: nova_anim::scroll::Scroller,
    /// What the window's viewer names it by; none: it cannot.
    key: Option<String>,
    /// It stops dead at an edge.
    stiff: bool,
    /// The offset last handed to [`Self::laid`].
    laid: f32,
}

impl Scroller {
    /// One that stops dead at an edge, without the rubber band: for what
    /// cannot be drawn past its edge (a zoomed picture moved about).
    pub fn stiff() -> Self {
        Self { inner: nova_anim::scroll::Scroller::stiff(), stiff: true, ..Self::default() }
    }

    /// The same scroller under `key`, what the window's viewer and the
    /// daemon name it by (`Hint::Scroll.key`, `Scrolled.key`): unique in
    /// its window.
    pub fn keyed(self, key: impl Into<String>) -> Self {
        Self { key: Some(key.into()), ..self }
    }

    /// The key [`Self::keyed`] gave it, for the
    /// programs' tests (each scroller of a window its own).
    #[cfg(feature = "prints")]
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    /// It stops dead at an edge ([`Self::stiff`]),
    /// for the programs' tests.
    #[cfg(feature = "prints")]
    pub fn is_stiff(&self) -> bool {
        self.stiff
    }

    /// While hints are recorded ([`nova_paint::hint`]), says the client
    /// may scroll this part itself: `range` of the frame's prims is its
    /// content along `axis`, seen through `view`, laid out at the offset
    /// last handed to [`Self::laid`], `max` the most it takes. A scroller
    /// without a key says nothing; locally nothing is recorded.
    pub fn hint(&self, axis: Axis, range: (u32, u32), view: RectF, max: f32) {
        let Some(key) = &self.key else { return };
        if hint::recording() {
            hint::put(Hint::Scroll { key: key.clone(), axis, range, view, laid: self.laid, max, serial: 0, stiff: self.stiff });
        }
    }

    /// The wheel or the fingers moved `delta` px (positive: towards the
    /// end), `time` the event's in ms (the compositor's clock); `stop`:
    /// the fingers lifted.
    pub fn scroll(&mut self, delta: f32, source: ScrollSource, time: u32, stop: bool) {
        self.inner.scroll(delta, source, time, stop);
    }

    /// This frame's offset: `at` (the app's, as it may have moved it) moved
    /// on to where the scroller is now. The layout clamps it and hands it
    /// to [`Self::laid`].
    pub fn frame(&mut self, look: &Look<'_>, at: f32) -> f32 {
        self.advance(look.now, look.motion, look.size.1, at)
    }

    /// [`Self::frame`] at `now`, `motion` as Settings has it, the view
    /// `dim` px long. While the window's viewer scrolls this part, it
    /// makes no motion of its own: `at`, or the offset the viewer put it
    /// at, as the app putting it there itself.
    pub fn advance(&mut self, now: Instant, motion: bool, dim: f32, at: f32) -> f32 {
        if let Some(put) = self.by_viewer(at) {
            // What it took meanwhile (fingers, a notch) does not move it later.
            self.inner = if self.stiff { nova_anim::scroll::Scroller::stiff() } else { nova_anim::scroll::Scroller::default() };
            return put.unwrap_or(at);
        }
        let wanted = self.inner.advance(now, motion, dim, at);
        let moved = wanted - at;
        if moved != 0.0 || self.inner.stretched() {
            // What a check reads frame by frame (`RUST_LOG=nova_app::scroll=debug`).
            tracing::debug!(at = wanted, moved, over = self.inner.over(), "scroll frame");
        }
        wanted
    }

    /// While the window's viewer scrolls this part: the offset it put it
    /// at since the last frame, if any. `None`: the part moves itself. The
    /// app's `at` is noted when it put the part elsewhere itself, and wins
    /// over the viewer's offset: that one was of what the app replaced
    /// (its serial is still taken, so the viewer does not wait on it).
    fn by_viewer(&self, at: f32) -> Option<Option<f32>> {
        let key = self.key.as_ref()?;
        VIEWER.with_borrow_mut(|viewer| {
            let viewer = viewer.as_mut()?;
            viewer.viewed.worked.insert(key.clone());
            if !viewer.keys.contains(key) {
                return None;
            }
            let put = viewer.put.remove(key).map(|(offset, serial)| {
                tracing::debug!(key, offset, serial, "laid out where the viewer scrolled it");
                viewer.viewed.taken.insert(key.clone(), serial);
                offset
            });
            if at != self.laid {
                tracing::debug!(key, at, laid = self.laid, "the app put a part the viewer scrolls elsewhere itself");
                viewer.viewed.moved.insert(key.clone());
                return Some(None);
            }
            Some(put)
        })
    }

    /// The app's layout clamped this frame's offset to `at`: where it
    /// stopped short of what [`Self::frame`] asked, the view met an edge.
    pub fn laid(&mut self, at: f32) {
        self.inner.laid(at);
        self.laid = at;
    }

    /// Stop where it is: the app put the offset elsewhere.
    pub fn halt(&mut self) {
        self.inner.halt();
    }

    /// How far past an edge the view is drawn, px: the app draws its
    /// content at its offset plus this (negative: pulled down past the start).
    pub fn over(&self) -> f32 {
        self.inner.over()
    }

    /// Something moves on by itself: the next frame should come too. The
    /// fingers resting on the touchpad move nothing.
    pub fn moving(&self) -> bool {
        self.inner.moving()
    }

    /// The view is pulled or springing past an edge.
    pub fn stretched(&self) -> bool {
        self.inner.stretched()
    }
}

#[cfg(test)]
mod tests {
    //! How the view scrolls is `nova_anim::scroll`'s, and its tests went
    //! there with it. Here: the app's `Scroller` moves frame for frame as
    //! the shared one (the Mac's client runs that one), and it is the one
    //! that logs the frames.
    use super::*;
    use crate::{Mode, Theme};
    use nova_anim::scroll as shared;
    use std::any::TypeId;
    use std::sync::{Arc, Mutex};

    /// A frame every 1/60 s.
    const FRAME: Duration = Duration::from_micros(16_667);
    /// The look's height: not the shared tests' 600, so a wrapper that
    /// handed on another length than the look's pulls a band of its own.
    const DIM: f32 = 480.0;

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../design/tokens.json")).unwrap()
    }

    fn look(theme: &Theme, now: Instant, motion: bool) -> Look<'_> {
        Look { size: (320.0, DIM), theme, mode: Mode::Light, focused: true, scale: 1.0, now, motion, strip: None }
    }

    /// What one scenario does, the same to both scrollers.
    #[derive(Debug, Clone, Copy)]
    enum Step {
        Notch(f32),
        /// Fingers on the touchpad moved; a frame follows.
        Fingers(f32),
        Lift,
        Smooth(f32),
        Frames(u32),
        /// The compositor's clock moves on, no frame drawn.
        Wait(u32),
        /// The app puts the offset there itself: the scrollbar dragged, a
        /// row brought into sight.
        Put(f32),
        Halt,
        /// Settings' motion switch.
        Motion(bool),
        Settle,
    }
    use Step::*;

    /// Fingers moving `dy` a frame for `n` frames, then lifting.
    fn swipe(dy: f32, n: usize) -> Vec<Step> {
        let mut steps = vec![Fingers(dy); n];
        steps.push(Lift);
        steps
    }

    /// A frame as it is seen: the offset, how far past an edge it is
    /// drawn, whether more frames come, whether it is pulled.
    type Shown = (f32, f32, bool, bool);

    /// The app's scroller and the shared one on two copies of a list
    /// between 0 and `max`, fed alike.
    struct Pair {
        ours: Scroller,
        theirs: shared::Scroller,
        at: (f32, f32),
        max: f32,
        now: Instant,
        ms: u32,
        motion: bool,
        /// Ours goes by the look (`frame`), not by `advance`.
        by_look: bool,
        theme: Theme,
        shown: Vec<(Step, Shown, Shown)>,
    }

    impl Pair {
        fn new(at: f32, max: f32) -> Self {
            let (ours, theirs) = (Scroller::default(), shared::Scroller::default());
            let (now, theme) = (Instant::now(), theme());
            Self { ours, theirs, at: (at, at), max, now, ms: 1000, motion: true, by_look: true, theme, shown: Vec::new() }
        }

        fn stiff(at: f32, max: f32) -> Self {
            Self { ours: Scroller::stiff(), theirs: shared::Scroller::stiff(), ..Self::new(at, max) }
        }

        fn frame(&mut self, step: Step) {
            self.now += FRAME;
            self.ms += 17;
            let a = if self.by_look {
                self.ours.frame(&look(&self.theme, self.now, self.motion), self.at.0)
            } else {
                self.ours.advance(self.now, self.motion, DIM, self.at.0)
            };
            let a = a.clamp(0.0, self.max);
            self.ours.laid(a);
            let b = self.theirs.advance(self.now, self.motion, DIM, self.at.1).clamp(0.0, self.max);
            self.theirs.laid(b);
            self.at = (a, b);
            let ours = (a, self.ours.over(), self.ours.moving(), self.ours.stretched());
            let theirs = (b, self.theirs.over(), self.theirs.moving(), self.theirs.stretched());
            self.shown.push((step, ours, theirs));
        }

        fn run(&mut self, steps: &[Step]) -> &mut Self {
            for &step in steps {
                match step {
                    Notch(d) => {
                        self.ours.scroll(d, ScrollSource::Wheel, self.ms, false);
                        self.theirs.scroll(d, shared::ScrollSource::Wheel, self.ms, false);
                    }
                    Fingers(d) => {
                        self.ours.scroll(d, ScrollSource::Finger, self.ms, false);
                        self.theirs.scroll(d, shared::ScrollSource::Finger, self.ms, false);
                        self.frame(step);
                    }
                    Lift => {
                        self.ours.scroll(0.0, ScrollSource::Finger, self.ms, true);
                        self.theirs.scroll(0.0, shared::ScrollSource::Finger, self.ms, true);
                    }
                    Smooth(d) => {
                        self.ours.scroll(d, ScrollSource::Continuous, self.ms, false);
                        self.theirs.scroll(d, shared::ScrollSource::Continuous, self.ms, false);
                    }
                    Frames(n) => (0..n).for_each(|_| self.frame(step)),
                    Wait(ms) => self.ms += ms,
                    Put(at) => self.at = (at, at),
                    Halt => {
                        self.ours.halt();
                        self.theirs.halt();
                    }
                    Motion(on) => self.motion = on,
                    Settle => {
                        let from = self.shown.len();
                        while self.ours.moving() || self.theirs.moving() {
                            self.frame(step);
                            assert!(self.shown.len() - from < 2000, "it comes to rest");
                        }
                    }
                }
            }
            self
        }

        /// Every frame alike, to the bit; what the frames showed.
        fn alike(&self, what: &str) -> Vec<Shown> {
            let bits = |s: &Shown| (s.0.to_bits(), s.1.to_bits(), s.2, s.3);
            for (n, (step, ours, theirs)) in self.shown.iter().enumerate() {
                assert_eq!(bits(ours), bits(theirs), "{what}, frame {n} ({step:?}): the app's {ours:?}, the shared {theirs:?}");
            }
            assert!(!self.shown.is_empty(), "{what}: frames were drawn");
            self.shown.iter().map(|(_, ours, _)| *ours).collect()
        }
    }

    #[test]
    fn the_scroll_source_and_within_are_nova_anims() {
        // One type: what the compositor and the Mac's client say moved the
        // view is what the app's scroller takes.
        assert_eq!(TypeId::of::<ScrollSource>(), TypeId::of::<shared::ScrollSource>(), "nova_app::ScrollSource is nova_anim's");
        assert_eq!(TypeId::of::<crate::ScrollSource>(), TypeId::of::<shared::ScrollSource>());
        let view = RectF::new(0.0, 100.0, 300.0, 400.0);
        for rect in [
            RectF::new(10.0, 90.0, 280.0, 36.0),
            RectF::new(10.0, 50.0, 280.0, 36.0),
            RectF::new(10.0, 200.0, 280.0, 36.0),
            RectF::new(10.0, 480.0, 280.0, 36.0),
            RectF::new(-50.0, 0.0, 400.0, 1000.0),
        ] {
            assert_eq!(crate::within(rect, view), shared::within(rect, view), "{rect:?}");
        }
    }

    #[test]
    fn scroll_by_the_wheel_frames_as_the_shared_one() {
        let mut steps = vec![Notch(15.0), Settle];
        // A quick turn gains, a slow one moves a notch at a time.
        steps.extend([Notch(15.0), Frames(2)].repeat(10));
        steps.extend([Settle, Wait(200)]);
        steps.extend([Notch(15.0), Settle, Wait(200)].repeat(3));
        // Turning back, then into the end.
        steps.extend([Notch(15.0); 5]);
        steps.extend([Frames(1), Notch(-15.0), Settle, Put(990.0), Frames(1)]);
        steps.extend([Notch(15.0); 4]);
        steps.push(Settle);
        // A free-spinning wheel.
        steps.extend([Put(0.0), Frames(1)]);
        steps.extend([Notch(15.0), Wait(1)].repeat(200));
        steps.push(Settle);
        let shown = Pair::new(0.0, 1000.0).run(&steps).alike("the wheel");
        assert!(shown.iter().filter(|s| s.2).count() > 20, "the notches glide");
        assert_eq!(shown.last().map(|s| (s.0, s.1, s.2)), Some((1000.0, 0.0, false)), "and stop at the end");
    }

    /// The touchpad's flicks, pulls past both edges and springing back.
    fn touchpad() -> Vec<Step> {
        let mut steps = vec![Fingers(-30.0); 10];
        steps.extend([Fingers(100.0), Lift, Settle]);
        steps.extend(swipe(20.0, 10));
        steps.push(Settle);
        // A second flick the same way adds to the first.
        steps.extend(swipe(20.0, 6));
        steps.push(Frames(1));
        steps.extend(swipe(20.0, 6));
        steps.extend([Settle, Put(1800.0), Frames(1)]);
        steps.extend(swipe(40.0, 6));
        steps.push(Settle);
        // Fingers that rest before they lift.
        steps.extend([Put(500.0), Frames(1)]);
        steps.extend([Fingers(20.0); 10]);
        steps.extend([Frames(12), Lift, Settle]);
        steps
    }

    #[test]
    fn scroll_by_the_touchpad_with_its_coast_and_band_frames_as_the_shared_one() {
        let shown = Pair::new(0.0, 2000.0).run(&touchpad()).alike("the touchpad");
        assert!(shown.iter().any(|s| s.1 < 0.0), "pulled past the start");
        assert!(shown.iter().any(|s| s.1 > 0.0), "a flick ran past the end");
        assert!(shown.iter().any(|s| s.2 && !s.3), "a flick coasted");
        assert!(!shown.last().unwrap().2, "and all came to rest");
    }

    #[test]
    fn scroll_advance_by_hand_frames_as_the_shared_one() {
        // Some apps hand `advance` the length themselves (polkit's command).
        let mut pair = Pair::new(0.0, 2000.0);
        pair.by_look = false;
        let shown = pair.run(&touchpad()).alike("by hand");
        assert!(shown.iter().any(|s| s.3), "it pulled");
    }

    #[test]
    fn scroll_with_the_scrollbar_dragged_frames_as_the_shared_one() {
        // The app moves the offset itself while a notch glides, while a
        // flick coasts, while the band springs back.
        let mut steps = vec![Notch(15.0); 5];
        steps.extend([Frames(2), Put(300.0), Frames(1), Put(320.0), Frames(1), Put(345.0), Frames(1)]);
        steps.extend(swipe(25.0, 8));
        steps.extend([Frames(3), Put(1000.0), Frames(1), Settle]);
        steps.extend([Put(0.0), Frames(1)]);
        steps.extend([Fingers(-40.0); 5]);
        steps.extend([Lift, Frames(3), Put(50.0), Frames(1), Settle]);
        steps.extend(swipe(30.0, 6));
        steps.extend([Frames(2), Halt, Frames(1), Settle]);
        // Smooth motion one to one, then all the way back past the start.
        steps.extend([Smooth(120.0), Frames(1), Smooth(-4000.0), Frames(1), Settle]);
        let shown = Pair::new(0.0, 5000.0).run(&steps).alike("the scrollbar");
        assert!(shown.iter().any(|s| s.0 == 1000.0), "the drag put it there");
        assert_eq!(shown.last().map(|s| (s.0, s.1, s.2)), Some((0.0, 0.0, false)));
    }

    #[test]
    fn scroll_with_less_motion_frames_as_the_shared_one() {
        let mut steps = vec![Motion(false), Frames(1), Notch(15.0), Frames(1)];
        steps.extend(swipe(40.0, 5));
        steps.extend([Settle, Put(0.0), Frames(1)]);
        steps.extend(swipe(-40.0, 3));
        steps.push(Settle);
        // The switch turned while something moves.
        steps.push(Motion(true));
        steps.extend([Notch(15.0); 5]);
        steps.extend([Frames(2), Motion(false), Frames(1), Settle, Motion(true)]);
        steps.extend(swipe(20.0, 10));
        steps.extend([Frames(2), Motion(false), Frames(1), Settle, Motion(true)]);
        steps.extend([Put(0.0), Frames(1)]);
        steps.extend([Fingers(-30.0); 5]);
        steps.extend([Lift, Frames(2), Motion(false), Frames(1), Settle]);
        let shown = Pair::new(0.0, 10_000.0).run(&steps).alike("less motion");
        assert!(shown.iter().any(|s| s.0 == 215.0), "a notch and fingers one to one");
        assert_eq!(shown.last().map(|s| (s.1, s.2)), Some((0.0, false)));
    }

    #[test]
    fn a_stiff_scroll_frames_as_the_shared_one() {
        let mut steps = swipe(40.0, 5);
        steps.extend([Settle, Put(0.0), Frames(1)]);
        steps.extend(swipe(-30.0, 5));
        steps.push(Settle);
        let shown = Pair::stiff(900.0, 1000.0).run(&steps).alike("stiff");
        assert!(shown.iter().all(|s| s.1 == 0.0), "no band");
    }

    /// What was logged on this thread.
    #[derive(Debug, Clone, Default)]
    struct Logged {
        target: String,
        level: Option<tracing::Level>,
        message: String,
        fields: Vec<(&'static str, f64)>,
    }

    impl Logged {
        fn field(&self, name: &str) -> f64 {
            self.fields.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no `{name}` in {self:?}")).1
        }
    }

    impl tracing::field::Visit for Logged {
        fn record_f64(&mut self, field: &tracing::field::Field, value: f64) {
            self.fields.push((field.name(), value));
        }
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.message = format!("{value:?}");
            }
        }
    }

    #[derive(Clone, Default)]
    struct Logs(Arc<Mutex<Vec<Logged>>>);

    impl Logs {
        fn take(&self) -> Vec<Logged> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }

    impl tracing::Subscriber for Logs {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let meta = event.metadata();
            let mut logged = Logged { target: meta.target().to_string(), level: Some(*meta.level()), ..Logged::default() };
            event.record(&mut logged);
            self.0.lock().unwrap().push(logged);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The app's scroller alone on a list 0 to 1000, and what it logs.
    struct Logging {
        s: Scroller,
        at: f32,
        now: Instant,
        theme: Theme,
        logs: Logs,
    }

    impl Logging {
        /// A frame: what was logged in it, where it started, what it asked
        /// for, how far past an edge it was drawn.
        fn frame(&mut self) -> (Vec<Logged>, f32, f32, f32) {
            self.now += FRAME;
            let from = self.at;
            let wanted = self.s.frame(&look(&self.theme, self.now, true), from);
            let over = self.s.over();
            self.at = wanted.clamp(0.0, 1000.0);
            self.s.laid(self.at);
            (self.logs.take(), from, wanted, over)
        }
    }

    #[test]
    fn a_scroll_frame_that_moves_is_logged_by_the_app_once() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        // The other tests here pass the same line on their threads with no
        // one listening, and tracing may keep that it is wanted by no one:
        // have it registered, then have tracing ask again.
        let mut warm = Scroller::default();
        warm.scroll(15.0, ScrollSource::Wheel, 0, false);
        warm.advance(Instant::now(), true, DIM, 0.0);
        tracing::callsite::rebuild_interest_cache();
        logs.take();
        let mut l = Logging { s: Scroller::default(), at: 0.0, now: Instant::now(), theme: theme(), logs };
        l.s.scroll(15.0, ScrollSource::Wheel, 1000, false);
        let mut frames = 0;
        while l.s.moving() {
            let (logged, from, wanted, over) = l.frame();
            assert_eq!(logged.len(), 1, "one line a frame, from the app's scroller alone: {logged:?}");
            let line = &logged[0];
            let said = (line.target.as_str(), line.level, line.message.as_str());
            assert_eq!(said, ("nova_app::scroll", Some(tracing::Level::DEBUG), "scroll frame"));
            assert_eq!(line.field("at"), wanted as f64, "the offset the frame asked for, before the clamp");
            assert!((line.field("moved") - (wanted - from) as f64).abs() < 1e-3, "how far it moved: {line:?}");
            assert_eq!(line.field("over"), over as f64);
            frames += 1;
            assert!(frames < 100, "it comes to rest");
        }
        assert!(frames >= 3, "the notch glided over frames: {frames}");
        let (logged, ..) = l.frame();
        assert!(logged.is_empty(), "at rest nothing is logged: {logged:?}");
        // Pulled past the start: the frame moves nothing and is logged for the band.
        l.at = 0.0;
        l.s.laid(0.0);
        for time in [2000, 2017, 2034] {
            l.s.scroll(-30.0, ScrollSource::Finger, time, false);
            l.frame();
        }
        l.s.scroll(-30.0, ScrollSource::Finger, 2051, false);
        let (logged, ..) = l.frame();
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert_eq!(logged[0].field("moved"), 0.0);
        assert!(logged[0].field("over") < 0.0, "drawn past the start: {:?}", logged[0]);
    }

    // T38: a scroller's key and the hint it puts; `reach` locally. With
    // the remote viewer's scene: client/scene.rs.

    const VIEW: RectF = RectF { x: 0.0, y: 60.0, w: 320.0, h: 200.0 };

    /// Locally an app lays out what is seen, as before: `reach` is the
    /// view itself, and recording hints alone (a scene whose daemon took
    /// presses) does not make it more.
    #[test]
    fn reach_local_is_view() {
        for view in [VIEW, RectF::new(10.0, 0.0, 300.0, 480.0), RectF::new(0.0, -40.0, 50.0, 0.0)] {
            assert_eq!(crate::reach(view), view, "locally reach is the view");
        }
        let (reached, _) = nova_paint::hint::record(|| crate::reach(VIEW));
        assert_eq!(reached, VIEW, "recording hints is not the viewer scrolling the window");
    }

    /// While hints are recorded, a keyed scroller puts `Scroll{key, axis,
    /// range, view, laid, max, serial, stiff}`: `laid` the offset last
    /// handed to `laid`, `stiff` its own (a picture panned), `serial` 0
    /// before the viewer scrolled it. One without a key says nothing (the
    /// viewer could not name it back), and nothing goes outside a record.
    #[test]
    fn a_keyed_scroller_puts_its_scroll_hint() {
        use nova_paint::hint::{self, Hint};
        let mut files = Scroller::default().keyed("files");
        files.laid(120.0);
        let mut pan = Scroller::stiff().keyed(String::from("pan-x"));
        pan.laid(40.0);
        let mut bare = Scroller::default();
        bare.laid(10.0);
        files.hint(Axis::Vertical, (3, 40), VIEW, 900.0);
        let ((), hints) = hint::record(|| {
            files.hint(Axis::Vertical, (3, 40), VIEW, 900.0);
            pan.hint(Axis::Horizontal, (40, 41), VIEW, 600.0);
            bare.hint(Axis::Vertical, (0, 2), VIEW, 50.0);
        });
        let files = Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (3, 40), view: VIEW, laid: 120.0, max: 900.0, serial: 0, stiff: false };
        let pan = Hint::Scroll { key: "pan-x".into(), axis: Axis::Horizontal, range: (40, 41), view: VIEW, laid: 40.0, max: 600.0, serial: 0, stiff: true };
        assert_eq!(hints, [files, pan], "a hint of each keyed scroller, in order, none for the one without a key or outside the record");
    }
}
