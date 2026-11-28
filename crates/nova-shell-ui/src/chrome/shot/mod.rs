// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshot overlay of one output, as on a Mac: what ⇧⊞4 and ⇧⊞5
//! put over the screen, the countdown of a timed capture, the flash of a
//! capture and the thumbnail it leaves in the corner. The picker of the
//! screen-sharing portal is the same overlay with two modes.
//!
//! Each part is a module of its own: the picker over the screen
//! ([`picker`]), what it expects or what an agent asks on top ([`ask`]),
//! the panel of ⇧⊞5 and the share bar ([`bar`]), the countdown
//! ([`countdown`]), the thumbnail ([`thumb`]) and its menu ([`menu`]), the
//! caption of a hovered button ([`tip`]) and the loupe beside the
//! crosshair ([`loupe`]). This module holds what they
//! share and puts the scene together.
//!
//! The compositor draws it over the frame but keeps it out of the frame's
//! scene, so no capture ever shows it. The thumbnail's picture is the
//! compositor's to draw, between [`ShotScene::below`] and [`ShotScene::above`],
//! and so are the loupe's pixels.

mod ask;
mod bar;
mod countdown;
mod loupe;
mod menu;
mod picker;
mod thumb;
mod tip;

pub use countdown::{countdown_at, countdown_due, seconds_left, CountdownView};
pub use loupe::{LoupeView, LOUPE, LOUPE_CELLS, LOUPE_RADIUS};
pub use picker::{handle_points, AreaDrag, Released, WindowPick, DRAG_MIN, HANDLE_REACH};
pub use thumb::{thumb_card, thumb_picture, thumb_travel, ThumbMotion, THUMB_IN, THUMB_OUT, THUMB_PICTURE_RADIUS};

use super::{Ctx, ShellInput};
use crate::Measure;
use nova_anim::RectF;
use nova_paint::{PlateStyle, Press, Prim};
use std::time::Duration;

/// What a capture takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotMode {
    Screen,
    Window,
    Area,
}

/// The sound of a screen recording the panel starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RecSound {
    #[default]
    Off,
    Mic,
    /// What the machine plays.
    System,
    Both,
}

impl RecSound {
    /// The one a click on the pill turns to.
    pub fn next(self) -> Self {
        match self {
            RecSound::Off => RecSound::Mic,
            RecSound::Mic => RecSound::System,
            RecSound::System => RecSound::Both,
            RecSound::Both => RecSound::Off,
        }
    }

    /// The pill's words.
    pub fn label(self) -> &'static str {
        match self {
            RecSound::Off => "Без звука",
            RecSound::Mic => "Микрофон",
            RecSound::System => "Звук системы",
            RecSound::Both => "Микрофон и система",
        }
    }
}

/// How long a capture's flash lasts.
pub const FLASH: Duration = Duration::from_millis(320);

/// The flash's opacity `t` seconds of motion after the capture (the
/// caller's clock, slowed down as its motion is): 0.6 at first, fading
/// with the square of what is left of [`FLASH`].
pub fn flash_alpha(t: f32) -> f32 {
    let t = (t / FLASH.as_secs_f32()).clamp(0.0, 1.0);
    0.6 * (1.0 - t) * (1.0 - t)
}

/// The flash is over `t` seconds of motion after the capture.
pub fn flash_over(t: f32) -> bool {
    t >= FLASH.as_secs_f32()
}

/// Which picker is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotKind {
    /// ⇧⊞4: drag out an area (Space: click a window); the capture follows at once.
    Quick,
    /// ⇧⊞5: the panel with the three modes, the two of a recording and the options.
    Panel,
    /// A program asks which monitor or window to share (the screen-sharing portal).
    Share,
}

/// Delays a timed capture offers, in seconds (0: none).
pub const SHOT_TIMERS: [u32; 3] = nova_settings::SHOT_TIMERS;

/// The picker as one output shows it. Rectangles are in the output's
/// logical coordinates.
pub struct PickerView<'a> {
    pub kind: ShotKind,
    pub mode: ShotMode,
    /// The selection, where it is on this output.
    pub area: Option<RectF>,
    /// Its size in physical pixels, for the label under it.
    pub area_px: (i32, i32),
    /// The selection can be moved and resized (the panel).
    pub handles: bool,
    /// Window mode: the window under the pointer.
    pub window: Option<WindowPick>,
    /// The pointer is on this output (screen mode takes the output under it).
    pub here: bool,
    /// The panel or the share bar stands on this output.
    pub toolbar: bool,
    /// The panel's options: draw the pointer, seconds before the capture.
    pub cursor: bool,
    pub timer: u32,
    /// The monitor's name, shown in screen mode.
    pub output_name: &'a str,
    /// What a program asks the user to capture (an agent's `pick_shot`),
    /// in place of the usual hint.
    pub hint: Option<&'a str>,
    /// The panel's button under the pointer: it lights up and says what it does.
    pub hot: Option<ShotHit>,
    /// The panel's glass buttons held down or springing back (close and
    /// «Снять»), as the shell's are.
    pub pressed: Vec<(ShotHit, Press)>,
    /// The pixels under the crosshair, magnified beside it (picking an area).
    pub loupe: Option<LoupeView>,
    /// The area's text is what is taken (⇧⊞2), not its picture.
    pub text: bool,
    /// The mode records a video of the screen or the area, not a picture.
    pub record: bool,
    /// A recording's sound.
    pub sound: RecSound,
}

