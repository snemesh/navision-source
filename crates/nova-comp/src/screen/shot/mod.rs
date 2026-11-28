// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Screenshots as a Mac takes them: ⇧⊞3 takes every screen, ⇧⊞4 an area
//! dragged out with the pointer (Space: a window), ⇧⊞5 opens the panel
//! with the three modes and the options (Print and ⇧Print too). A capture
//! flashes, is saved as a PNG ([`files`]), goes to the clipboard and
//! leaves a thumbnail in the corner for a few seconds; a click on it opens
//! the file. The same picker answers the screen-sharing portal: `pick` on
//! the control socket, which `nova-ctl pick --portal` asks for on behalf
//! of xdg-desktop-portal-wlr.
//!
//! The overlay is drawn over each frame but kept out of its scene
//! ([`crate::render::overlay_elements`]): no capture ever shows it.

mod clip;
mod drag;
mod loupe;
mod picker;
mod pointer;
mod press;
mod take;
mod text;
mod thumb;
mod trash;
mod view;

pub use nova_screenshot::{files, geometry};
pub use trash::Bin;

use crate::{
    screen::capture::{self, Captured, Failure, Source},
    handlers::Clip,
    render::Pointed,
    state::NovaState,
};
use nova_anim::RectF;
use nova_core::{OutputId, Rect, WindowId};
use nova_ipc::Message;
use nova_shell_ui::shot::{AreaDrag as Drag, ThumbMotion};
use nova_shell_ui::{thumb_card, thumb_picture, PickerView, ShotHit, ShotKind, ShotMode, ShotView, ThumbView, WindowPick, SHOT_TIMERS, THUMB_PICTURE_RADIUS};
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    input::pointer::CursorImageStatus,
    reexports::calloop::channel,
    utils::{Logical, Point, Transform},
    wayland::selection::data_device::set_data_device_selection,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// a client that asks (`Draws.shot`) draws the overlay itself, runs its
/// countdown and its flash on its own clock and leads a selection under its
/// own pointer ([`from_client`]).
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "shot" };

const THUMB_STAY: Duration = Duration::from_secs(5);
/// After the pointer leaves it, the thumbnail stays at least this long.
const THUMB_LINGER: Duration = Duration::from_secs(2);
use geometry::AREA_MIN;
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// What a capture takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Take {
    Output(OutputId),
    /// A part of an output, in the shared logical space.
    Region(OutputId, Rect),
    /// A window with its frame on transparency, as on a Mac; `shadow`:
    /// and its shadow (Alt at the click leaves it out).
    Window { id: WindowId, shadow: bool },
}

/// The area a Remote Navision client let go of on the overlay it draws
/// itself (`Input::ShotArea`), in the points of its screen, as the shared
/// logical space has it on `screen` and kept on it; `None`, warned, for an
/// area that is no number or has nothing on the screen (a broken client):
/// nothing is taken.
pub(crate) fn from_client(screen: Rect, area: RectF) -> Option<Rect> {
    let numbers = [area.x, area.y, area.w, area.h].iter().all(|v| v.is_finite());
    let (x0, y0) = (area.x.max(0.0), area.y.max(0.0));
    let (x1, y1) = ((area.x + area.w).min(screen.w), (area.y + area.h).min(screen.h));
    if !numbers || area.w < 1.0 || area.h < 1.0 || x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        tracing::warn!(?screen, ?area, "screenshot: the client's area has nothing on its screen; nothing is taken");
        return None;
    }
    Some(Rect::new(screen.x + x0, screen.y + y0, x1 - x0, y1 - y0))
}

/// The picker on screen.
pub struct Picker {
    pub kind: ShotKind,
    pub mode: ShotMode,
    /// The selection, in the shared logical space: on one output.
    pub area: Option<(OutputId, Rect)>,
    /// Window mode: the window under the pointer.
    pub window: Option<WindowId>,
    /// The output the panel stands on.
    pub output: OutputId,
    /// The control socket's client that waits for the picker's answer: the
    /// share picker's, or an agent's capture (`pick_shot`).
    client: Option<u64>,
    /// What the agent asks the user, instead of the usual hint.
    pub hint: Option<String>,
    /// Longest side of the picture the agent gets back.
    max_size: Option<u32>,
    drag: Option<Drag>,
    /// Where the pointer was when the picker opened, and what it showed:
    /// a capture with the pointer shows it there (point, then shoot);
    /// `None` while it was hidden.
    pointed: Option<Pointed>,
    /// ⇧⊞2: what is picked is read for its text, not saved.
    text: bool,
    /// The mode records a video ([`crate::screen::screencast`]): the screen or the area.
    pub record: bool,
}

