// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The grouped list of the task's settings, measured as the system's
//! Settings (`nova-shell-ui/src/chrome/settings/form.rs`): a group's title
//! over a plate of radius 14, rows of 44 px split by hairlines set in past
//! their squircles (28 px, radius 7.5, a pastel gradient), the value at the
//! right with › when a press opens a choice. A choice is a row of its own
//! under the one that opened it, its tick in the accent.

use crate::words::repeat as w;
use super::super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::{Icon, PlateStyle, Toggle};
use nova_theme::Color;

const ROW: f32 = 44.0;
const CHOICE: f32 = 40.0;
const RADIUS: f32 = 14.0;
const IC: f32 = 28.0;
const IC_R: f32 = 7.5;
const PAD: f32 = 12.0;
/// A group's title: its line, and the gap under it to the plate.
const HEAD: f32 = 22.0;
const HEAD_GAP: f32 = 4.0;
/// Between groups.
const GAP: f32 = 22.0;
const NOTE: f32 = 17.0;
/// A time of day's chip.
const TIME: (f32, f32) = (64.0, 30.0);

/// What a row shows at its right.
pub(super) enum Value {
    /// Its value, and › for the choice it opens.
    More(String),
    /// Its value, nothing to choose.
    Plain(String),
}

/// A group being drawn: its plate goes under its rows when it ends.
pub(super) struct Group {
    x: f32,
    w: f32,
    top: f32,
    y: f32,
    rows: usize,
    /// Where its prims start: the plate is put before them.
    from: usize,
}

impl Group {
    /// A group titled `title` (none: no title) at `y`.
    pub(super) fn new(b: &mut B, title: &str, x: f32, y: f32, w: f32) -> Group {
        let mut y = y;
        if !title.is_empty() {
            let st = b.ts(13.0, 600, b.text1());
            b.line(x + 2.0, y, HEAD, title, st);
            y += HEAD + HEAD_GAP;
        }
        Group { x, w, top: y, y, rows: 0, from: b.out.len() }
    }

    /// Before each row but the first: a hairline from past the squircles.
    fn split(&mut self, b: &mut B, indent: f32) {
        if self.rows > 0 {
            let c = b.p.line;
            let from = self.x + indent;
            b.plate("rp-line", RectF::new(from, self.y - 0.5, self.x + self.w - PAD - from, 1.0), PlateStyle::fill(0.0, c, c));
        }
        self.rows += 1;
    }

    /// A row: its squircle, its label and value; `open`: its choice shows.
    #[allow(clippy::too_many_arguments)] // a row of the list: its tag, glyph, colours, words, value, press and state, and the measure
    pub(super) fn row(&mut self, b: &mut B, tag: &str, icon: Icon, colors: [Color; 2], label: &str, value: Value, action: BrainAction, open: bool, m: &mut dyn Measure) {
        self.split(b, PAD + IC + 12.0);
        let r = RectF::new(self.x, self.y, self.w, ROW);
        let lit = matches!(value, Value::More(_));
        if lit {
            hover(b, r);
        }
        b.hit(r, action);
        squircle(b, tag, RectF::new(r.x + PAD, r.y + (ROW - IC) / 2.0, IC, IC), icon, colors);
        let x = r.x + PAD + IC + 12.0;
        let st = b.ts(14.0, 400, b.text1());
        let lw = m.text_width(label, &st);
        b.line(x, r.y, ROW, label, st);
        let mut right = r.x + r.w - PAD;
        let text = match value {
            Value::More(v) => {
                let chev = if open { Icon::ChevronDown } else { Icon::ChevronRight };
                b.icon(RectF::new(right - 10.0, r.y + (ROW - 10.0) / 2.0, 10.0, 10.0), chev, b.p.text_tertiary);
                right -= 18.0;
                v
            }
            Value::Plain(v) => v,
        };
        let vs = b.ts(14.0, 400, b.text2());
        let room = right - (x + lw + 16.0);
        if room > 24.0 {
            let shown = m.ellipsize(&text, room, &vs);
            let w = m.text_width(&shown, &vs);
            b.line(right - w, r.y, ROW, shown, vs);
        }
        self.y += ROW;
    }

