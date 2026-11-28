// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The bar over the text: find — the query, «Aa» (case), «Слово» (whole
//! words), «.*» (a regex), «3 из 12», ↑ ↓ and × — with the replace row
//! under it («Заменить», «Все»), or go to a line. Its fields show their
//! caret and selection as every NovaOS field does; where their letters
//! stand is kept for the pointer ([`Spot`]).

use super::{Act, D};
use crate::find::{Find, Focus, Mode};
use nova_anim::RectF;
use nova_app::Measure;
use nova_edit::Field;
use nova_paint::{Icon, TextStyle};

/// A row of the bar.
pub const ROW: f32 = 40.0;
const FIELD_H: f32 = 28.0;
const PAD: f32 = 10.0;

/// A toggle or a button of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    Case,
    Word,
    Regex,
    /// The replace row, shown or not.
    Replace,
    Next,
    Prev,
    Close,
    ReplaceOne,
    ReplaceAll,
}

/// A field as drawn: which, where its text starts and every place of its
/// shown text with its x (window px).
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub focus: Focus,
    pub rect: RectF,
    pub stops: Vec<(usize, f32)>,
}

/// How tall the bar is.
pub fn height(f: &Find) -> f32 {
    match f.open {
        None => 0.0,
        Some(Mode::Line) => ROW,
        Some(Mode::Find) if f.replace => 2.0 * ROW - 4.0,
        Some(Mode::Find) => ROW,
    }
}

/// Draws the bar in `r` (its height is [`height`]); `status`: what the
/// search found, `focused`: the window has the keys. Returns the fields.
pub(super) fn bar(d: &mut D, f: &Find, status: &str, focused: bool, r: RectF, m: &mut dyn Measure) -> Vec<Spot> {
    let bg = if d.dark { d.p.hover.with_alpha(d.p.hover.a * 0.7) } else { d.p.hover.with_alpha(d.p.hover.a * 0.6) };
    d.fill("find-bg", r, 0.0, bg);
    d.rule(r.x, r.y + r.h - 1.0, r.w);
    d.hit(r, Act::Nothing);
    let mut spots = Vec::new();
    let y = r.y + (ROW - FIELD_H) / 2.0;
    match f.open {
        Some(Mode::Line) => {
            let st = d.ts(12.5, 500, d.ink2());
            let label = "Перейти к строке";
            d.line(r.x + 16.0, y, FIELD_H, label, st);
            let x = r.x + 16.0 + m.text_width(label, &st) + 10.0;
            spots.push(field(d, RectF::new(x, y, 180.0, FIELD_H), &f.query, Focus::Query, "строка или строка:столбец", focused && f.focus.is_some(), m));
            close(d, r, y);
        }
        Some(Mode::Find) => {
            let chevron = RectF::new(r.x + 8.0, y + 4.0, 20.0, 20.0);
            let icon = if f.replace { Icon::ChevronDown } else { Icon::ChevronRight };
            let c = d.ink2();
            d.icon(RectF::new(chevron.x + 3.0, chevron.y + 3.0, 14.0, 14.0), icon, c);
            d.hit(chevron, Act::Bar(Bar::Replace));
            let x = r.x + 32.0;
            let w = (r.w * 0.42).clamp(180.0, 380.0);
            spots.push(field(d, RectF::new(x, y, w, FIELD_H), &f.query, Focus::Query, "Найти", focused && f.focus == Some(Focus::Query), m));
            let mut tx = x + w + 6.0;
            for (label, on, which) in [("Aa", f.case, Bar::Case), ("Слово", f.word, Bar::Word), (".*", f.regex, Bar::Regex)] {
                tx = toggle(d, tx, y, label, on, which, m) + 4.0;
            }
            // A count is a count; anything else (none found, a regex's error) is a warning.
            let bad = status.chars().next().is_some_and(|c| !c.is_ascii_digit());
            let st = d.ts(12.0, 500, if bad { d.theme.accent.danger } else { d.ink2() });
            let room = (r.x + r.w - 110.0 - tx - 8.0).max(0.0);
            let shown = m.ellipsize(status, room, &st);
            d.line(tx + 8.0, y, FIELD_H, shown, st);
            let right = r.x + r.w - PAD;
            icon_button(d, RectF::new(right - 84.0, y, 28.0, FIELD_H), Icon::ChevronUp, Act::Bar(Bar::Prev));
            icon_button(d, RectF::new(right - 56.0, y, 28.0, FIELD_H), Icon::ChevronDown, Act::Bar(Bar::Next));
            close(d, r, y);
            if f.replace {
                let y2 = y + ROW - 4.0;
                spots.push(field(d, RectF::new(x, y2, w, FIELD_H), &f.with, Focus::With, "Заменить на", focused && f.focus == Some(Focus::With), m));
                let bx = text_button(d, x + w + 6.0, y2, "Заменить", Act::Bar(Bar::ReplaceOne), m);
                text_button(d, bx + 4.0, y2, "Заменить все", Act::Bar(Bar::ReplaceAll), m);
            }
        }
        None => {}
    }
    spots
}