struct Flash {
    output: OutputId,
    /// What the capture took, in the output's own coordinates.
    rect: Rect,
    start: Instant,
}

/// The card a capture leaves in the corner.
pub struct Thumb {
    pub output: OutputId,
    pub path: PathBuf,
    pub picture: MemoryRenderBuffer,
    /// The picture's size in pixels.
    pub px: (u32, u32),
    /// The capture's.
    pub image: (u32, u32),
    pub hover: bool,
    /// «Копировать» was pressed on it.
    pub copied: bool,
    /// Its menu is open (a right click): it stays while it is.
    pub menu: bool,
    shown: Instant,
    /// It leaves then, unless hovered.
    until: Instant,
    leaving: Option<Instant>,
}

impl Thumb {
    /// Where it is on its way `now`, on the clock of motion.
    fn motion(&self, now: Instant) -> ThumbMotion {
        match self.leaving {
            Some(l) => ThumbMotion::Out(nova_anim::clock::between(l, now)),
            None => ThumbMotion::In(nova_anim::clock::between(self.shown, now)),
        }
    }
}

/// A timed capture (⇧⊞5 with the timer on).
struct Countdown {
    take: Take,
    output: OutputId,
    /// The whole delay, for the ring of what is left.
    total: Duration,
    until: Instant,
    /// The seconds on screen.
    shown: u32,
    /// A screen recording starts at the end, not a shot.
    record: bool,
}

impl Countdown {
    /// How much of the delay went by `now`, on the real clock.
    fn elapsed(&self, now: Instant) -> Duration {
        self.total.saturating_sub(self.until.saturating_duration_since(now))
    }
}

/// A capture on its way to the disk: whether it goes to the clipboard and
/// the thumbnail (of several screens, the one the user works on).
struct Pending {
    output: OutputId,
    primary: bool,
    /// A client of the control socket waits for it (an agent's
    /// `pick_shot`), with the longest side of the picture it gets.
    reply: Option<(u64, u32)>,
}

/// The picture an agent gets back unless it asks for another size.
const REPLY_SIZE: u32 = 1280;

#[derive(Default)]
pub struct Shots {
    picker: Option<Picker>,
    /// A picked capture is on its way: what the pointer was over stays lit
    /// until it is drawn ([`NovaState::shot_holds_hover`]).
    held: bool,
    countdown: Option<Countdown>,
    flashes: Vec<Flash>,
    thumb: Option<Thumb>,
    /// A press went to the thumbnail: so does its release.
    thumb_pressed: bool,
    /// Where a press on the thumbnail went down: a click opens it, a
    /// drag carries it into an app.
    thumb_press: Option<(f64, f64)>,
    /// The thumbnail is being dragged ([`drag`]).
    dragging: Option<drag::Dragging>,
    /// The overlay's button under the pointer: it lights up and says what it does.
    hot: Option<ShotHit>,
    /// The panel's glass buttons held down or springing back ([`press`]).
    presses: press::ShotPresses,
    /// Outcomes of files thrown away ([`trash`]); made with the first one.
    trashed: Option<channel::Sender<trash::Trashed>>,
    /// Where thrown-away screenshots go; the XDG trash unless set.
    bin: Option<Arc<dyn Bin>>,
    /// The last selection and the panel's last mode, offered again.
    last_area: Option<(OutputId, Rect)>,
    last_mode: Option<ShotMode>,
    last_record: bool,
    /// The button handled now is a Remote Navision client's pointer's
    /// ([`NovaState::shot_client_button`]).
    by_client: bool,
    /// That client draws the overlay itself (as it told with the button).
    drawn_there: bool,
    /// The overlay's buttons as each output last drew them, in its own
    /// coordinates (set while drawing: [`crate::render::overlay_elements`]).
    hits: RefCell<HashMap<OutputId, Vec<(RectF, ShotHit)>>>,
    saved: Option<channel::Sender<files::Saved>>,
    /// Files read for the clipboard ([`clip`]).
    loaded: Option<channel::Sender<clip::Loaded>>,
    pending: HashMap<u64, Pending>,
    next_job: u64,
    /// The pixels the area picker's loupe magnifies ([`loupe`]).
    loupe: loupe::Loupe,
    /// What reading text says ([`text`]); made with the first reading.
    texts: Option<channel::Sender<text::TextNews>>,
    /// Installing text recognition was refused: not asked again this session.
    ocr_refused: bool,
}

