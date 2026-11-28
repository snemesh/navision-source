// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menus of the composer's chips, as Claude Code's:
//! a solid card opening up from
//! its chip, a muted caption, rows of 32 px with a tick in the accent at the
//! right of the one in force, a row under the pointer tinted. Which chip's
//! menu is open is the app's ([`nova_brain::models::Chip`]); what each lists
//! is its own module: the model with its efforts' flyout (`model`), the
//! permission modes (`mode`), a new chat's folder (`folder`), what «+»
//! adds to the draft (`add`). A row may open a flyout beside the menu
//! (`flyout`). The lit rows are the app's ([`nova_brain::models::ModelMenu::row`]),
//! set by the window's pointer and arrows. A press anywhere else closes it.

mod add;
mod context;
mod flyout;
mod folder;
mod limit;
mod mode;
mod model;
mod repeat;
mod who;
#[cfg(test)]
mod tests;

pub(crate) use flyout::{side_of, Side};
pub(super) use mode::label as mode_label;
pub(crate) use model::{chip_words, tip as model_tip};

use super::{composer::Placed, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{models::Chip, BrainApp};
use nova_paint::{Icon, PlateStyle};

const PAD: f32 = 6.0;
const ROW: f32 = 32.0;
/// A caption's row, «Модель · этот чат».
const TITLE_ROW: f32 = 26.0;
/// A mode: its name over what it does.
const TWO: f32 = 50.0;
/// A choice with its squircle, and the squircle.
const BADGED: f32 = 38.0;
const BADGE: f32 = 24.0;
/// A choice with its squircle in a menu too short for all at [`ROW`]: the
/// squircle still stands in it with 2 px over and under.
const TIGHT: f32 = 28.0;
const SEPARATOR: f32 = 11.0;
const WHY_LINE: f32 = 17.0;
/// The words of a row: in from its edge, and the room its tick takes.
const IN: f32 = 10.0;
const TICK: f32 = 30.0;
/// Between the chip and the menu over it.
const GAP: f32 = 6.0;
const RADIUS: f32 = 12.0;
/// The narrowest a menu goes, as Claude Code's model menu.
const LEAST: f32 = 240.0;
/// The widest words wrap at in a menu's note.
const WHY_MEASURE: f32 = 280.0;

/// One line of a chip's menu.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    Caption(String),
    /// Words to pick: what a press does, the tick on it, and a value with a
    /// chevron at the right (a row that opens a flyout; `on`: it is open).
    Item { text: String, action: BrainAction, on: bool, value: Option<String> },
    /// A mode: its name, what it does under it.
    Two { text: String, sub: String, action: BrainAction, on: bool },
    /// Words to pick with the key that does the same at the right («/», «@»).
    Keyed { text: String, key: &'static str, action: BrainAction },
    /// A choice with its pastel squircle: its words, what they mean at the
    /// right, the tick on the one in force («Повторять»).
    Badged { text: String, sub: String, icon: Icon, pastel: crate::ui::panes::repeat::Pastel, action: BrainAction, on: bool },
    /// Words that do nothing (models being read, the profile's model).
    Quiet(String),
    /// A few muted words, wrapped (what an effort costs; when a choice counts).
    Why(String),
    /// Words and a value over a bar filled `part` of the way (how full the context is).
    Meter(Meter),
    Separator,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Meter {
    part: f32,
    text: String,
    value: String,
    /// A few muted words under the bar (when a limit starts over); empty: none.
    note: String,
    /// How near the end it is: the bar in the warning's colours from [`Tone::Warn`].
    tone: Tone,
}

/// How near its end a meter is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Tone {
    #[default]
    Calm,
    Warn,
    Full,
}

/// A meter: its words over its bar, and its note under it.
const METER: f32 = 46.0;
const METER_NOTE: f32 = 18.0;
const BAR: f32 = 6.0;

fn item(text: impl Into<String>, action: BrainAction, on: bool) -> Line {
    Line::Item { text: text.into(), action, on, value: None }
}

/// The open chip's menu.
fn chip_lines(app: &BrainApp) -> Vec<Line> {
    match app.menu.chip {
        Chip::Model => model::lines(app),
        Chip::Mode => mode::lines(app),
        Chip::Folder => folder::lines(app),
        Chip::Add => add::lines(app),
        Chip::Repeat => repeat::lines(app),
        Chip::Who => who::lines(app),
        Chip::Context => context::lines(app),
        Chip::Limit => limit::lines(app),
    }
}

/// What the open menu offers to pick, in order (the rows
/// [`nova_brain::models::ModelMenu::row`] counts).
pub(crate) fn rows(app: &BrainApp) -> Vec<BrainAction> {
    flyout::rows(&chip_lines(app))
}

/// What the open flyout offers to pick, in order (none open: nothing).
pub(crate) fn flyout_rows(app: &BrainApp) -> Vec<BrainAction> {
    app.menu.flyout.map_or_else(Vec::new, |f| flyout::rows(&flyout::lines(app, f)))
}

/// The menu open over its chip, if one is, and its flyout.
pub(super) fn menu(b: &mut B, app: &BrainApp, placed: &Placed, body: RectF, m: &mut dyn Measure) {
    if !app.menu.open {
        return;
    }
    // Under the menu, everything closes it.
    b.hit(body, BrainAction::CloseMenu);
    let at = match app.menu.chip {
        Chip::Model => Anchor::Right(placed.model),
        Chip::Mode => Anchor::Left(placed.mode),
        Chip::Folder => Anchor::Left(placed.folder),
        Chip::Add => Anchor::Left(placed.add),
        Chip::Repeat => Anchor::Left(placed.repeat),
        Chip::Who => Anchor::Right(placed.who),
        Chip::Context => Anchor::Right(placed.context),
        // No chip, no menu: limits whose every window started over.
        Chip::Limit => match placed.limit {
            Some(at) => Anchor::Right(at),
            None => return,
        },
    };
    let card = card(b, &chip_lines(app), at, placed.rect.y + placed.rect.h, body, app.menu.row, m);
    if let Some(f) = app.menu.flyout {
        let lines = flyout::lines(app, f);
        let w = width(b, &lines, m);
        let h = height(b, &lines, w, m);
        let r = flyout::place(card, side_of(card, body), w, h, body);
        draw(b, &lines, &Fit::all(lines.len()), r, app.menu.sub_row, m);
    }
}

/// Where a menu opens: over its chip, the edge it keeps in line with it.
enum Anchor {
    Left(RectF),
    Right(RectF),
}

/// A menu of `lines` over its chip, kept inside `body`; where it went.
/// A chip under the box (`box_bottom`) has its menu's foot on the box's,
/// one line for both, so their shadows do not stand at two heights; one
/// in the box («+») has it over itself.
fn card(b: &mut B, lines: &[Line], at: Anchor, box_bottom: f32, body: RectF, lit: Option<usize>, m: &mut dyn Measure) -> RectF {
    let w = width(b, lines, m).min(body.w - 16.0);
    let chip = match at {
        Anchor::Left(c) | Anchor::Right(c) => c,
    };
    let bottom = if chip.y >= box_bottom { box_bottom } else { chip.y - GAP };
    let room = bottom - body.y - 8.0;
    let fit = fit(b, lines, w, room, m);
    let shown = lines.iter().zip(&fit.hidden).filter(|(_, h)| !**h).map(|(l, _)| line_height(b, l, w, fit.badged, m)).sum::<f32>();
    let h = (2.0 * PAD + shown).min(room);
    let x = match at {
        Anchor::Left(c) => c.x,
        Anchor::Right(c) => c.x + c.w - w,
    };
    let x = x.clamp(body.x + 8.0, (body.x + body.w - w - 8.0).max(body.x + 8.0));
    let r = RectF::new(x, bottom - h, w, h);
    draw(b, lines, &fit, r, lit, m);
    r
}

/// How a card's lines stand in its room ([`fit`]).
struct Fit {
    /// Lines left out.
    hidden: Vec<bool>,
    /// The height of a choice with its squircle: [`BADGED`], closed up to
    /// [`ROW`] or, tighter still, [`TIGHT`].
    badged: f32,
}

impl Fit {
    /// Every line, at its full height.
    fn all(n: usize) -> Self {
        Self { hidden: vec![false; n], badged: BADGED }
    }
}

/// A row to pick that a list may give up when the card is short: plain
/// words or a choice with its squircle (#2138), not one opening a flyout.
fn listed(l: &Line) -> bool {
    matches!(l, Line::Item { value: None, .. } | Line::Badged { .. })
}

/// A row to pick in force: a list keeps it.
fn ticked(l: &Line) -> bool {
    matches!(l, Line::Item { on: true, .. } | Line::Badged { on: true, .. })
}

/// How `lines` stand in a card `w` wide and `room` px high: all, as they
/// are, while they fit; else, until they do, the choices with squircles
/// close up, the notes, captions, rules and the words that do nothing go
/// (the unusable agent's name with its why), the choices close up tighter,
/// and only then the longest list gives up its last rows
/// — never one ticked, a list's first or the menu's last line. So the recent
/// folders shorten and «Выбрать папку…» under them stays (#878), and «Кто
/// делает» keeps «Серверы моделей…» (#2138). What still does not fit is cut
/// at the foot ([`draw`]).
fn fit(b: &B, lines: &[Line], w: f32, room: f32, m: &mut dyn Measure) -> Fit {
    let mut fit = Fit::all(lines.len());
    let total = |fit: &Fit, m: &mut dyn Measure| {
        2.0 * PAD + lines.iter().zip(&fit.hidden).filter(|(_, h)| !**h).map(|(l, _)| line_height(b, l, w, fit.badged, m)).sum::<f32>()
    };
    if total(&fit, m) <= room {
        return fit;
    }
    fit.badged = ROW;
    let last = lines.len().saturating_sub(1);
    // Notes first, from the foot up, the caption last of them: they tell,
    // they are not picked (the chip says what the menu is).
    for k in (0..lines.len()).rev() {
        if total(&fit, m) <= room {
            return fit;
        }
        if k != last && matches!(lines[k], Line::Why(_) | Line::Quiet(_) | Line::Caption(_) | Line::Separator) {
            fit.hidden[k] = true;
        }
    }
    fit.badged = TIGHT;
    while total(&fit, m) > room {
        // The lists: runs of rows to pick, each by its shown rows.
        let mut best: Option<(usize, usize)> = None;
        let mut i = 0;
        while i < lines.len() {
            let start = i;
            while i < lines.len() && listed(&lines[i]) {
                i += 1;
            }
            let shown = (start..i).filter(|&k| !fit.hidden[k]).count();
            if shown > 1 && best.is_none_or(|(_, n)| shown > n) {
                best = Some((start, shown));
            }
            i = i.max(start + 1);
        }
        let Some((start, _)) = best else { break };
        let end = (start..lines.len()).find(|&k| !listed(&lines[k])).unwrap_or(lines.len());
        let Some(k) = (start + 1..end).rev().find(|&k| !fit.hidden[k] && k != last && !ticked(&lines[k])) else { break };
        fit.hidden[k] = true;
    }
    fit
}

/// How wide `lines` want their card: their widest words, a tick's room.
fn width(b: &B, lines: &[Line], m: &mut dyn Measure) -> f32 {
    let (item, sub, cap) = (b.ts(14.0, 400, b.text1()), b.ts(12.5, 400, b.text2()), b.ts(12.5, 400, b.text2()));
    let widest = lines
        .iter()
        .map(|l| match l {
            Line::Caption(t) => m.text_width(t, &cap),
            Line::Item { text, value, .. } => m.text_width(text, &item) + value.as_ref().map_or(0.0, |v| m.text_width(v, &cap) + 32.0),
            Line::Two { text, sub: s, .. } => m.text_width(text, &item).max(m.text_width(s, &sub)),
            Line::Badged { text, sub: s, .. } => BADGE + 10.0 + m.text_width(text, &item) + 16.0 + m.text_width(s, &sub),
            Line::Keyed { text, key, .. } => m.text_width(text, &item) + m.text_width(key, &cap) + 24.0,
            Line::Quiet(t) => m.text_width(t, &item),
            Line::Why(_) => WHY_MEASURE,
            Line::Meter(meter) => m.text_width(&meter.text, &item) + 16.0 + m.text_width(&meter.value, &item),
            Line::Separator => 0.0,
        })
        .fold(0.0, f32::max);
    (widest + IN + TICK + 2.0 * PAD).max(LEAST)
}

/// A line's height, a choice with its squircle `badged` high ([`Fit`]).
fn line_height(b: &B, line: &Line, w: f32, badged: f32, m: &mut dyn Measure) -> f32 {
    match line {
        Line::Caption(_) => TITLE_ROW,
        Line::Item { .. } | Line::Keyed { .. } | Line::Quiet(_) => ROW,
        Line::Badged { .. } => badged,
        Line::Two { .. } => TWO,
        Line::Meter(meter) => METER + if meter.note.is_empty() { 0.0 } else { METER_NOTE },
        Line::Why(t) => why_lines(b, t, w, m).len() as f32 * WHY_LINE + 10.0,
        Line::Separator => SEPARATOR,
    }
}

fn height(b: &B, lines: &[Line], w: f32, m: &mut dyn Measure) -> f32 {
    2.0 * PAD + lines.iter().map(|l| line_height(b, l, w, BADGED, m)).sum::<f32>()
}

fn why_style(b: &B) -> nova_paint::TextStyle {
    b.ts(12.5, 400, b.text2())
}

fn why_lines(b: &B, text: &str, w: f32, m: &mut dyn Measure) -> Vec<String> {
    let st = why_style(b);
    nova_paint::wrap::ranges(text, w - 2.0 * PAD - 2.0 * IN, &st, m).into_iter().map(|r| text[r].trim_end().to_string()).collect()
}

/// The card and its lines in `r`, the `lit`-th row to pick tinted; lines
/// `hidden` ([`fit`]) and past its foot are left out (a hidden row still
/// counts among the rows to pick, as the keys do).
fn draw(b: &mut B, lines: &[Line], fit: &Fit, r: RectF, lit: Option<usize>, m: &mut dyn Measure) {
    // Solid, not glass: the chat behind must not show through the words.
    let fill = b.p.solid_window.with_alpha(1.0);
    let drops = [(1.0, 0.0, 0.0, b.p.edge), (14.0, 32.0, -10.0, b.p.shadow)];
    b.drops("menu", r, RADIUS, &drops);
    b.plate("menu", r, PlateStyle { rim: b.p.rim, ring: b.p.hair_soft, ..PlateStyle::fill(RADIUS, fill, fill) });
    b.hit(r, BrainAction::Menu);
    let mut y = r.y + PAD;
    let mut pick = 0;
    for (k, line) in lines.iter().enumerate() {
        let picked = matches!(line, Line::Item { .. } | Line::Two { .. } | Line::Keyed { .. } | Line::Badged { .. });
        if fit.hidden.get(k).copied().unwrap_or(false) {
            pick += usize::from(picked);
            continue;
        }
        let lh = line_height(b, line, r.w, fit.badged, m);
        if y + lh > r.y + r.h - PAD + 0.5 {
            break;
        }
        let row = RectF::new(r.x + PAD, y, r.w - 2.0 * PAD, lh);
        if picked {
            if lit == Some(pick) {
                let tint = b.p.hover;
                b.plate("menu-lit", row, PlateStyle::fill(8.0, tint, tint));
            }
            pick += 1;
        }
        draw_line(b, line, row, m);
        y += lh;
    }
}

fn draw_line(b: &mut B, line: &Line, row: RectF, m: &mut dyn Measure) {
    match line {
        Line::Caption(text) => {
            let st = b.ts(12.5, 400, b.text2());
            let shown = m.ellipsize(text, row.w - 2.0 * IN, &st);
            b.said(RectF::new(row.x + IN, row.y + 2.0, row.w - 2.0 * IN, row.h - 2.0), shown, text.clone(), st);
        }
        Line::Item { text, action, on, value } => {
            // The words first, then the value: read in that order.
            let st = b.ts(14.0, 400, b.text1());
            let vs = b.ts(14.0, 400, b.text2());
            let vx = row.x + row.w - IN - 18.0 - value.as_ref().map_or(0.0, |v| m.text_width(v, &vs));
            let room = if value.is_some() { vx - row.x - IN - 8.0 } else { row.w - IN - TICK };
            b.line(row.x + IN, row.y, row.h, m.ellipsize(text, room, &st), st);
            if let Some(v) = value {
                b.line(vx, row.y, row.h, v.clone(), vs);
                b.icon(RectF::new(row.x + row.w - IN - 12.0, row.y + (row.h - 12.0) / 2.0, 12.0, 12.0), Icon::ChevronRight, b.text2());
            } else if *on {
                tick(b, row);
            }
            b.hit(row, action.clone());
        }
        Line::Two { text, sub, action, on } => {
            if *on {
                tick(b, row);
            }
            let (st, ss) = (b.ts(14.0, 400, b.text1()), b.ts(12.5, 400, b.text2()));
            let room = row.w - IN - TICK;
            b.line(row.x + IN, row.y + 6.0, 20.0, m.ellipsize(text, room, &st), st);
            b.line(row.x + IN, row.y + 25.0, 18.0, m.ellipsize(sub, room, &ss), ss);
            b.hit(row, action.clone());
        }
        Line::Badged { text, sub, icon, pastel, action, on } => {
            let [top, bottom] = pastel.of(&b.theme.accent);
            let s = RectF::new(row.x + IN - 2.0, row.y + (row.h - BADGE) / 2.0, BADGE, BADGE);
            b.drops("menu-badge", s, 6.0, &[(1.0, 2.0, 0.0, b.p.shadow_soft)]);
            b.plate("menu-badge", s, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(6.0, top, bottom) });
            b.icon(RectF::new(s.x + 5.0, s.y + 5.0, BADGE - 10.0, BADGE - 10.0), *icon, nova_theme::Color::WHITE);
            if *on {
                tick(b, row);
            }
            let (st, ss) = (b.ts(14.0, if *on { 600 } else { 400 }, b.text1()), b.ts(12.5, 400, b.text2()));
            let x = s.x + BADGE + 10.0;
            let tw = m.text_width(text, &st);
            b.line(x, row.y, row.h, text.clone(), st);
            let right = row.x + row.w - TICK;
            let room = right - (x + tw + 12.0);
            if room > 24.0 {
                let shown = m.ellipsize(sub, room, &ss);
                let w = m.text_width(&shown, &ss);
                b.line(right - w, row.y, row.h, shown, ss);
            }
            b.hit(row, action.clone());
        }
        Line::Keyed { text, key, action } => {
            let (st, ks) = (b.ts(14.0, 400, b.text1()), b.ts(13.0, 400, b.text2()));
            let kx = row.x + row.w - IN - m.text_width(key, &ks);
            b.line(row.x + IN, row.y, row.h, m.ellipsize(text, kx - row.x - IN - 8.0, &st), st);
            b.line(kx, row.y, row.h, *key, ks);
            b.hit(row, action.clone());
        }
        Line::Quiet(text) => {
            let st = b.ts(14.0, 400, b.text2());
            let shown = m.ellipsize(text, row.w - 2.0 * IN, &st);
            b.said(RectF::new(row.x + IN, row.y, row.w - 2.0 * IN, row.h), shown, text.clone(), st);
        }
        Line::Why(text) => {
            let st = why_style(b);
            for (k, l) in why_lines(b, text, row.w + 2.0 * PAD, m).into_iter().enumerate() {
                b.line(row.x + IN, row.y + 5.0 + k as f32 * WHY_LINE, WHY_LINE, l, st);
            }
            b.tell(row, text.clone());
        }
        Line::Meter(meter) => {
            let (st, vs) = (b.ts(14.0, 400, b.text1()), b.ts(14.0, 600, b.text1()));
            let vw = m.text_width(&meter.value, &vs);
            b.line(row.x + IN, row.y + 4.0, 22.0, m.ellipsize(&meter.text, row.w - 2.0 * IN - vw - 12.0, &st), st);
            b.line(row.x + row.w - IN - vw, row.y + 4.0, 22.0, meter.value.clone(), vs);
            let bar = RectF::new(row.x + IN, row.y + 32.0, row.w - 2.0 * IN, BAR);
            let track = b.p.track;
            b.plate("menu-meter", bar, PlateStyle::fill(BAR / 2.0, track, track));
            let part = meter.part.clamp(0.0, 1.0);
            if part > 0.0 {
                let (from, to) = match meter.tone {
                    Tone::Calm => (b.theme.accent.agent_from, b.theme.accent.agent_to),
                    Tone::Warn => (b.theme.accent.warning, b.theme.accent.warning),
                    Tone::Full => (b.theme.accent.danger, b.theme.accent.danger),
                };
                let fill = RectF::new(bar.x, bar.y, (bar.w * part).max(BAR), BAR);
                b.plate("menu-meter-used", fill, PlateStyle { across: true, ..PlateStyle::fill(BAR / 2.0, from, to) });
            }
            if !meter.note.is_empty() {
                let ns = why_style(b);
                b.line(row.x + IN, bar.y + BAR + 4.0, METER_NOTE, m.ellipsize(&meter.note, row.w - 2.0 * IN, &ns), ns);
            }
            let note = if meter.note.is_empty() { String::new() } else { format!(" · {}", meter.note) };
            b.tell(row, format!("{}: {}{note}", meter.text, meter.value));
        }
        Line::Separator => {
            let c = b.p.hair_soft;
            b.plate("menu-rule", RectF::new(row.x + IN, row.y + (row.h - 1.0) / 2.0, row.w - 2.0 * IN, 1.0), PlateStyle::fill(0.0, c, c));
        }
    }
}

/// The tick of the one in force, in the accent, as Claude Code's.
fn tick(b: &mut B, row: RectF) {
    b.icon(RectF::new(row.x + row.w - IN - 16.0, row.y + (row.h - 16.0) / 2.0, 16.0, 16.0), Icon::Check, b.theme.accent.nova);
}
