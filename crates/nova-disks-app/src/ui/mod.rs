// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Диски» window body, laid out from the mockup's CSS (`.dk-side`,
//! `.dh`, `.cap`, `.vc`, `.facts3`, `.dsheet`, `.menu`, `.toast`). The
//! compositor draws the frame and title bar; this module fills the body and
//! says what each region does when clicked.
//!
//! The parts are submodules: the sidebar (`sidebar`), the drive header
//! (`header`), the capacity bar (`bar`), the volume and empty cards
//! (`card`), the fact tiles (`facts`), the sheets (`sheet`), the menu and
//! the message (`overlay`), the disk image sheets (`image`); `controls` holds toggles, segments and text
//! fields, `pixels` the pictures made here (usage ring, hatching), `text`
//! cutting a line with «…». This module holds what they share: what regions do and the
//! drawing context with the kit's recipes.

mod bar;
mod card;
mod controls;
mod facts;
mod header;
mod image;
mod job;
mod overlay;
pub mod pixels;
mod plot;
mod sheet;
mod sidebar;

pub use controls::FieldSpots;

use crate::model::actions::MenuItem;
use crate::model::{Group, Shown, Target};
use crate::motion::Motion;
use crate::sheet::{Choice, FieldId, Sheet, Toggle};
use crate::toast::Toast;
use nova_anim::RectF;
use nova_app::{slide::Plates, Measure, Prim};
use nova_disks::{ObjectId, Snapshot};
use nova_paint::button::Size;
use nova_paint::{recipe, Button, Icon, Ids, PlateStyle, Press, TextStyle, Tint};
use nova_theme::{Color, Mode, Palette, Theme};

/// What a region of the window does.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Row(Target),
    Piece(usize),
    Holder(usize),
    /// The drive's «⋯».
    More,
    Menu(MenuItem),
    Mount,
    Unmount,
    Check,
    Format,
    Resize,
    /// The volume card's «Переименовать…».
    Rename,
    /// The volume's title in its card: a double click renames it.
    Title,
    /// Помощник: what takes the space here.
    Ask,
    /// Files at the mount point.
    Open,
    /// The empty drive's «Разметить диск…», free space's «Создать раздел…».
    Partition,
    NewPartition,
    CancelJob(ObjectId),
    Attach,
    /// An image sheet's «Выбрать…»: the desktop's file chooser.
    PickFile,
    Smart,
    Bench,
    /// The speed test sheet's «Остановить».
    BenchStop,
    /// A slider's track, pressed: the knob goes where the pointer is.
    Slide(RectF),
    SheetCancel,
    SheetNext,
    SheetBack,
    /// The SMART sheet's «Короткий тест».
    SelfTest,
    /// The health tile's «Считать»: udisks reads SMART now.
    SmartUpdate,
    Choose(Choice),
    Toggle(Toggle),
    Field(FieldId),
    /// Outside the sheet or the menu: closes it.
    Dismiss,
    /// A dead button, toggle or menu line, clicked: says why it is dead.
    Why(String),
    /// Takes the click and does nothing (a panel, a tile).
    Nothing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub rect: RectF,
    pub act: Act,
    /// A Liquid Glass button: it goes in when pressed and acts on release.
    pub glass: bool,
}

/// The mockup's geometry (CSS px).
pub(crate) mod g {
    pub const SIDE: f32 = 236.0;
    /// The narrowest the sidebar gets in a window narrower than the app's
    /// minimum (a tile with no room for it): a drive's name and size still read.
    pub const SIDE_MIN: f32 = 168.0;
    /// The app's minimum width: the mockup's layout from here up.
    pub const FULL_W: f32 = 760.0;
    pub const PAD_X: f32 = 26.0;
    /// The main pane's side padding when it is narrower than [`MAIN_NARROW`].
    pub const PAD_X_NARROW: f32 = 14.0;
    pub const MAIN_NARROW: f32 = 420.0;
    pub const PAD_TOP: f32 = 6.0;
    pub const PAD_BOTTOM: f32 = 22.0;
    pub const GAP: f32 = 18.0;
}