impl Shots {
    /// The thumbnail of the last screenshot, while it shows.
    pub fn thumb(&self) -> Option<&Thumb> {
        self.thumb.as_ref()
    }

    /// The overlay's buttons as `output` drew them now; `None`: it draws no
    /// overlay. Drawing takes `&NovaState`, hence the cell.
    pub fn drawn(&self, output: OutputId, hits: Option<Vec<(RectF, ShotHit)>>) {
        let mut all = self.hits.borrow_mut();
        match hits {
            Some(hits) => all.insert(output, hits),
            None => all.remove(&output),
        };
    }

    /// A screenshot is under way: the picker is up, a timer counts down or
    /// a capture is on its way to the disk.
    pub fn busy(&self) -> bool {
        self.picker.is_some() || self.countdown.is_some() || !self.pending.is_empty()
    }
}

impl NovaState {
    /// For a client that runs them itself: the countdown on `output`, its
    /// whole delay and when it started, and when its last flash went off.
    pub(crate) fn shot_started(&self, output: OutputId) -> (Option<(Duration, Instant)>, Option<Instant>) {
        let countdown = self.shot.countdown.as_ref().filter(|c| c.output == output).map(|c| (c.total, c.until.checked_sub(c.total).unwrap_or(c.until)));
        let flash = self.shot.flashes.iter().rev().find(|f| f.output == output).map(|f| f.start);
        (countdown, flash)
    }

    /// For a client that leads the selection itself: the last area taken
    /// on `output`, in its own points.
    pub(crate) fn shot_last_area(&self, output: OutputId) -> Option<RectF> {
        let (o, r) = self.shot.last_area.filter(|(o, _)| *o == output)?;
        let s = self.wm.screen(o);
        Some(RectF::new(r.x - s.x, r.y - s.y, r.w, r.h))
    }

    /// The worker's answers come back through the event loop.
    pub fn start_shots(&mut self) {
        let (sender, saved) = channel::channel();
        let inserted = self.loop_handle.insert_source(saved, |event, _, state| {
            if let channel::Event::Msg(saved) = event {
                state.shot_saved(saved);
            }
        });
        match inserted {
            Ok(_) => self.shot.saved = Some(sender),
            Err(err) => tracing::warn!(error = %err.error, "screenshots cannot be saved"),
        }
        let (sender, loaded) = channel::channel();
        let inserted = self.loop_handle.insert_source(loaded, |event, _, state| {
            if let channel::Event::Msg(loaded) = event {
                state.shot_loaded(loaded);
            }
        });
        match inserted {
            Ok(_) => self.shot.loaded = Some(sender),
            Err(err) => tracing::warn!(error = %err.error, "pictures cannot be copied"),
        }
    }
}

#[cfg(test)]
mod tests {
    use nova_anim::RectF;
    use nova_shell_ui::shot::{countdown_at, flash_alpha, flash_over, AreaDrag, Released, ThumbMotion};
    use nova_shell_ui::{build_shot, handle_points, thumb_card, thumb_travel, CountdownView, Measure, PickerView, RecSound, ShellInput, ShotKind, ShotMode, ShotScene, ShotView, ThumbView};
    use std::time::{Duration, Instant};

    // What the overlay was made of before its automaton moved to
    // nova-shell-ui: the numbers of view.rs and pointer.rs, and the
    // picker's rectangles of nova-screenshot's geometry, as they were,
    // copied here so the overlay is checked against them for good.

    const AREA_MIN: f32 = 8.0;

    fn clamp_point((x, y): (f64, f64), s: RectF) -> (f64, f64) {
        (x.clamp(s.x as f64, (s.x + s.w) as f64), y.clamp(s.y as f64, (s.y + s.h) as f64))
    }

