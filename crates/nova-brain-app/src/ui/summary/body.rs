// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The body of the «Итог» card laid out as rows: the lead in larger words,
//! each section under a round tinted badge with its points beside dots of
//! its colour, and the verdict — may the chat be closed — as a tinted pill
//! with its reason at the foot. The rows are measured here and drawn by
//! [`draw`]; what does not fit the card's height ends in «…», the verdict
//! always shows.

use super::super::B;
use crate::words::ui as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::summary::{parse, Kind, Summary, Verdict};
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;

/// A point's line, and a lead's.
pub(super) const LINE: f32 = 20.0;
const LEAD: f32 = 22.0;
/// A section's heading row and its round badge.
const HEAD: f32 = 28.0;
const BADGE: f32 = 20.0;
/// From the badge's left to the words of the heading and of the points.
pub(super) const INDENT: f32 = 28.0;
/// Between the lead and a section, and between sections.
const GAP: f32 = 10.0;
/// Between two points of a section.
const BETWEEN: f32 = 4.0;
/// The verdict's foot: a hairline, then the pill.
pub(super) const FOOT: f32 = 44.0;
const PILL: f32 = 26.0;
/// Most lines of the lead and of one point: a summary is short, a longer
/// one is cut with «…» («Скопировать» takes it whole).
const LEAD_LINES: usize = 4;
const POINT_LINES: usize = 3;

/// A row of the card's body.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Row {
    Lead(String),
    Head(Kind, String),
    /// A line of a point; `first`: its dot.
    Point { text: String, kind: Kind, first: bool },
    /// Being made, or why there is none (`true`: an error).
    Note(String, bool),
    Gap(f32),
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Lead(_) => LEAD,
            Row::Head(..) => HEAD,
            Row::Point { .. } | Row::Note(..) => LINE,
            Row::Gap(h) => *h,
        }
    }
}

/// The body of `s` laid out `w` wide: its rows and its verdict.
pub(super) fn rows(b: &B, s: &Summary, w: f32, m: &mut dyn Measure) -> (Vec<Row>, Option<(Verdict, String)>) {
    let text = match &s.text {
        None => return (vec![Row::Note(w::summary_waiting().into(), false)], None),
        Some(Err(why)) => {
            let st = b.ts(13.0, 500, b.theme.accent.danger);
            return (nova_paint::wrap::lines(why, w, 3, &st, m).lines.into_iter().map(|l| Row::Note(l, true)).collect(), None);
        }
        Some(Ok(text)) => text,
    };
    let parsed = parse(text);
    let mut out = Vec::new();
    let lead = lead_style(b);
    for l in nova_paint::wrap::lines(&parsed.lead, w, LEAD_LINES, &lead, m).lines.into_iter().filter(|l| !l.is_empty()) {
        out.push(Row::Lead(l));
    }
    let words = point_style(b);
    for sec in &parsed.sections {
        if !out.is_empty() {
            out.push(Row::Gap(GAP));
        }
        if !sec.title.is_empty() {
            out.push(Row::Head(sec.kind, sec.title.clone()));
        }
        for (k, p) in sec.points.iter().enumerate() {
            if k > 0 {
                out.push(Row::Gap(BETWEEN));
            }
            for (i, l) in nova_paint::wrap::lines(p, w - INDENT, POINT_LINES, &words, m).lines.into_iter().enumerate() {
                out.push(Row::Point { text: l, kind: sec.kind, first: i == 0 });
            }
        }
    }
    (out, parsed.verdict)
}

/// The rows' height, gaps and all.
pub(super) fn height(rows: &[Row]) -> f32 {
    rows.iter().map(Row::height).sum()
}

/// `rows` cut to `room` px: those that fit, and whether some did not.
pub(super) fn fit(rows: &[Row], room: f32) -> (&[Row], bool) {
    let mut used = 0.0;
    let n = rows.iter().take_while(|r| {
        used += r.height();
        used <= room
    });
    let n = n.count();
    // Keep a line for «…» when cut, and no gap at the end.
    let mut n = if n < rows.len() { n.saturating_sub(1) } else { n };
    while n > 0 && matches!(rows[n - 1], Row::Gap(_) | Row::Head(..)) && n < rows.len() {
        n -= 1;
    }
    (&rows[..n], n < rows.len())
}

fn lead_style(b: &B) -> nova_paint::TextStyle {
    b.ts(14.5, 500, b.text1())
}

fn point_style(b: &B) -> nova_paint::TextStyle {
    b.ts(13.5, 400, b.text1())
}

/// A section's colour and badge.
fn look(b: &B, kind: Kind) -> (Color, Icon) {
    let a = &b.theme.accent;
    match kind {
        Kind::Done => (a.success, Icon::Check),
        Kind::Problems => (a.warning, Icon::Alert),
        Kind::Next => (a.nova, Icon::ChevronRight),
        Kind::Other => (b.text2(), Icon::List),
    }
}