/// What the window shows this frame.
pub struct Frame<'a> {
    pub snap: &'a Snapshot,
    pub shown: Option<&'a Shown<'a>>,
    pub rows: &'a [(Group, Target)],
    /// Attached images, as drives.
    pub images: &'a [nova_disks::Drive],
    pub target: Option<&'a Target>,
    /// The disks cannot be read: why; `None` while they are not read yet too.
    pub unavailable: Option<&'a str>,
    pub read: bool,
    /// An operation of ours runs on this volume or drive.
    pub busy: &'a dyn Fn(&ObjectId) -> bool,
    /// Speed tests: the last results and the run under way.
    pub speed: &'a crate::speed::Speed,
    /// The user's names for drives.
    pub aliases: &'a nova_disks::alias::Aliases,
    pub sheet: Option<&'a Sheet>,
    pub menu: bool,
    pub toast: Option<&'a Toast>,
    pub motion: &'a Motion,
    /// How far the main pane is scrolled down.
    pub scroll: f32,
}

/// What the window keeps between frames for drawing.
pub struct Marks<'a> {
    pub hover: Option<(f32, f32)>,
    pub pressed: &'a [(Act, Press)],
    /// Where the segments' plates are on their way to a new choice; they
    /// hear which choices were drawn.
    pub plates: &'a mut Plates<&'static str>,
    pub fields: &'a mut FieldSpots,
    pub pixels: &'a mut pixels::Pixels,
    /// The window has the keyboard: the focused field shows its caret.
    pub focused: bool,
    pub scale: f64,
}

/// Drawing context with the kit's recipes.
pub(crate) struct D<'a> {
    pub out: &'a mut Vec<Prim>,
    pub hits: &'a mut Vec<Hit>,
    pub p: &'a Palette,
    pub theme: &'a Theme,
    pub dark: bool,
    /// The user's accent, light end and deep end.
    pub acc: [Color; 2],
    pub hover: Option<(f32, f32)>,
    pub pressed: &'a [(Act, Press)],
    pub plates: &'a mut Plates<&'static str>,
    pub fields: &'a mut FieldSpots,
    pub pixels: &'a mut pixels::Pixels,
    pub focused: bool,
    pub scale: f64,
    /// The focused text field, for the input method.
    pub field: Option<RectF>,
    /// The scrolled main pane being drawn: what is clicked in it is cut to
    /// it, so a button scrolled out of the window is not there to click.
    view: Option<RectF>,
    /// Names the plates and shadows the same from frame to frame.
    ids: Ids,
}