    fn between(a: (f64, f64), b: (f64, f64)) -> RectF {
        let (x0, x1) = (a.0.min(b.0).round() as f32, a.0.max(b.0).round() as f32);
        let (y0, y1) = (a.1.min(b.1).round() as f32, a.1.max(b.1).round() as f32);
        RectF::new(x0, y0, x1 - x0, y1 - y0)
    }

    fn moved_within(r: RectF, dx: f32, dy: f32, s: RectF) -> RectF {
        let x = (r.x + dx).round().clamp(s.x, (s.x + s.w - r.w).max(s.x));
        let y = (r.y + dy).round().clamp(s.y, (s.y + s.h - r.h).max(s.y));
        RectF::new(x, y, r.w, r.h)
    }

    fn resized(r: RectF, index: usize, to: (f32, f32)) -> RectF {
        let (mut x0, mut y0, mut x1, mut y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
        let (left, top, right, bottom) = match index {
            0 => (true, true, false, false),
            1 => (false, true, false, false),
            2 => (false, true, true, false),
            3 => (false, false, true, false),
            4 => (false, false, true, true),
            5 => (false, false, false, true),
            6 => (true, false, false, true),
            _ => (true, false, false, false),
        };
        let (tx, ty) = (to.0.round(), to.1.round());
        if left {
            x0 = tx.min(x1 - AREA_MIN);
        }
        if right {
            x1 = tx.max(x0 + AREA_MIN);
        }
        if top {
            y0 = ty.min(y1 - AREA_MIN);
        }
        if bottom {
            y1 = ty.max(y0 + AREA_MIN);
        }
        RectF::new(x0, y0, x1 - x0, y1 - y0)
    }

    const OLD_FLASH: Duration = Duration::from_millis(320);
    const OLD_THUMB_IN: Duration = Duration::from_millis(260);
    const OLD_THUMB_OUT: Duration = Duration::from_millis(220);

    fn old_flash(start: Instant, now: Instant) -> Option<f32> {
        if nova_anim::clock::ago(start, now) >= OLD_FLASH {
            return None;
        }
        let t = (nova_anim::clock::between(start, now) / OLD_FLASH.as_secs_f32()).clamp(0.0, 1.0);
        Some(0.6 * (1.0 - t) * (1.0 - t))
    }

    fn old_thumb_x(card: RectF, shown: Instant, leaving: Option<Instant>, now: Instant) -> Option<f32> {
        let ease_out = |t: f32| 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3);
        let ease_in = |t: f32| t.clamp(0.0, 1.0).powi(2);
        if leaving.is_some_and(|l| nova_anim::clock::ago(l, now) >= OLD_THUMB_OUT) {
            return None;
        }
        let travel = thumb_travel(card);
        let off = match leaving {
            Some(l) => travel * ease_in(nova_anim::clock::between(l, now) / OLD_THUMB_OUT.as_secs_f32()),
            None => travel * (1.0 - ease_out(nova_anim::clock::between(shown, now) / OLD_THUMB_IN.as_secs_f32())),
        };
        Some(card.x + off)
    }

    fn old_countdown(total: Duration, until: Instant, now: Instant, target: Option<(RectF, f32)>) -> CountdownView {
        let left = until.saturating_duration_since(now);
        let seconds = left.as_secs() as u32 + u32::from(left.subsec_nanos() > 0);
        CountdownView { seconds, left: seconds as f32 / total.as_secs().max(1) as f32, target }
    }

    /// pointer.rs's drag: what a press starts…
    fn old_press(kind: ShotKind, area: Option<RectF>, at: (f64, f64)) -> (AreaDrag, Option<RectF>) {
        let (x, y) = (at.0 as f32, at.1 as f32);
        let drag = match area.filter(|_| kind == ShotKind::Panel) {
            Some(r) => match handle_points(r).iter().position(|(hx, hy)| (hx - x).abs() <= 10.0 && (hy - y).abs() <= 10.0) {
                Some(index) => AreaDrag::Handle { index, start: r },
                None if r.contains((x, y)) => AreaDrag::Move { from: at, start: r },
                None => AreaDrag::New { from: at, started: false },
            },
            _ => AreaDrag::New { from: at, started: false },
        };
        (drag, if kind == ShotKind::Quick { None } else { area })
    }

