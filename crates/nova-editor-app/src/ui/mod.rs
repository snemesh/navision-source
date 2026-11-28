// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The editor's window body, after the UI kit's editor (`#w-edit`: tabs
//! under the title bar, the code in 12.5/21 monospace with line numbers
//! in a 52 px gutter, keywords violet, strings green, names blue, comments
//! secondary and italic, the caret in the accent). The compositor draws
//! the frame and title bar around it.
//!
//! Parts: the tab strip (`tabs`), the text (`text`), the footer with the
//! caret's place and the file's kind (`footer`), the question about
//! unsaved changes (`sheet`). This module holds what they share: what
//! regions do when clicked and the drawing context with the kit's recipes.

mod find;
mod footer;
mod sheet;
mod tabs;
mod text;

pub use find::{Bar, Spot};
pub use sheet::{Answer, Sheet};

use crate::doc::State;
use crate::find::{Find, Focus};
use crate::view::Tab;
use crate::wrap::Glyphs;
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_paint::button::Size;
use nova_paint::{recipe, Button, Icon, Ids, PlateStyle, Press, TextStyle, Tint};
use nova_theme::{Color, Mode, Palette, Theme};

/// What a region of the window does when clicked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Tab(usize),
    CloseTab(usize),
    New,
    Open,
    /// The text: the caret goes there.
    Text,
    /// A line number: its line is selected.
    Gutter,
    /// The scroll bar's track: the text scrolls with the pointer.
    Scrollbar,
    Sheet(Answer),
    /// A toggle or a button of the find bar.
    Bar(Bar),
    /// A field of the find bar.
    Field(Focus),
    /// Takes the click and does nothing.
    Nothing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub rect: RectF,
    pub act: Act,
}

/// Geometry of the body, logical px.
pub mod g {
    /// The tab strip.
    pub const TABS: f32 = 36.0;
    /// The footer.
    pub const FOOT: f32 = 26.0;
    /// Between the line numbers and the text.
    pub const GUTTER_GAP: f32 = 16.0;
    /// The smallest gutter (the kit's 52 px).
    pub const GUTTER: f32 = 52.0;
    /// Right of the text, the scroll bar in it.
    pub const RIGHT: f32 = 18.0;
}

/// What the window shows this frame.
pub struct Frame<'a> {
    pub tabs: &'a mut [Tab],
    pub active: usize,
    pub sheet: Option<&'a Sheet>,
    /// A message in the footer (a save that failed).
    pub toast: Option<(&'a str, bool)>,
    pub focused: bool,
    /// What the input method is composing.
    pub preedit: &'a str,
    /// The text's size, px.
    pub font: f32,
    pub glyphs: &'a mut Glyphs,
    pub hover: Option<(f32, f32)>,
    /// How far in each glass button is ([`nova_app::press::Buttons`]).
    pub pressed: &'a [(Act, Press)],
    /// The find bar, when it is open.
    pub find: Option<&'a mut Find>,
}

/// A laid out window body.
pub struct Body {
    pub prims: Vec<Prim>,
    /// What regions do when clicked, bottom to top.
    pub hits: Vec<Hit>,
    /// The caret, for the input method.
    pub field: Option<RectF>,
    /// The find bar's fields as drawn.
    pub spots: Vec<Spot>,
}

/// Drawing context with the kit's recipes.
pub(crate) struct D<'a> {
    pub out: &'a mut Vec<Prim>,
    pub hits: &'a mut Vec<Hit>,
    pub p: &'a Palette,
    pub theme: &'a Theme,
    pub dark: bool,
    pub hover: Option<(f32, f32)>,
    pub pressed: &'a [(Act, Press)],
    /// Names the plates and shadows the same from frame to frame.
    ids: Ids,
}

/// A glass button's action: it goes in under the press and acts when it is
/// let go over the button, as in every NovaOS app.
pub fn glass(act: Act) -> bool {
    matches!(act, Act::Sheet(_) | Act::New | Act::Open)
}