// What every app's context draws with: the names, plates, text and icons.
nova_paint::draw_kit!(D<'_>: core, text, fill, buttons, lit);

impl D<'_> {
    pub fn hit(&mut self, rect: RectF, act: Act) {
        if let Some(rect) = self.in_view(rect) {
            self.hits.push(Hit { rect, act, glass: false });
        }
    }
    pub fn glass_hit(&mut self, rect: RectF, act: Act) {
        if let Some(rect) = self.in_view(rect) {
            self.hits.push(Hit { rect, act, glass: true });
        }
    }
    /// What of `rect` shows in the scrolled pane being drawn.
    fn in_view(&self, rect: RectF) -> Option<RectF> {
        self.view.map_or(Some(rect), |v| nova_app::within(rect, v))
    }
    pub fn hovered(&self, r: RectF) -> bool {
        self.hover.is_some_and(|h| r.contains(h))
    }
    pub fn press(&self, act: &Act) -> Press {
        self.pressed.iter().find(|(a, _)| a == act).map_or(Press::REST, |(_, p)| *p)
    }
    /// Outer box-shadows `(y, blur, spread, color)`, CSS order (first on top).
    pub fn drops(&mut self, tag: &str, rect: RectF, radius: f32, drops: &[(f32, f32, f32, Color)]) {
        let id = self.id(tag);
        self.out.extend(recipe::shadows(&id, rect, radius, drops));
    }
    pub fn mono(&self, size: f32, weight: u16, color: Color, tracking: f32) -> TextStyle {
        TextStyle { size, weight, color, mono: true, read: 0, tracking, italic: false }
    }
    pub fn ink(&self) -> Color {
        self.p.text
    }
    pub fn ink2(&self) -> Color {
        self.p.text_secondary
    }
    /// `--ink-3`: hints and dead menu lines.
    pub fn ink3(&self) -> Color {
        self.p.text_tertiary
    }
    /// `--violet`: what the running system stands on.
    pub fn violet(&self) -> Color {
        self.theme.accent.focus_on[1]
    }
    /// `--success`, `--success-top`.
    pub fn success(&self) -> [Color; 2] {
        self.p.charge
    }
    pub fn danger(&self) -> Color {
        if self.dark { Color::hex(0xEF6A7E) } else { self.theme.accent.danger }
    }
    /// The kit's `--gl-*`, `--lg-*`, `--gr-plate` by theme: (rim, ring, shadow, plate).
    pub fn glass_k(&self) -> (f32, f32, f32, f32) {
        if self.dark { (0.42, 0.32, 0.19, 0.12) } else { (0.92, 0.09, 0.08, 0.72) }
    }
    /// The shadow colour of thin glass (`--gl-sh`, `--gl-edge`).
    pub fn gl_sh(&self) -> Color {
        if self.dark { Color::rgba(0.0, 0.0, 0.0, 1.0) } else { Color::rgba(30.0 / 255.0, 30.0 / 255.0, 80.0 / 255.0, 1.0) }
    }
    pub fn gl_edge(&self) -> Color {
        if self.dark { Color::rgba(0.0, 0.0, 0.0, 1.0) } else { Color::rgba(40.0 / 255.0, 40.0 / 255.0, 110.0 / 255.0, 1.0) }
    }
    /// `--hatch`: free space.
    pub fn hatch(&self) -> Color {
        if self.dark { Color::WHITE.with_alpha(0.07) } else { self.gl_edge().with_alpha(0.09) }
    }
    /// `.tile`: a soft matte tile.
    pub fn tile(&mut self, tag: &str, r: RectF, radius: f32) {
        let ein = if self.dark { Color::rgba(0.0, 0.0, 0.0, 0.25) } else { Color::rgba(40.0 / 255.0, 40.0 / 255.0, 110.0 / 255.0, 0.07) };
        let (top, bottom) = if self.dark { (Color::WHITE.with_alpha(0.10), Color::WHITE.with_alpha(0.04)) } else { (self.p.tile_top, self.p.tile_bottom) };
        self.drops(tag, r, radius, &[(1.0, 2.0, 0.0, Color::rgba(20.0 / 255.0, 20.0 / 255.0, 60.0 / 255.0, 0.06))]);
        let rim = if self.dark { Color::WHITE.with_alpha(0.30) } else { self.p.rim };
        let style = PlateStyle { rim, rim_w: 1.25, edge_in: ein, edge_w: 0.625, outline: ein, ..PlateStyle::fill(radius, top, bottom) };
        self.plate(tag, r, style);
    }
    /// Dense glass over the body: sheets, the menu, the message. There is
    /// no blur of what lies under it yet, so it is nearly opaque.
    pub fn glass(&mut self, tag: &str, r: RectF, radius: f32, alpha: (f32, f32)) {
        let (style, drops) = recipe::dense_glass(self.p, self.dark, radius, alpha);
        let id = self.id(tag);
        self.out.extend(recipe::raised(&id, r, style, &drops));
    }
    /// `.eyebrow`: mono capitals with wide spacing.
    pub fn eyebrow(&mut self, x: f32, y: f32, size: f32, text: &str, color: Color) {
        let st = self.mono(size, 500, color, 0.14);
        self.line(x, y, 14.0, text.to_uppercase(), st);
    }
    /// `.app` holding a white glyph: a round gradient icon.
    pub fn app_icon(&mut self, r: RectF, fill: [Color; 2], icon: Icon, glyph: f32) {
        self.drops("app", r, r.w / 2.0, &[(6.0, 12.0, -8.0, Color::rgba(20.0 / 255.0, 20.0 / 255.0, 60.0 / 255.0, if self.dark { 0.6 } else { 0.4 }))]);
        let ein = if self.dark { Color::rgba(0.0, 0.0, 0.0, 0.25) } else { Color::rgba(40.0 / 255.0, 40.0 / 255.0, 110.0 / 255.0, 0.07) };
        let style = PlateStyle { rim: Color::WHITE.with_alpha(0.4), ring: ein, ..PlateStyle::fill(r.w / 2.0, fill[0], fill[1]) };
        self.plate("app", r, style);
        let o = (r.w - glyph) / 2.0;
        self.icon(RectF::new(r.x + o, r.y + o, glyph, glyph), icon, Color::WHITE);
    }
    /// `.ico.on`: a round icon in a gradient with a glow of its colour.
    pub fn ico_on(&mut self, r: RectF, fill: [Color; 2], icon: Icon, glyph: f32) {
        self.drops("ico", r, r.w / 2.0, &[(6.0, 12.0, -6.0, fill[1].with_alpha(0.75))]);
        let style = PlateStyle { rim: Color::WHITE.with_alpha(0.4), ..PlateStyle::fill(r.w / 2.0, fill[0], fill[1]) };
        self.plate("ico", r, style);
        let o = (r.w - glyph) / 2.0;
        self.icon(RectF::new(r.x + o, r.y + o, glyph, glyph), icon, Color::WHITE);
    }
    /// A Liquid Glass text button with its top-left at (`x`, `y`) that
    /// works. Returns its rect.
    #[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
    pub fn button(&mut self, x: f32, y: f32, label: &str, size: Size, icon: Option<Icon>, tint: Tint, act: Act, m: &mut dyn Measure) -> RectF {
        self.button_or(x, y, label, size, icon, tint, act, None, m)
    }
    /// A button dead for the reason `dead`, if any: drawn at 45 %, and a
    /// click on it says the reason instead of doing nothing.
    #[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
    pub fn button_or(&mut self, x: f32, y: f32, label: &str, size: Size, icon: Option<Icon>, tint: Tint, act: Act, dead: Option<String>, m: &mut dyn Measure) -> RectF {
        let live = dead.is_none();
        let mut b = Button::new(label, size).tint(tint).disabled(!live);
        if let Some(i) = icon {
            b = b.icon(i);
        }
        let press = self.press(&act);
        let r = self.button_lit("btn", x, y, b, press, m);
        match dead {
            None => self.glass_hit(r, act),
            Some(why) => self.hit(r, Act::Why(why)),
        }
        r
    }
    /// The width [`Self::button`] takes.
    pub fn button_w(&self, label: &str, size: Size, icon: bool, m: &mut dyn Measure) -> f32 {
        let b = Button::new(label, size);
        if icon { b.icon(Icon::Plus).width(m) } else { b.width(m) }
    }
    /// A round clear glass button with an icon.
    pub fn round(&mut self, r: RectF, icon: Icon, act: Act) {
        let press = self.press(&act);
        self.round_lit("round", r, Tint::Clear, press, false);
        let s = 16.0;
        let ink = self.ink();
        self.icon(RectF::new(r.x + (r.w - s) / 2.0, r.y + (r.h - s) / 2.0, s, s), icon, ink);
        self.glass_hit(r, act);
    }
    /// The accent of a row hovered (6 %) or chosen (13 %).
    pub fn row_tint(&self, chosen: bool) -> Color {
        self.acc[1].with_alpha(if chosen { 0.13 } else { 0.06 })
    }
}