fn close(d: &mut D, r: RectF, y: f32) {
    icon_button(d, RectF::new(r.x + r.w - PAD - 28.0, y, 28.0, FIELD_H), Icon::Close, Act::Bar(Bar::Close));
}

fn icon_button(d: &mut D, r: RectF, icon: Icon, act: Act) {
    if d.hovered(r) {
        let c = d.ink().with_alpha(0.08);
        d.fill("find-btn", r, 7.0, c);
    }
    let c = d.ink2();
    d.icon(RectF::new(r.x + (r.w - 14.0) / 2.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), icon, c);
    d.hit(r, act);
}

/// A toggle at `x`; returns its right edge.
fn toggle(d: &mut D, x: f32, y: f32, label: &str, on: bool, which: Bar, m: &mut dyn Measure) -> f32 {
    let st = d.mono(11.5, if on { d.theme.accent.on_accent } else { d.ink2() });
    let w = (m.text_width(label, &st) + 14.0).max(FIELD_H);
    let r = RectF::new(x, y, w, FIELD_H);
    if on {
        let c = d.acc();
        d.fill("find-on", r, 7.0, c);
    } else if d.hovered(r) {
        let c = d.ink().with_alpha(0.08);
        d.fill("find-tg", r, 7.0, c);
    }
    d.line(x + (w - m.text_width(label, &st)) / 2.0, y, FIELD_H, label, st);
    d.hit(r, Act::Bar(which));
    x + w
}

/// A small text button at `x`; returns its right edge.
fn text_button(d: &mut D, x: f32, y: f32, label: &str, act: Act, m: &mut dyn Measure) -> f32 {
    let st = d.ts(12.0, 500, d.ink());
    let w = m.text_width(label, &st) + 20.0;
    let r = RectF::new(x, y, w, FIELD_H);
    let c = d.ink().with_alpha(if d.hovered(r) { 0.12 } else { 0.07 });
    d.fill("find-txt", r, 7.0, c);
    d.line(x + 10.0, y, FIELD_H, label, st);
    d.hit(r, act);
    x + w
}