// What every app's context draws with: the names, plates, text and icons.
nova_paint::draw_kit!(D<'_>: core, text, fill, buttons, lit);

impl D<'_> {
    pub fn hit(&mut self, rect: RectF, act: Act) {
        self.hits.push(Hit { rect, act });
    }
    pub fn hovered(&self, r: RectF) -> bool {
        self.hover.is_some_and(|h| r.contains(h))
    }
    pub fn mono(&self, size: f32, color: Color) -> TextStyle {
        TextStyle { size, weight: 400, color, mono: true, read: 0, tracking: 0.0, italic: false }
    }
    pub fn ink(&self) -> Color {
        self.p.text
    }
    pub fn ink2(&self) -> Color {
        self.p.text_secondary
    }
    /// The user's accent, its deep end: the caret, the selection.
    pub fn acc(&self) -> Color {
        self.theme.accent.chosen[1]
    }
    /// A hairline across.
    pub fn rule(&mut self, x: f32, y: f32, w: f32) {
        let c = self.ink().with_alpha(if self.dark { 0.08 } else { 0.07 });
        self.fill("rule", RectF::new(x, y, w, 1.0), 0.0, c);
    }
    /// Dense glass over the body: the sheet. There is no blur of what lies
    /// under it, so it is nearly opaque.
    pub fn glass(&mut self, tag: &str, r: RectF, radius: f32) {
        let (style, drops) = recipe::dense_glass(self.p, self.dark, radius, (0.96, 0.92));
        let id = self.id(tag);
        self.out.extend(recipe::raised(&id, r, style, &drops));
    }
    /// A Liquid Glass text button with its top-left at (`x`, `y`); returns its rect.
    pub fn button(&mut self, x: f32, y: f32, label: &str, tint: Tint, act: Act, m: &mut dyn Measure) -> RectF {
        let press = self.pressed.iter().find(|(a, _)| *a == act).map_or(Press::REST, |(_, p)| *p);
        let r = self.button_lit("btn", x, y, Button::new(label, Size::M).tint(tint), press, m);
        self.hit(r, act);
        r
    }
    pub fn button_w(&self, label: &str, m: &mut dyn Measure) -> f32 {
        Button::new(label, Size::M).width(m)
    }
}

/// Lay out the window body, `size` logical px.
pub fn body(f: Frame, size: (f32, f32), theme: &Theme, mode: Mode, m: &mut dyn Measure) -> Body {
    let mut out = Vec::new();
    let mut hits = Vec::new();
    let (p, dark) = (theme.palette(mode), mode == Mode::Dark);
    let mut d = D { out: &mut out, hits: &mut hits, p, theme, dark, hover: f.hover, pressed: f.pressed, ids: Ids::new("ed") };
    let (w, h) = size;
    tabs::strip(&mut d, f.tabs, f.active, RectF::new(0.0, 0.0, w, g::TABS), m);
    let mut find = f.find.filter(|x| x.open.is_some() && f.tabs.get(f.active).is_some_and(|t| t.doc.state == State::Ready));
    let bar_h = find.as_deref().map_or(0.0, find::height);
    let area = RectF::new(0.0, g::TABS + bar_h, w, (h - g::TABS - bar_h - g::FOOT).max(0.0));
    let mut field = None;
    let mut spots = Vec::new();
    match f.tabs.get_mut(f.active) {
        None => empty(&mut d, area, m),
        Some(tab) => match tab.doc.state.clone() {
            State::Ready => {
                let bar_keys = find.as_deref().is_some_and(|x| x.focus.is_some());
                let typing = f.focused && f.sheet.is_none() && !bar_keys;
                if let Some(x) = find.as_deref_mut() {
                    x.shown(tab.doc.id, &tab.doc.buf);
                }
                let fx = find.as_deref();
                let matches = fx.map_or(&[][..], Find::found);
                let current = fx.and_then(|x| x.current(&tab.doc.buf));
                if let Some(x) = fx {
                    spots = find::bar(&mut d, x, &x.status(current), f.focused && f.sheet.is_none(), RectF::new(0.0, g::TABS, w, bar_h), m);
                }
                let ink = text::Ink { font: f.font, caret: typing, preedit: if typing { f.preedit } else { "" }, matches, current };
                field = text::text(&mut d, tab, f.glyphs, area, ink, m);
                if bar_keys {
                    field = spots.iter().find(|s| Some(s.focus) == find.as_deref().and_then(|x| x.focus)).map(|s| s.rect);
                }
            }
            State::Loading => message(&mut d, area, "Открываю…", None, m),
            State::Failed(why) => message(&mut d, area, &format!("Не открыть «{}»", tab.doc.name()), Some(&why), m),
        },
    }
    let doc = f.tabs.get(f.active).map(|t| &t.doc);
    footer::footer(&mut d, doc, f.toast, RectF::new(0.0, h - g::FOOT, w, g::FOOT), m);
    if let Some(s) = f.sheet {
        sheet::sheet(&mut d, s, RectF::new(0.0, 0.0, w, h), m);
        field = None;
    }
    Body { prims: out, hits, field, spots }
}

/// No tab open: the editor's icon and the two ways to start.
fn empty(d: &mut D, r: RectF, m: &mut dyn Measure) {
    let cx = r.x + r.w / 2.0;
    let top = r.y + (r.h / 2.0 - 90.0).max(12.0);
    let icon = RectF::new(cx - 32.0, top, 64.0, 64.0);
    let fill = d.theme.apps.editor.fill;
    d.plate("app", icon, PlateStyle { rim: Color::WHITE.with_alpha(0.4), ..PlateStyle::fill(icon.w / 2.0, fill[0], fill[1]) });
    d.icon(RectF::new(cx - 15.0, top + 17.0, 30.0, 30.0), Icon::Code, d.theme.apps.editor.fg);
    let st = d.ts(15.0, 600, d.ink());
    let title = "Нет открытых файлов";
    let tw = m.text_width(title, &st);
    d.line(cx - tw / 2.0, top + 80.0, 22.0, title, st);
    let st = d.ts(12.5, 400, d.ink2());
    let hint = nova_app::keys::caption("⌘N — новый файл, ⌘O — открыть");
    let hw = m.text_width(&hint, &st);
    d.line(cx - hw / 2.0, top + 104.0, 18.0, &*hint, st);
    let (a, b) = ("Новый файл", "Открыть…");
    let total = d.button_w(a, m) + 10.0 + d.button_w(b, m);
    let x = cx - total / 2.0;
    let ra = d.button(x, top + 136.0, a, Tint::Accent(d.acc()), Act::New, m);
    d.button(ra.x + ra.w + 10.0, top + 136.0, b, Tint::Clear, Act::Open, m);
}