    /// A row with a switch at its right: on or off at a press.
    #[allow(clippy::too_many_arguments)] // a row of the list: its tag, glyph, colours, words, state, press, and the measure
    pub(super) fn switch(&mut self, b: &mut B, tag: &str, icon: Icon, colors: [Color; 2], label: &str, on: bool, action: BrainAction, m: &mut dyn Measure) {
        self.split(b, PAD + IC + 12.0);
        let r = RectF::new(self.x, self.y, self.w, ROW);
        b.hit(r, action);
        squircle(b, tag, RectF::new(r.x + PAD, r.y + (ROW - IC) / 2.0, IC, IC), icon, colors);
        let x = r.x + PAD + IC + 12.0;
        let (id, ground) = (b.id(&format!("{tag}-switch")), b.ground());
        let (sw, sh) = nova_paint::toggle::SIZE;
        let tx = r.x + r.w - PAD - sw;
        b.out.extend(Toggle::new(on).prims(&id, tx, r.y + (ROW - sh) / 2.0, b.theme.accent.chosen, Color::WHITE, &ground));
        let st = b.ts(14.0, 400, b.text1());
        b.line(x, r.y, ROW, m.ellipsize(label, tx - x - 12.0, &st), st);
        self.y += ROW;
    }

    /// A choice under the row that opened it: its squircle, words, what it
    /// means at the right, and a tick on the one in force.
    #[allow(clippy::too_many_arguments)] // a choice: glyph, colours, words, what they mean, the tick, the press, and the measure
    pub(super) fn choice(&mut self, b: &mut B, icon: Icon, colors: [Color; 2], text: &str, sub: &str, on: bool, action: BrainAction, m: &mut dyn Measure) {
        self.split(b, PAD + IC + 12.0);
        let r = RectF::new(self.x, self.y, self.w, CHOICE);
        hover(b, r);
        b.hit(r, action);
        let s = 22.0;
        squircle(b, "rp-choice-ic", RectF::new(r.x + PAD + (IC - s) / 2.0, r.y + (CHOICE - s) / 2.0, s, s), icon, colors);
        let x = r.x + PAD + IC + 12.0;
        let st = b.ts(13.5, if on { 600 } else { 400 }, b.text1());
        let tw = m.text_width(text, &st);
        b.line(x, r.y, CHOICE, text, st);
        let mut right = r.x + r.w - PAD;
        if on {
            b.icon(RectF::new(right - 13.0, r.y + (CHOICE - 13.0) / 2.0, 13.0, 13.0), Icon::Check, b.theme.accent.chosen[1]);
        }
        right -= 22.0;
        if !sub.is_empty() {
            let ss = b.ts(12.5, 400, b.text2());
            let room = right - (x + tw + 12.0);
            if room > 24.0 {
                let shown = m.ellipsize(sub, room, &ss);
                let w = m.text_width(&shown, &ss);
                b.line(right - w, r.y, CHOICE, shown, ss);
            }
        }
        self.y += CHOICE;
    }

    /// Times of day as chips under their row, the one in force lit.
    pub(super) fn times(&mut self, b: &mut B, times: &[String], on: Option<usize>, action: impl Fn(usize) -> BrainAction, m: &mut dyn Measure) {
        self.split(b, PAD);
        let (mut x, mut y) = (self.x + PAD, self.y + 8.0);
        for (i, t) in times.iter().enumerate() {
            if x + TIME.0 > self.x + self.w - PAD {
                x = self.x + PAD;
                y += TIME.1 + 6.0;
            }
            let r = RectF::new(x, y, TIME.0, TIME.1);
            let chosen = on == Some(i);
            let st = if chosen {
                let [top, bottom] = b.theme.accent.chosen;
                b.plate("rp-time-on", r, PlateStyle { rim: Color::WHITE.with_alpha(0.45), ..PlateStyle::fill(r.h / 2.0, top, bottom) });
                b.ts(13.0, 600, Color::WHITE)
            } else {
                b.raised("rp-time", r, r.h / 2.0);
                b.ts(13.0, 500, b.text1())
            };
            let w = m.text_width(t, &st);
            b.line(r.x + (r.w - w) / 2.0, r.y, r.h, t.as_str(), st);
            b.hit(r, action(i));
            x += TIME.0 + 6.0;
        }
        self.y = y + TIME.1 + 10.0;
    }