/// A field: its plate, its text (the part around the caret when it does
/// not fit), the selection and the caret when it has the keys.
fn field(d: &mut D, r: RectF, f: &Field, which: Focus, placeholder: &str, keys: bool, m: &mut dyn Measure) -> Spot {
    let plate = if d.dark { nova_theme::Color::WHITE.with_alpha(0.07) } else { nova_theme::Color::WHITE.with_alpha(0.85) };
    d.fill("find-field", r, 7.0, plate);
    if keys {
        let c = d.acc().with_alpha(0.55);
        d.plate("find-ring", r, nova_paint::PlateStyle { ring: c, ..nova_paint::PlateStyle::fill(7.0, nova_theme::Color::TRANSPARENT, nova_theme::Color::TRANSPARENT) });
    }
    d.hit(r, Act::Field(which));
    let st: TextStyle = d.ts(12.5, 400, d.ink());
    let x0 = r.x + 8.0;
    let room = r.w - 16.0;
    let text = f.text();
    if text.is_empty() {
        let ph = TextStyle { color: d.ink2().with_alpha(0.7), ..st };
        d.line(x0, r.y, r.h, placeholder.to_string(), ph);
    }
    // Every place between letters and its x from the text's start, from
    // one shaping of the text.
    let stops = m.caret_stops(text, &st);
    let caret_x = stops.iter().find(|s| s.0 == f.caret()).map_or(0.0, |s| s.1);
    // Scrolled so the caret shows.
    let scroll = (caret_x - room + 2.0).max(0.0);
    let first = stops.iter().position(|s| s.1 >= scroll).unwrap_or(0);
    let last = stops.iter().rposition(|s| s.1 - scroll <= room).unwrap_or(stops.len() - 1);
    let (a, z) = (stops[first].0, stops[last].0);
    let base = stops[first].1;
    if let Some(sel) = f.selection().filter(|_| keys) {
        let sx = stops.iter().find(|s| s.0 == sel.start.max(a)).map_or(0.0, |s| s.1) - base;
        let ex = stops.iter().find(|s| s.0 == sel.end.min(z)).map_or(0.0, |s| s.1) - base;
        if ex > sx {
            let c = d.acc().with_alpha(if d.dark { 0.38 } else { 0.24 });
            d.fill("find-sel", RectF::new(x0 + sx, r.y + 5.0, ex - sx, r.h - 10.0), 2.0, c);
        }
    }
    if z > a {
        d.line(x0, r.y, r.h, text[a..z].to_string(), st);
    }
    if keys {
        let c = d.acc();
        d.fill("find-caret", RectF::new(x0 + caret_x - base - 0.75, r.y + 6.0, 1.5, r.h - 12.0), 0.75, c);
    }
    let shown = stops[first..=last].iter().map(|&(i, x)| (i, x0 + x - base)).collect();
    Spot { focus: which, rect: r, stops: shown }
}

impl Spot {
    /// The place nearest to `x` (window px).
    pub fn place(&self, x: f32) -> usize {
        self.stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0, |s| s.0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{frame, tab, texts, theme, Mono};
    use super::super::{body, Act};
    use super::*;
    use crate::wrap::Glyphs;
    use nova_theme::Mode as Theme;

    #[test]
    fn the_bar_shows_its_fields_toggles_and_count() {
        let mut tabs = vec![tab("/p/a.rs", "one two one")];
        let mut f = Find::default();
        f.show(true, Some("one".into()), 0);
        let mut g = Glyphs::new(7.0);
        let mut fr = frame(&mut tabs, &mut g, None);
        fr.find = Some(&mut f);
        let b = body(fr, (900.0, 500.0), &theme(), Theme::Light, &mut Mono);
        let t = texts(&b.prims);
        for want in ["one", "Aa", "Слово", ".*", "Заменить", "Заменить все"] {
            assert!(t.iter().any(|s| s == want), "{want} in {t:?}");
        }
        assert!(t.iter().any(|s| s.contains("из 2") || s == "2"), "the count: {t:?}");
        for a in [Act::Bar(Bar::Case), Act::Bar(Bar::Next), Act::Bar(Bar::Close), Act::Bar(Bar::ReplaceAll), Act::Field(Focus::Query), Act::Field(Focus::With)] {
            assert!(b.hits.iter().any(|h| h.act == a), "{a:?}");
        }
        assert_eq!(b.spots.len(), 2);
        let q = &b.spots[0];
        assert_eq!(q.place(q.rect.x + 8.0 + 7.0 * 1.5 + 1.0), 2, "between the 2nd and 3rd letter");
    }
}