/// A document that is not text yet: being read, or why it cannot be.
fn message(d: &mut D, r: RectF, title: &str, why: Option<&str>, m: &mut dyn Measure) {
    let cx = r.x + r.w / 2.0;
    let y = r.y + r.h / 2.0 - 30.0;
    let st = d.ts(15.0, 600, if why.is_some() { d.ink() } else { d.ink2() });
    let t = m.ellipsize(title, r.w - 40.0, &st);
    let tw = m.text_width(&t, &st);
    d.line(cx - tw / 2.0, y, 22.0, t, st);
    if let Some(why) = why {
        let st = d.ts(12.5, 400, d.ink2());
        let t = m.ellipsize(why, r.w - 40.0, &st);
        let ww = m.text_width(&t, &st);
        d.line(cx - ww / 2.0, y + 26.0, 18.0, t, st);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::doc::Doc;

    pub fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    /// Every letter 7 px, as the editor's monospace at 12.5 px roughly is.
    pub struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.56
        }
    }

    pub fn texts(prims: &[Prim]) -> Vec<String> {
        prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect()
    }

    pub fn tab(path: &str, text: &str) -> Tab {
        let mut doc = Doc::loading(1, path.into(), None);
        doc.loaded_bytes(text.as_bytes());
        Tab::new(doc)
    }

    pub fn frame<'a>(tabs: &'a mut [Tab], glyphs: &'a mut Glyphs, sheet: Option<&'a Sheet>) -> Frame<'a> {
        Frame { tabs, active: 0, sheet, toast: None, focused: true, preedit: "", font: 12.5, glyphs, hover: None, pressed: &[], find: None }
    }

    #[test]
    fn a_file_shows_its_tab_numbers_text_and_place() {
        let theme = crate::ui::tests::theme();
        let mut tabs = vec![tab("/p/main.rs", "fn main() {\n    println!(\"hi\");\n}\n")];
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, None), (800.0, 500.0), &theme, Mode::Light, &mut Mono);
        let t = texts(&b.prims);
        for want in ["main.rs", "1", "2", "3", "Строка 1, столбец 1"] {
            assert!(t.iter().any(|s| s == want), "{want} in {t:?}");
        }
        assert!(t.iter().any(|s| s.contains("println!")), "{t:?}");
        assert!(t.iter().any(|s| s.contains("Rust")), "{t:?}");
        assert!(b.field.is_some(), "the caret is there for the input method");
        assert!(b.hits.iter().any(|h| h.act == Act::Tab(0)) && b.hits.iter().any(|h| h.act == Act::Text));
        // The text and the gutter share the area and end at the body's edge.
        for act in [Act::Text, Act::Gutter] {
            let r = b.hits.iter().find(|h| h.act == act).unwrap().rect;
            assert!(r.x >= 0.0 && r.x + r.w <= 800.0 + 0.01, "{act:?} {r:?} inside the 800 px body");
        }
        let (gutter, text) = (b.hits.iter().find(|h| h.act == Act::Gutter).unwrap().rect, b.hits.iter().find(|h| h.act == Act::Text).unwrap().rect);
        assert!((gutter.x + gutter.w - text.x).abs() < 0.01, "the text starts where the gutter ends");
    }

    #[test]
    fn no_tab_offers_a_new_file_and_opening_one() {
        let theme = crate::ui::tests::theme();
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut [], &mut g, None), (800.0, 500.0), &theme, Mode::Dark, &mut Mono);
        assert!(texts(&b.prims).iter().any(|s| s == "Нет открытых файлов"));
        assert!(b.hits.iter().any(|h| h.act == Act::New) && b.hits.iter().any(|h| h.act == Act::Open));
        assert!(b.field.is_none());
    }

    #[test]
    fn a_file_that_cannot_be_read_says_why() {
        let theme = crate::ui::tests::theme();
        let mut tabs = vec![tab("/p/a.bin", "")];
        tabs[0].doc.failed("Это не текстовый файл".into());
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, None), (800.0, 500.0), &theme, Mode::Light, &mut Mono);
        let t = texts(&b.prims);
        assert!(t.iter().any(|s| s == "Не открыть «a.bin»") && t.iter().any(|s| s == "Это не текстовый файл"), "{t:?}");
    }
}