/// A laid out window body.
pub struct Body {
    pub prims: Vec<Prim>,
    /// What regions do when clicked, bottom to top.
    pub hits: Vec<Hit>,
    /// The focused text field, for the input method.
    pub field: Option<RectF>,
    /// How tall the main pane's content is, for scrolling.
    pub content_h: f32,
    /// The main pane and the prims its content was drawn as, when it
    /// shows a drive (what the window's viewer may scroll itself).
    pub pane: Option<(RectF, (u32, u32))>,
}

/// Lay out the window body, `size` logical px.
pub fn body(f: &Frame, marks: Marks, size: (f32, f32), theme: &Theme, mode: Mode, m: &mut dyn Measure) -> Body {
    let mut out = Vec::new();
    let mut hits = Vec::new();
    marks.fields.clear();
    let mut d = D {
        out: &mut out,
        hits: &mut hits,
        p: theme.palette(mode),
        theme,
        dark: mode == Mode::Dark,
        acc: theme.accent.chosen,
        hover: marks.hover,
        pressed: marks.pressed,
        plates: marks.plates,
        fields: marks.fields,
        pixels: marks.pixels,
        focused: marks.focused,
        scale: marks.scale,
        field: None,
        view: None,
        ids: Ids::new("dk"),
    };
    let (w, h) = size;
    let side = side_w(w);
    sidebar::sidebar(&mut d, f, RectF::new(0.0, 0.0, side, h), m);
    let main = RectF::new(side + 1.0, 0.0, (w - side - 1.0).max(0.0), h);
    d.view = Some(main);
    let from = d.out.len() as u32;
    let content_h = main_pane(&mut d, f, main, m);
    let pane = f.shown.is_some().then_some((main, (from, d.out.len() as u32)));
    d.view = None;
    overlay::overlays(&mut d, f, RectF::new(0.0, 0.0, w, h), m);
    let field = d.field;
    Body { prims: out, hits, field, content_h, pane }
}