    /// A row of words: what at the left, how at the right (a run); `tag`
    /// makes it a line of its own in the accessibility tree.
    pub(super) fn text(&mut self, b: &mut B, what: &str, how: &str, tag: BrainAction, m: &mut dyn Measure) {
        self.split(b, PAD);
        let r = RectF::new(self.x, self.y, self.w, ROW - 4.0);
        b.hit(r, tag);
        let st = b.ts(13.5, 400, b.text1());
        let hs = b.ts(12.5, 400, if how == nova_brain::words::repeat::skipped() { b.theme.accent.warning } else { b.text2() });
        let hw = m.text_width(how, &hs).min(r.w * 0.6);
        // What first, so a reader says it first.
        b.line(r.x + PAD, r.y, r.h, m.ellipsize(what, r.w - 3.0 * PAD - hw, &st), st);
        b.line(r.x + r.w - PAD - hw, r.y, r.h, m.ellipsize(how, hw + 1.0, &hs), hs);
        self.y += r.h;
    }

    /// A row that removes: its words in red, centred.
    pub(super) fn danger(&mut self, b: &mut B, label: &str, action: BrainAction, m: &mut dyn Measure) {
        self.split(b, PAD);
        let r = RectF::new(self.x, self.y, self.w, ROW);
        hover(b, r);
        b.hit(r, action);
        let st = b.ts(14.0, 500, b.theme.accent.danger);
        let w = m.text_width(label, &st);
        b.line(r.x + (r.w - w) / 2.0, r.y, ROW, label, st);
        self.y += ROW;
    }

    /// The group ends: its plate under its rows, `notes` under it; returns
    /// where the next group starts.
    pub(super) fn end(self, b: &mut B, notes: &[&str], m: &mut dyn Measure) -> f32 {
        let rows = b.out.split_off(self.from);
        let r = RectF::new(self.x, self.top, self.w, self.y - self.top);
        let fill = b.p.tile_top;
        b.drops("rp-group", r, RADIUS, &[(1.0, 2.0, 0.0, b.p.shadow_soft)]);
        b.plate("rp-group", r, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(RADIUS, fill, fill) });
        // The rows' tints are cut to the plate's corners by drawing them inside it.
        b.out.extend(rows);
        let mut y = self.y + 6.0;
        let st = b.ts(12.0, 400, b.text2());
        for note in notes {
            for line in nova_paint::wrap::ranges(note, self.w - 8.0, &st, m) {
                b.line(self.x + 4.0, y, NOTE, note[line].trim_end(), st);
                y += NOTE;
            }
        }
        y + GAP - 6.0
    }
}

/// «Задание»: a title and the words in a plate, at most `lines` lines.
pub(super) fn words(b: &mut B, title: &str, text: &str, lines: usize, r: RectF, m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(b, title, r.x, r.y, r.w);
    let st = b.ts(13.5, 400, b.text1());
    let line = 19.0;
    let mut wrapped: Vec<String> = Vec::new();
    for para in text.lines() {
        for range in nova_paint::wrap::ranges(para, r.w - 2.0 * PAD, &st, m) {
            wrapped.push(para[range].trim_end().to_string());
        }
    }
    if wrapped.len() > lines {
        wrapped.truncate(lines);
        if let Some(last) = wrapped.last_mut() {
            *last = m.ellipsize(&format!("{last}…"), r.w - 2.0 * PAD, &st);
        }
    }
    let mut y = g.y + 10.0;
    for l in wrapped {
        b.line(r.x + PAD, y, line, l, st);
        y += line;
    }
    g.y = y + 10.0;
    g.rows = 1;
    g.end(b, &[w::task_words_note()], m)
}

/// A pastel squircle with a white glyph, as Settings' section icons.
fn squircle(b: &mut B, tag: &str, r: RectF, icon: Icon, [top, bottom]: [Color; 2]) {
    let radius = r.w * (IC_R / IC);
    b.drops(tag, r, radius, &[(1.0, 2.0, 0.0, b.p.shadow_soft)]);
    b.plate(tag, r, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(radius, top, bottom) });
    let g = (r.w * 0.6).round();
    b.icon(RectF::new(r.x + (r.w - g) / 2.0, r.y + (r.h - g) / 2.0, g, g), icon, Color::WHITE);
}

/// The row under the pointer, tinted.
fn hover(b: &mut B, r: RectF) {
    if b.hover.is_some_and(|(x, y)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h) {
        let c = b.p.hover;
        b.plate("rp-hover", r, PlateStyle::fill(0.0, c, c));
    }
}