impl PickerView<'_> {
    /// How the panel's button `hit` is pressed now.
    pub fn press(&self, hit: ShotHit) -> Press {
        self.pressed.iter().find(|(h, _)| *h == hit).map_or(Press::REST, |(_, p)| *p)
    }
}

/// The card a capture leaves in the corner, where it is now (it slides,
/// or follows the pointer while it is dragged).
pub struct ThumbView {
    pub rect: RectF,
    pub hover: bool,
    /// «Копировать» was pressed: its button shows a tick.
    pub copied: bool,
    /// Dragged into an app: drawn under the pointer, taking no clicks.
    pub ghost: bool,
    /// Its button or menu line under the pointer.
    pub hot: Option<ShotHit>,
    /// Its menu is open (a right click).
    pub menu: bool,
}

/// Everything of the overlay on one output.
#[derive(Default)]
pub struct ShotView<'a> {
    pub picker: Option<PickerView<'a>>,
    /// A timed capture counting down, on the output it will take.
    pub countdown: Option<CountdownView>,
    /// What a capture just took, and the flash's opacity.
    pub flash: Option<(RectF, f32)>,
    pub thumb: Option<ThumbView>,
}

/// What a click on the overlay does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotHit {
    Mode(ShotMode),
    /// Record a video of the screen or of the area.
    Record(ShotMode),
    /// The next [`RecSound`].
    Sound,
    /// Draw the pointer on captures, or not.
    Cursor,
    /// The next delay of [`SHOT_TIMERS`].
    Timer,
    Capture,
    Close,
    /// The panel itself: the click goes nowhere.
    Bar,
    Thumb,
    ThumbClose,
    /// The thumbnail's buttons: open in «Разметка», copy, the AI arrow.
    ThumbEdit,
    ThumbCopy,
    ThumbAi,
    /// The thumbnail's menu: its text to the clipboard, the file in Files,
    /// into the trash; the menu itself.
    ThumbText,
    ThumbReveal,
    ThumbTrash,
    ThumbMenu,
}

impl ShotHit {
    /// One of the thumbnail's own: over it the thumbnail counts as hovered.
    pub fn on_thumb(self) -> bool {
        matches!(self, ShotHit::Thumb | ShotHit::ThumbClose | ShotHit::ThumbEdit | ShotHit::ThumbCopy | ShotHit::ThumbAi | ShotHit::ThumbText | ShotHit::ThumbReveal | ShotHit::ThumbTrash | ShotHit::ThumbMenu)
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ShotScene {
    /// Under the thumbnail's picture, back to front.
    pub below: Vec<Prim>,
    /// Over it.
    pub above: Vec<Prim>,
    /// Topmost first.
    pub hits: Vec<(RectF, ShotHit)>,
    /// Where the thumbnail's picture goes.
    pub picture: Option<RectF>,
    /// Where the loupe's magnified pixels go, over everything above, and
    /// what goes under and over them.
    pub loupe: Option<RectF>,
    pub under_loupe: Vec<Prim>,
    pub over_loupe: Vec<Prim>,
}

impl ShotScene {
    pub fn hit(&self, x: f32, y: f32) -> Option<ShotHit> {
        self.hits.iter().find(|(r, _)| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h).map(|(_, h)| *h)
    }
}

/// Lay out the overlay of one output.
pub fn build_shot(input: &ShellInput<'_>, view: &ShotView<'_>, m: &mut dyn Measure) -> ShotScene {
    let mut c = Ctx::new(input);
    let mut hits: Vec<(RectF, ShotHit)> = Vec::new();
    if let Some(p) = &view.picker {
        picker::picker(&mut c, p, &mut hits, m);
    }
    if let Some(cd) = &view.countdown {
        countdown::countdown(&mut c, cd, m);
    }
    let mut picture = None;
    let mut split = c.prims.len();
    if let Some(t) = &view.thumb {
        picture = Some(thumb::card(&mut c, t, &mut hits));
        split = c.prims.len();
        thumb::over(&mut c, t, &mut hits, m);
    }
    if let Some((r, alpha)) = view.flash {
        let white = nova_theme::Color::rgba(1.0, 1.0, 1.0, alpha.clamp(0.0, 1.0));
        c.plate("shot-flash", r, PlateStyle::fill(0.0, white, white));
    }
    // Hits were pushed bottom to top.
    hits.reverse();
    let above = c.prims.split_off(split);
    let mut scene = ShotScene { below: c.prims, above, hits, picture, ..Default::default() };
    if let Some(l) = view.picker.as_ref().and_then(|p| p.loupe.as_ref()) {
        let mut c = Ctx::new(input);
        loupe::loupe(&mut c, l, &mut scene, m);
    }
    scene
}

#[cfg(test)]
pub(super) mod testkit {
    use super::*;
    use crate::chrome::ShellInput;
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};

    pub fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
    }