/// A tint as a soft ground under words of that tint.
fn soft(b: &B, c: Color) -> Color {
    c.with_alpha(if b.dark { 0.22 } else { 0.14 })
}

/// The rows from (`x`, `y`), `w` wide.
pub(super) fn draw(b: &mut B, rows: &[Row], cut: bool, x: f32, mut y: f32) {
    for row in rows {
        match row {
            Row::Lead(t) => b.line(x, y, LEAD, t.clone(), lead_style(b)),
            Row::Head(kind, title) => {
                let (c, icon) = look(b, *kind);
                let at = RectF::new(x, y + (HEAD - BADGE) / 2.0, BADGE, BADGE);
                let ground = soft(b, c);
                b.plate("summary-badge", at, PlateStyle::fill(BADGE / 2.0, ground, ground));
                b.icon(RectF::new(at.x + 4.0, at.y + 4.0, BADGE - 8.0, BADGE - 8.0), icon, c);
                b.line(x + INDENT, y, HEAD, title.clone(), b.ts(13.0, 600, b.text1()));
            }
            Row::Point { text, kind, first } => {
                if *first {
                    let c = look(b, *kind).0;
                    let dot = RectF::new(x + BADGE / 2.0 - 2.5, y + LINE / 2.0 - 2.5, 5.0, 5.0);
                    b.plate("summary-dot", dot, PlateStyle::fill(2.5, c, c));
                }
                b.line(x + INDENT, y, LINE, text.clone(), point_style(b));
            }
            Row::Note(t, error) => {
                let st = if *error { b.ts(13.0, 500, b.theme.accent.danger) } else { b.ts(13.5, 400, b.p.text_tertiary) };
                b.line(x, y, LINE, t.clone(), st);
            }
            Row::Gap(_) => {}
        }
        y += row.height();
    }
    if cut {
        b.line(x + INDENT, y, LINE, "…", b.ts(13.5, 400, b.p.text_tertiary));
    }
}

/// The verdict's foot in `r` (`FOOT` high): a hairline over the pill —
/// its icon and word in its colour — and the reason beside it.
pub(super) fn verdict(b: &mut B, (v, why): &(Verdict, String), r: RectF, m: &mut dyn Measure) {
    let line = b.p.hair_soft;
    b.plate("summary-foot", RectF::new(r.x, r.y + 4.0, r.w, 1.0), PlateStyle::fill(0.0, line, line));
    let a = &b.theme.accent;
    let (c, icon, word) = match v {
        Verdict::Close => (a.success, Icon::Check, w::summary_close_ok()),
        Verdict::Wait => (a.sky[1], Icon::Clock, w::summary_waits()),
        Verdict::Open => (a.warning, Icon::Pulse, w::summary_unfinished()),
    };
    let st = b.ts(12.5, 600, c);
    let pw = 10.0 + 14.0 + 6.0 + m.text_width(word, &st) + 12.0;
    let pill = RectF::new(r.x, r.y + r.h - PILL - 2.0, pw, PILL);
    let ground = soft(b, c);
    b.plate("summary-verdict", pill, PlateStyle { ring: c.with_alpha(0.28), ..PlateStyle::fill(PILL / 2.0, ground, ground) });
    b.icon(RectF::new(pill.x + 10.0, pill.y + (PILL - 14.0) / 2.0, 14.0, 14.0), icon, c);
    b.line(pill.x + 30.0, pill.y, PILL, word, st);
    let rest = r.x + r.w - (pill.x + pw + 10.0);
    if !why.is_empty() && rest > 40.0 {
        let ws = b.ts(12.5, 400, b.text2());
        b.line(pill.x + pw + 10.0, pill.y, PILL, m.ellipsize(why, rest, &ws), ws);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(t: &str) -> Row {
        Row::Point { text: t.into(), kind: Kind::Done, first: true }
    }

    #[test]
    fn what_does_not_fit_is_cut_with_a_line_left_for_the_dots() {
        let rows = vec![Row::Lead("a".into()), Row::Gap(GAP), Row::Head(Kind::Done, "Сделано".into()), point("1"), point("2"), point("3")];
        assert_eq!(fit(&rows, 1000.0), (&rows[..], false));
        let (shown, cut) = fit(&rows, LEAD + GAP + HEAD + 2.0 * LINE);
        assert!(cut);
        assert_eq!(shown.len(), 4, "the lead, the gap, the heading, a point and a line for «…»");
        let (shown, _) = fit(&rows, LEAD + GAP + HEAD);
        assert_eq!(shown, &rows[..1], "no heading left without its points");
    }
}