/// The sidebar's width in a body `w` wide: the mockup's from the app's
/// minimum width up; below it, as in a tile that had no room for the
/// minimum, it gives the drive part of its room, down to [`g::SIDE_MIN`].
pub(crate) fn side_w(w: f32) -> f32 {
    (g::SIDE - (g::FULL_W - w).max(0.0) * 0.25).max(g::SIDE_MIN)
}

/// The main pane: header, bar, card and facts, scrolled by `f.scroll`.
fn main_pane(d: &mut D, f: &Frame, r: RectF, m: &mut dyn Measure) -> f32 {
    let pad = if r.w < g::MAIN_NARROW { g::PAD_X_NARROW } else { g::PAD_X };
    let x = r.x + pad;
    let w = (r.w - 2.0 * pad).max(0.0);
    let top = r.y + g::PAD_TOP - f.scroll;
    let Some(shown) = f.shown else {
        let msg = match (f.unavailable, f.read) {
            (Some(why), _) => why.to_string(),
            (None, false) => "Читаю диски…".into(),
            (None, true) => "Дисков нет".into(),
        };
        let st = d.ts(15.0, 500, d.ink2());
        let tw = m.text_width(&msg, &st);
        d.line(r.x + (r.w - tw) / 2.0, r.y + r.h / 2.0 - 11.0, 22.0, msg, st);
        return 0.0;
    };
    let mut y = header::header(d, f, shown, x, top, w, m) + g::GAP;
    y = bar::bars(d, f, shown, x, y, w, m) + g::GAP;
    y = card::card(d, f, shown, x, y, w, m) + g::GAP;
    y = facts::facts(d, f, shown, x, y, w, m);
    y + g::PAD_BOTTOM - top
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{select, Selection};
    use crate::motion::Want;
    use crate::sheet::form::TABLES;
    use crate::sheet::Form;
    use nova_app::slide::Segments;
    use nova_disks::fake::server;
    use std::time::Instant;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    /// The acts of the body showing drive `i` of the fake server.
    fn acts(i: usize, mode: Mode, sheet: Option<&Sheet>, menu: bool) -> Vec<Act> {
        hits(i, mode, sheet, menu, (1140.0, 678.0)).into_iter().map(|h| h.act).collect()
    }

    /// The regions of the body showing drive `i`, in a window of `size`.
    fn hits(i: usize, mode: Mode, sheet: Option<&Sheet>, menu: bool, size: (f32, f32)) -> Vec<Hit> {
        laid(i, mode, sheet, menu, size, &mut Plates::default()).hits
    }

    /// The body showing drive `i` in a window of `size`, its segments' plates as `plates` has them.
    fn laid(i: usize, mode: Mode, sheet: Option<&Sheet>, menu: bool, size: (f32, f32), plates: &mut Plates<&'static str>) -> Body {
        laid_under(i, mode, sheet, menu, size, plates, None)
    }

    /// [`laid`] with the pointer at `hover`.
    fn laid_under(i: usize, mode: Mode, sheet: Option<&Sheet>, menu: bool, size: (f32, f32), plates: &mut Plates<&'static str>, hover: Option<(f32, f32)>) -> Body {
        let snap = server();
        let rows = select::rows(&snap, &[]);
        let mut sel = Selection::default();
        sel.choose(rows[i].1.clone());
        let shown = sel.show(&snap, &[]).unwrap();
        let mut motion = Motion::default();
        motion.frame(Instant::now(), false, Want { sheet: sheet.is_some(), menu, ..Want::default() });
        let busy = |_: &ObjectId| false;
        let speed = crate::speed::Speed::with_dir(std::sync::Arc::new(nova_disks::bench::Unsupported), None, None, || {});
        let aliases = nova_disks::alias::Aliases::default();
        let frame = Frame { snap: &snap, shown: Some(&shown), rows: &rows, images: &[], target: sel.target.as_ref(), unavailable: None, read: true, busy: &busy, speed: &speed, aliases: &aliases, sheet, menu, toast: None, motion: &motion, scroll: 0.0 };
        let (mut fields, mut pixels) = (FieldSpots::default(), pixels::Pixels::default());
        let marks = Marks { hover, pressed: &[], plates, fields: &mut fields, pixels: &mut pixels, focused: true, scale: 1.0 };
        let body = body(&frame, marks, size, &theme(), mode, &mut Mono);
        assert!(!body.prims.is_empty() && body.content_h > 500.0);
        body
    }

    #[test]
    fn a_row_lit_under_the_pointer_leaves_the_other_ids_as_they_were() {
        let size = (1140.0, 678.0);
        let rest = laid(1, Mode::Light, None, false, size, &mut Plates::default());
        // The first drive's row, over the chosen second one.
        let first = rest.hits.iter().find(|h| matches!(h.act, Act::Row(_))).unwrap().rect;
        let lit = laid_under(1, Mode::Light, None, false, size, &mut Plates::default(), Some((first.x + 4.0, first.y + 4.0)));
        assert!(lit.prims.len() > rest.prims.len(), "the row lights up");
        assert_eq!(nova_paint::churn(&rest.prims, &lit.prims), Vec::<String>::new());
    }

    #[test]
    fn a_body_narrower_than_the_minimum_shrinks_without_overlaps() {
        // A tile with no room for the 760 px minimum, down to the narrowest column.
        for size in [(380.0, 890.0), (480.0, 890.0), (640.0, 890.0), (760.0, 520.0), (1140.0, 678.0)] {
            for i in 0..4 {
                let b = laid(i, Mode::Light, None, false, size, &mut Plates::default());
                let mut m = Mono;
                let boxes: Vec<(RectF, &str)> = b
                    .prims
                    .iter()
                    .filter_map(|p| match p {
                        // The letters, without the line's leading.
                        Prim::Text { pos, text, style } if !text.is_empty() => Some((RectF::new(pos.0, pos.1 + style.size * 0.15, m.text_width(text, style), style.size), text.as_str())),
                        _ => None,
                    })
                    .collect();
                for (k, (r, t)) in boxes.iter().enumerate() {
                    assert!(r.x >= -0.5 && r.x + r.w <= size.0 + 0.5, "{size:?} drive {i}: «{t}» runs out of the window: {r:?}");
                    for (o, u) in &boxes[k + 1..] {
                        let apart = r.x + r.w <= o.x + 0.5 || o.x + o.w <= r.x + 0.5 || r.y + r.h <= o.y + 0.5 || o.y + o.h <= r.y + 0.5;
                        assert!(apart, "{size:?} drive {i}: «{t}» lies on «{u}»: {r:?} {o:?}");
                    }
                }
                for h in b.hits.iter().filter(|h| !matches!(h.act, Act::Dismiss)) {
                    let r = h.rect;
                    assert!(r.x >= -0.5 && r.x + r.w <= size.0 + 0.5 && r.y >= -0.5 && r.y + r.h <= size.1 + 0.5, "{size:?} drive {i}: {:?} out of the window: {r:?}", h.act);
                }
            }
        }
        assert_eq!(side_w(760.0), g::SIDE);
        assert_eq!(side_w(1400.0), g::SIDE);
        assert_eq!(side_w(380.0), g::SIDE_MIN);
    }

    #[test]
    fn the_card_buttons_never_overlap_however_narrow() {
        for size in [(1140.0, 678.0), (946.0, 511.0), (760.0, 520.0)] {
            let h = hits(1, Mode::Light, None, false, size);
            let row: Vec<&Hit> = h.iter().filter(|h| matches!(h.act, Act::Unmount | Act::Check | Act::Format | Act::Resize | Act::Open | Act::Ask)).collect();
            assert_eq!(row.len(), 6, "{size:?}");
            for (i, a) in row.iter().enumerate() {
                assert!(a.rect.x + a.rect.w <= size.0, "{:?} leaves the window at {size:?}", a.act);
                for b in &row[i + 1..] {
                    let (ra, rb) = (a.rect, b.rect);
                    let apart = ra.x + ra.w <= rb.x || rb.x + rb.w <= ra.x || ra.y + ra.h <= rb.y || rb.y + rb.h <= ra.y;
                    assert!(apart, "{:?} and {:?} overlap at {size:?}", a.act, b.act);
                }
            }
        }
    }

    #[test]
    fn the_system_drive_offers_only_what_is_safe() {
        let a = acts(0, Mode::Light, None, false);
        for live in [Act::Check, Act::Open, Act::Ask, Act::More, Act::Piece(2), Act::Holder(0), Act::Smart, Act::Attach] {
            assert!(a.contains(&live), "{live:?}");
        }
        for dead in [Act::Format, Act::Unmount, Act::Resize] {
            assert!(!a.contains(&dead), "{dead:?} is dead on the system volume");
        }
        let why: Vec<&String> = a.iter().filter_map(|a| if let Act::Why(w) = a { Some(w) } else { None }).collect();
        assert!(why.len() >= 3 && why.iter().all(|w| !w.is_empty()), "every dead button says why: {why:?}");
    }

    #[test]
    fn a_data_disk_and_an_empty_one() {
        let sea = acts(1, Mode::Dark, None, false);
        assert!([Act::Format, Act::Unmount, Act::Resize, Act::Check].iter().all(|a| sea.contains(a)));
        let wd = acts(3, Mode::Light, None, false);
        assert!(wd.contains(&Act::Partition) && wd.contains(&Act::Piece(0)) && !wd.contains(&Act::Open));
    }

    #[test]
    fn the_menu_and_a_sheet_lie_over_the_body() {
        let menu = acts(0, Mode::Light, None, true);
        assert!(menu.contains(&Act::Menu(MenuItem::Smart)) && menu.contains(&Act::Dismiss));
        assert!(!menu.contains(&Act::Menu(MenuItem::FormatDisk)), "the system drive is not formatted");
        let snap = server();
        let sheet = Sheet::Partition(Form::partition(&snap, &snap.drives[3]));
        let a = acts(3, Mode::Dark, Some(&sheet), false);
        for want in [Act::SheetNext, Act::SheetCancel, Act::Dismiss, Act::Field(FieldId::Name), Act::Choose(Choice::Table(2)), Act::Toggle(Toggle::Encrypt)] {
            assert!(a.contains(&want), "{want:?}");
        }
    }

    /// A frame `ms` into `segments`' time of the partition sheet with table
    /// `table` chosen: where the table's plate lies, and its segments.
    fn table_plate(segments: &mut Segments<&'static str>, t0: Instant, ms: u64, table: usize, motion: bool) -> (RectF, Vec<RectF>) {
        let snap = server();
        let mut form = Form::partition(&snap, &snap.drives[3]);
        form.table = table;
        let mut plates = segments.frame(t0 + std::time::Duration::from_millis(ms), motion);
        let b = laid(3, Mode::Light, Some(&Sheet::Partition(form)), false, (1140.0, 678.0), &mut plates);
        segments.drawn(plates);
        let plate = b.prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id == "seg-table-on" => Some(*rect),
            _ => None,
        });
        let segs = (0..TABLES.len()).map(|i| b.hits.iter().find(|h| h.act == Act::Choose(Choice::Table(i))).unwrap().rect).collect();
        (plate.expect("the table's plate"), segs)
    }

    #[test]
    fn a_sheets_plate_slides_to_a_new_choice_and_rests() {
        let (mut s, t0) = (Segments::default(), Instant::now());
        let (rest, segs) = table_plate(&mut s, t0, 0, 0, true);
        assert!(rest == segs[0] && !s.moving(), "over GPT, nothing ticks");
        assert_eq!(table_plate(&mut s, t0, 100, 2, true).0, segs[0], "the frame showing the new choice still has it over GPT");
        assert!(s.moving());
        let (mid, _) = table_plate(&mut s, t0, 160, 2, true);
        let middle = mid.x + mid.w / 2.0;
        assert!(middle > segs[0].x + segs[0].w / 2.0 + 10.0 && middle < segs[2].x + segs[2].w / 2.0 - 10.0 && mid.w > segs[0].w, "on its way and stretched: {mid:?}");
        let mut t = 160;
        while s.moving() {
            t += 16;
            assert!(t < 2000, "it comes to rest");
            table_plate(&mut s, t0, t, 2, true);
        }
        assert_eq!(table_plate(&mut s, t0, t + 16, 2, true).0, segs[2]);
        assert!(!s.moving());
        // With less motion it lies over the new choice at once and dissolves in.
        table_plate(&mut s, t0, t + 32, 0, false);
        assert!(s.moving(), "the dissolve");
        assert_eq!(table_plate(&mut s, t0, t + 64, 0, false).0, segs[0]);
    }

    #[test]
    fn the_speed_and_size_sheets() {
        let snap = server();
        let bench = Sheet::Bench(crate::sheet::BenchSheet::new(&snap, &snap.drives[3], true));
        let a = acts(3, Mode::Light, Some(&bench), false);
        assert!(a.contains(&Act::Toggle(Toggle::Write)) && a.contains(&Act::SheetNext) && a.contains(&Act::SheetCancel));
        let data = snap.drives[1].volumes[0].clone();
        let size = Sheet::Resize(crate::sheet::Resize::new(&snap, &data, &data));
        let a = acts(1, Mode::Dark, Some(&size), false);
        assert!(a.iter().any(|a| matches!(a, Act::Slide(_))) && a.contains(&Act::Field(FieldId::Size)));
        assert!(!a.contains(&Act::SheetNext), "nothing to change yet: the main button is dead");
    }
}