    pub struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.6
        }
    }

    pub fn input(theme: &Theme) -> ShellInput<'_> {
        ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), theme, Mode::Light, false)
    }

    pub fn picker(kind: ShotKind, mode: ShotMode) -> PickerView<'static> {
        PickerView {
            kind,
            mode,
            area: None,
            area_px: (0, 0),
            handles: false,
            window: None,
            here: true,
            toolbar: true,
            cursor: false,
            timer: 0,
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

    pub fn thumb(rect: RectF) -> ThumbView {
        ThumbView { rect, hover: true, copied: false, ghost: false, hot: None, menu: false }
    }

    /// The words drawn anywhere in the scene.
    pub fn texts(s: &ShotScene) -> Vec<String> {
        s.below.iter().chain(&s.above).filter_map(|p| match p {
            Prim::Text { text, .. } => Some(text.clone()),
            _ => None,
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;

    #[test]
    fn the_panel_offers_three_modes_and_share_two() {
        let theme = theme();
        let input = input(&theme);
        let modes = |s: &ShotScene| s.hits.iter().filter(|(_, h)| matches!(h, ShotHit::Mode(_))).count();
        let panel = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Panel, ShotMode::Area)), ..Default::default() }, &mut Mono);
        assert_eq!(modes(&panel), 3);
        assert!(panel.hits.iter().any(|(_, h)| *h == ShotHit::Timer) && panel.hits.iter().any(|(_, h)| *h == ShotHit::Capture));
        let share = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Share, ShotMode::Screen)), ..Default::default() }, &mut Mono);
        assert_eq!(modes(&share), 2);
        assert!(!share.hits.iter().any(|(_, h)| *h == ShotHit::Timer), "nothing to time when sharing");
        // ⇧⊞4 has no panel: the whole screen is the picker's.
        let quick = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Quick, ShotMode::Area)), ..Default::default() }, &mut Mono);
        assert!(quick.hits.is_empty());
    }

    #[test]
    fn the_panel_buttons_are_found_over_the_bar() {
        let theme = theme();
        let input = input(&theme);
        let scene = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Panel, ShotMode::Area)), ..Default::default() }, &mut Mono);
        let (capture, _) = scene.hits.iter().find(|(_, h)| *h == ShotHit::Capture).unwrap();
        assert_eq!(scene.hit(capture.x + 2.0, capture.y + 2.0), Some(ShotHit::Capture), "the button, not the bar under it");
        let (bar, _) = scene.hits.iter().find(|(_, h)| *h == ShotHit::Bar).unwrap();
        assert!(bar.y + bar.h < 1080.0 - theme.shell.dock_height, "over the dock");
        assert_eq!(scene.hit(10.0, 10.0), None);
    }

    /// The flash as the compositor faded it before the automaton moved
    /// here (nova-comp screen/shot/view.rs), spelt out.
    fn old_flash(t: f32) -> f32 {
        let t = (t / Duration::from_millis(320).as_secs_f32()).clamp(0.0, 1.0);
        0.6 * (1.0 - t) * (1.0 - t)
    }

    #[test]
    fn shot_the_flash_fades_in_320_ms_as_before() {
        assert_eq!(FLASH, Duration::from_millis(320));
        for t in [-0.05, 0.0, 0.01, 0.08, 0.16, 0.24, 0.3199, 0.32, 0.5] {
            assert_eq!(flash_alpha(t), old_flash(t), "{t}");
        }
        assert_eq!(flash_alpha(0.0), 0.6);
        assert!((flash_alpha(0.16) - 0.15).abs() < 1e-6, "half the time, a quarter of the light");
        assert_eq!(flash_alpha(0.32), 0.0);
        assert_eq!(flash_alpha(-0.05), 0.6, "before it starts, as at the start");
        assert_eq!(flash_alpha(2.0), 0.0);
    }

    #[test]
    fn shot_the_flash_is_over_after_320_ms() {
        assert!(!flash_over(0.0) && !flash_over(0.16) && !flash_over(0.3199));
        assert!(flash_over(FLASH.as_secs_f32()) && flash_over(1.0));
    }

    const AREA: RectF = RectF::new(480.0, 270.0, 960.0, 540.0);

    /// The overlay of each scene, its numbers once from the automaton and
    /// once as the compositor made them before (spelt out, or taken off the
    /// current code): selection, countdown, flash, thumbnail.
    fn scenes() -> Vec<(&'static str, ShotView<'static>, ShotView<'static>)> {
        let screen = RectF::new(0.0, 0.0, 1920.0, 1080.0);
        let mut out = Vec::new();
        // The panel's selection taken by its bottom right handle and dragged.
        let (mut drag, area) = AreaDrag::press(ShotKind::Panel, Some(AREA), (1440.0, 810.0));
        let area = drag.follow(area, (1600.4, 900.0), screen);
        let panel = |area| PickerView { area, area_px: (1120, 630), handles: true, ..picker(ShotKind::Panel, ShotMode::Area) };
        out.push(("selection", ShotView { picker: Some(panel(area)), ..Default::default() }, ShotView { picker: Some(panel(Some(RectF::new(480.0, 270.0, 1120.0, 630.0)))), ..Default::default() }));
        // ⇧⊞4 dragging out a new one.
        let (mut drag, area) = AreaDrag::press(ShotKind::Quick, None, (100.0, 100.0));
        let area = drag.follow(area, (300.4, 250.6), screen);
        let quick = |area| PickerView { area, area_px: (200, 151), ..picker(ShotKind::Quick, ShotMode::Area) };
        out.push(("new selection", ShotView { picker: Some(quick(area)), ..Default::default() }, ShotView { picker: Some(quick(Some(RectF::new(100.0, 100.0, 200.0, 151.0)))), ..Default::default() }));
        // The middle of a 3 s countdown over the selection.
        let target = Some((AREA, 0.0));
        out.push(("countdown 0", ShotView { countdown: Some(countdown_at(Duration::from_secs(3), Duration::ZERO, target)), ..Default::default() }, ShotView { countdown: Some(CountdownView { seconds: 3, left: 1.0, target }), ..Default::default() }));
        out.push(("countdown middle", ShotView { countdown: Some(countdown_at(Duration::from_secs(3), Duration::from_millis(1500), target)), ..Default::default() }, ShotView { countdown: Some(CountdownView { seconds: 2, left: 2.0 / 3.0, target }), ..Default::default() }));
        // The flash of the selection taken, at its start, middle and end.
        for (name, t) in [("flash 0", 0.0), ("flash middle", 0.16), ("flash end", 0.32)] {
            let now = (!flash_over(t)).then(|| (AREA, flash_alpha(t)));
            let before = (t < 0.32).then(|| (AREA, old_flash(t)));
            out.push((name, ShotView { flash: now, ..Default::default() }, ShotView { flash: before, ..Default::default() }));
        }
        // The thumbnail coming in, at rest, and leaving.
        let card = thumb_card(screen, (1920, 1080));
        let travel = thumb_travel(card);
        let at = |x: f32| ThumbView { hover: false, ..thumb(RectF::new(x, card.y, card.w, card.h)) };
        let moments = [
            ("thumb in 0", ThumbMotion::In(0.0), Some(card.x + travel)),
            ("thumb in middle", ThumbMotion::In(0.13), Some(card.x + travel * (1.0 - (1.0 - (1.0 - 0.5f32).powi(3))))),
            ("thumb in end", ThumbMotion::In(0.26), Some(card.x)),
            ("thumb out middle", ThumbMotion::Out(0.11), Some(card.x + travel * 0.5f32.powi(2))),
            ("thumb out end", ThumbMotion::Out(0.22), None),
        ];
        for (name, m, x) in moments {
            let now = (!m.gone()).then(|| ThumbView { hover: false, ..thumb(m.rect(card)) });
            out.push((name, ShotView { thumb: now, ..Default::default() }, ShotView { thumb: x.map(at), ..Default::default() }));
        }
        out
    }

    #[test]
    fn shot_the_overlay_draws_as_before_on_every_scene() {
        let theme = theme();
        let input = input(&theme);
        for (name, now, before) in scenes() {
            let (now, before) = (build_shot(&input, &now, &mut Mono), build_shot(&input, &before, &mut Mono));
            assert_eq!(now, before, "{name}");
            if name == "flash end" || name == "thumb out end" {
                assert_eq!(now, ShotScene::default(), "{name}: nothing is left");
            } else {
                assert!(!now.below.is_empty() || !now.above.is_empty(), "{name}: something is drawn");
            }
        }
    }

    #[test]
    fn the_thumbnails_own_hits_count_as_hovering_it() {
        assert!(ShotHit::ThumbTrash.on_thumb() && ShotHit::ThumbMenu.on_thumb() && ShotHit::Thumb.on_thumb());
        assert!(!ShotHit::Capture.on_thumb() && !ShotHit::Bar.on_thumb());
    }
}