    /// …where the selection goes with the pointer…
    fn old_follow(drag: &mut AreaDrag, area: Option<RectF>, at: (f64, f64), s: RectF) -> Option<RectF> {
        match drag {
            AreaDrag::New { from, started } => {
                let to = clamp_point(at, s);
                *started |= (to.0 - from.0).abs().max((to.1 - from.1).abs()) >= 4.0;
                if *started { Some(between(*from, to)) } else { area }
            }
            AreaDrag::Move { from, start } => area.map(|_| moved_within(*start, (at.0 - from.0) as f32, (at.1 - from.1) as f32, s)),
            AreaDrag::Handle { index, start } => area.map(|_| {
                let to = clamp_point(at, s);
                resized(*start, *index, (to.0 as f32, to.1 as f32))
            }),
        }
    }

    /// …and what letting go leaves.
    fn old_release(drag: AreaDrag, kind: ShotKind, area: Option<RectF>, fallback: RectF) -> Released {
        let started = matches!(drag, AreaDrag::New { started: true, .. });
        match (kind, started, area) {
            (ShotKind::Quick, true, Some(r)) if r.w >= 1.0 && r.h >= 1.0 => Released::Take(r),
            (ShotKind::Quick, true, Some(_)) => Released::Area(None),
            (ShotKind::Quick, _, _) => Released::Area(area),
            (_, true, Some(r)) if r.w < AREA_MIN || r.h < AREA_MIN => Released::Area(Some(fallback)),
            _ => Released::Area(area),
        }
    }

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.6
        }
    }

    fn draw(view: &ShotView<'_>) -> ShotScene {
        let theme = nova_theme::Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap();
        let input = ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), &theme, nova_theme::Mode::Light, false);
        build_shot(&input, view, &mut Mono)
    }

    fn picker(kind: ShotKind, area: Option<RectF>, area_px: (i32, i32)) -> PickerView<'static> {
        PickerView {
            kind,
            mode: ShotMode::Area,
            area,
            area_px,
            handles: kind == ShotKind::Panel,
            window: None,
            here: true,
            toolbar: true,
            cursor: false,
            timer: 3,
            output_name: "HDMI-A-1",
            hint: None,
            hot: None,
            pressed: Vec::new(),
            loupe: None,
            text: false,
            record: false,
            sound: RecSound::Off,
        }
    }

    /// The overlay drawn from the automaton and as it was drawn before, at
    /// each moment of each scene: picking an area, the countdown, the flash,
    /// the thumbnail at its start, middle and end.
    #[test]
    fn overlay_unchanged() {
        let screen = RectF::new(0.0, 0.0, 1920.0, 1080.0);
        // The panel's first selection: the middle of the screen.
        let area = RectF::new(480.0, 270.0, 960.0, 540.0);
        let mut seen = 0;
        let mut same = |name: &str, now: ShotView<'_>, before: ShotView<'_>| {
            assert_eq!(draw(&now), draw(&before), "{name}");
            seen += 1;
        };

        // Picking: the panel's selection by its corner, ⇧⊞4's dragged out
        // past the screen's edge, a sliver on the panel, a move.
        let fallback = RectF::new(10.0, 20.0, 300.0, 200.0);
        type Gesture = (&'static str, ShotKind, (f64, f64), &'static [(f64, f64)]);
        let gestures: [Gesture; 5] = [
            ("panel corner", ShotKind::Panel, (1449.0, 819.0), &[(1500.0, 850.0), (1600.4, 900.0)]),
            ("panel move", ShotKind::Panel, (800.0, 500.0), &[(900.0, 550.0), (5000.0, 5000.0)]),
            ("panel sliver", ShotKind::Panel, (100.0, 100.0), &[(103.0, 101.0), (105.0, 103.0)]),
            ("quick new", ShotKind::Quick, (100.0, 100.0), &[(103.0, 102.0), (300.4, 250.6), (2500.0, 1200.0)]),
            ("quick line", ShotKind::Quick, (100.0, 100.0), &[(105.0, 100.0)]),
        ];
        for (name, kind, at, path) in gestures {
            let (mut drag, mut a) = AreaDrag::press(kind, Some(area), at);
            let (mut old, mut b) = old_press(kind, Some(area), at);
            assert_eq!((drag, a), (old, b), "{name}: the press");
            for &to in path {
                a = drag.follow(a, to, screen);
                b = old_follow(&mut old, b, to, screen);
                assert_eq!((drag, a), (old, b), "{name}: at {to:?}");
                let px = b.map_or((0, 0), |r| (r.w as i32, r.h as i32));
                same(&format!("{name} at {to:?}"), ShotView { picker: Some(picker(kind, a, px)), ..Default::default() }, ShotView { picker: Some(picker(kind, b, px)), ..Default::default() });
            }
            assert_eq!(drag.release(kind, a, fallback), old_release(old, kind, b, fallback), "{name}: let go");
        }

        // A 3 s countdown over the selection: its start, middle, last second, end.
        let t0 = Instant::now();
        let total = Duration::from_secs(3);
        let target = Some((area, 0.0));
        for ms in [0, 1500, 2999, 3000] {
            let now = t0 + Duration::from_millis(ms);
            let cd = countdown_at(total, now - t0, target);
            same(&format!("countdown {ms} ms"), ShotView { countdown: Some(cd), ..Default::default() }, ShotView { countdown: Some(old_countdown(total, t0 + total, now, target)), ..Default::default() });
        }

        // The flash of the selection taken.
        for ms in [0, 160, 319, 320] {
            let now = t0 + Duration::from_millis(ms);
            let t = nova_anim::clock::between(t0, now);
            let flash = (!flash_over(t)).then(|| (area, flash_alpha(t)));
            same(&format!("flash {ms} ms"), ShotView { flash, ..Default::default() }, ShotView { flash: old_flash(t0, now).map(|a| (area, a)), ..Default::default() });
        }

        // The thumbnail sliding in and, five seconds on, out.
        let card = thumb_card(RectF::new(0.0, 0.0, 1920.0, 1080.0), (1920, 1080));
        let thumb = |x: Option<f32>| x.map(|x| ThumbView { rect: RectF::new(x, card.y, card.w, card.h), hover: false, copied: false, ghost: false, hot: None, menu: false });
        let leaving = t0 + Duration::from_secs(5);
        let moments = [(None, 0), (None, 130), (None, 260), (Some(leaving), 0), (Some(leaving), 110), (Some(leaving), 220)];
        for (left, ms) in moments {
            let now = left.unwrap_or(t0) + Duration::from_millis(ms);
            let m = match left {
                Some(l) => ThumbMotion::Out(nova_anim::clock::between(l, now)),
                None => ThumbMotion::In(nova_anim::clock::between(t0, now)),
            };
            let x = (!m.gone()).then(|| m.rect(card).x);
            same(&format!("thumb {} {ms} ms", if left.is_some() { "out" } else { "in" }), ShotView { thumb: thumb(x), ..Default::default() }, ShotView { thumb: thumb(old_thumb_x(card, t0, left, now)), ..Default::default() });
        }
        assert_eq!(seen, 10 + 4 + 4 + 6, "every scene was drawn");
    }

    // T42: a client that draws the overlay itself tells the server the
    // area it let go of; the server takes it on the screen it came from.

    /// The logs `f` writes, every level (as `backend::remote::input`'s tests).
    fn logs(f: impl FnOnce()) -> String {
        use std::sync::{Arc, Mutex};
        #[derive(Clone)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        // tracing caches each callsite's interest for the process: a global
        // default that wants everything keeps it from caching "never".
        static QUIET_DEFAULT: std::sync::Once = std::sync::Once::new();
        QUIET_DEFAULT.call_once(|| {
            let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());
        });
        let buf = Buf(Arc::new(Mutex::new(Vec::new())));
        let writer = buf.clone();
        let subscriber = tracing_subscriber::fmt().with_writer(move || writer.clone()).with_ansi(false).with_max_level(tracing::Level::TRACE).finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            f()
        });
        let out = buf.0.lock().unwrap().clone();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn t42_the_overlay_is_drawn_by_the_client() {
        use crate::backend::remote::registry::OnClient;
        assert_eq!(super::ON_CLIENT, OnClient::Shared { flag: "shot" }, "the overlay moves on the client's clock, asked by Draws.shot");
    }

    #[test]
    fn t42_the_clients_area_is_taken_on_its_screen() {
        // The second monitor, right of a 1920 points wide first one.
        let screen = RectF::new(1920.0, 0.0, 1280.0, 800.0);
        let cases = [
            ("dragged out", RectF::new(100.0, 100.0, 200.0, 151.0), RectF::new(2020.0, 100.0, 200.0, 151.0)),
            ("the whole screen", RectF::new(0.0, 0.0, 1280.0, 800.0), screen),
            ("past its right and bottom edges", RectF::new(1200.0, 700.0, 500.0, 500.0), RectF::new(3120.0, 700.0, 80.0, 100.0)),
            ("past its left and top edges", RectF::new(-50.0, -20.0, 150.0, 120.0), RectF::new(1920.0, 0.0, 100.0, 100.0)),
        ];
        for (name, area, taken) in cases {
            let mut got = None;
            let said = logs(|| got = super::from_client(screen, area));
            assert_eq!(got, Some(taken), "{name}");
            assert!(!said.contains("WARN"), "{name}: a good area is no warning: {said}");
        }
    }

    #[test]
    fn t42_a_broken_area_from_the_client_takes_nothing_and_says_so() {
        let screen = RectF::new(1920.0, 0.0, 1280.0, 800.0);
        let cases = [
            ("off the screen", RectF::new(1500.0, 900.0, 100.0, 100.0)),
            ("left of it", RectF::new(-300.0, 10.0, 100.0, 100.0)),
            ("no width", RectF::new(100.0, 100.0, 0.0, 50.0)),
            ("a sliver under a point", RectF::new(100.0, 100.0, 0.5, 50.0)),
            ("turned inside out", RectF::new(300.0, 300.0, -100.0, -100.0)),
            ("not a number", RectF::new(f32::NAN, 100.0, 100.0, 100.0)),
            ("endless", RectF::new(0.0, 0.0, f32::INFINITY, 100.0)),
        ];
        for (name, area) in cases {
            let mut got = Some(RectF::default());
            let said = logs(|| got = super::from_client(screen, area));
            assert_eq!(got, None, "{name}: nothing is taken");
            assert!(said.contains("WARN"), "{name}: the client's broken area is warned: {said:?}");
        }
    }

    // T42b (3): while a client draws the overlay, the selection the
    // server's own mouse drags out on its monitor is the server's, as
    // without a client; only the client's pointer leads one on the client.
    #[test]
    fn t42b_the_servers_own_mouse_picks_an_area_while_a_client_draws_the_overlay() {
        use super::pointer::client_leads_area;
        assert!(client_leads_area(true, true), "the client's pointer: the client leads the selection");
        assert!(!client_leads_area(true, false), "the server's own mouse: the server leads it, though a client draws the overlay");
        assert!(!client_leads_area(false, false), "no client draws it: the server leads it");
        assert!(!client_leads_area(false, true), "a client that does not draw it: the server leads it");
    }

    /// A file's text before its tests.
    fn code(text: &'static str) -> &'static str {
        text.split("#[cfg(test)]").next().unwrap_or(text)
    }

    /// The compositor calls the automaton of nova-shell-ui: it keeps no
    /// numbers or easing of its own for the overlay.
    #[test]
    fn the_overlay_runs_on_the_shared_automaton() {
        let files = [
            ("mod.rs", code(include_str!("mod.rs"))),
            ("view.rs", code(include_str!("view.rs"))),
            ("pointer.rs", code(include_str!("pointer.rs"))),
        ];
        let copies = [
            ("mod.rs", "Duration::from_millis(320)"),
            ("mod.rs", "Duration::from_millis(260)"),
            ("mod.rs", "Duration::from_millis(220)"),
            ("mod.rs", "const DRAG_MIN"),
            ("mod.rs", "const HANDLE_REACH"),
            ("mod.rs", "Handle { index: usize, start: Rect }"),
            ("view.rs", "fn ease_out"),
            ("view.rs", "fn ease_in"),
            ("view.rs", "fn seconds_left"),
            ("view.rs", "0.6 * (1.0 - t)"),
            ("pointer.rs", "moved_within("),
            ("pointer.rs", "resized(*start"),
            ("pointer.rs", "between(*from"),
        ];
        let kept: Vec<String> = copies.iter().filter(|(f, needle)| files.iter().any(|(n, text)| n == f && text.contains(needle))).map(|(f, needle)| format!("{f}: {needle}")).collect();
        assert!(kept.is_empty(), "the overlay's own copy is still here: {kept:?}");
    }
}
