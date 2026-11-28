// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The project's instructions (and the board's note, [`lined`]): a field of lines, as the composer's draft
//! — its own breaks, then wrapping; the selection, the caret, a hint when
//! empty — between `LINES_MIN` and `LINES_MAX` lines tall, scrolled to keep
//! the caret in view. The lines go to the page's [`DraftView`] for the
//! pointer and the arrows (`nova_edit`, edited as macOS edits text).

use super::{ProjectAction, B};
use crate::draft::{measured, DraftView};
use crate::ui::composer::{draft_lines, line_of, line_stops};
use crate::ui::BrainAction;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::Field;
use nova_brain::{Draft, Lines};
use nova_paint::PlateStyle;

const LINE: f32 = 20.0;
/// The instructions field is this many lines high at least, so it reads as
/// a place for text, as Projects' instructions do…
const LINES_MIN: usize = 5;
/// …and grows with the text up to this many, then scrolls: the roles under
/// it stay on the page at the window's smallest height. A layout bound, not
/// a limit on the text: any length is kept and edited.
const LINES_MAX: usize = 12;
const PAD: f32 = 9.0;
const INSET: f32 = 12.0;

/// How tall the field is for `draft` at width `w`.
pub(super) fn height(b: &B, draft: &Draft, w: f32, m: &mut dyn Measure) -> f32 {
    height_of(b, draft, w, (LINES_MIN, LINES_MAX), m)
}

/// How tall a field of lines is for `draft` at width `w`, `lines` lines
/// at least and at most.
pub(in crate::ui) fn height_of(b: &B, draft: &Draft, w: f32, (min, max): (usize, usize), m: &mut dyn Measure) -> f32 {
    let st = b.ts(13.5, 400, b.text1());
    let count = draft_lines(draft.text(), w - 2.0 * INSET, &st, m).len();
    count.clamp(min, max) as f32 * LINE + 2.0 * PAD
}

/// Draw `draft` in `r`; `caret`: it has the keyboard.
pub(super) fn notes(b: &mut B, view: &mut DraftView, draft: &Draft, r: RectF, caret: bool, m: &mut dyn Measure) {
    let shown = Lined { draft, hint: Field::Instructions.hint(), action: BrainAction::Project(ProjectAction::Field(Field::Instructions)) };
    lined(b, view, shown, r, caret, m);
}

/// A field of lines: its text, its hint when empty, what a press on it does.
pub(in crate::ui) struct Lined<'a> {
    pub draft: &'a Draft,
    pub hint: &'a str,
    pub action: BrainAction,
}

/// Draw a field of lines in `r`; `caret`: it has the keyboard.
pub(in crate::ui) fn lined(b: &mut B, view: &mut DraftView, what: Lined, r: RectF, caret: bool, m: &mut dyn Measure) {
    let (draft, hint) = (what.draft, what.hint);
    b.raised("pj-notes", r, 10.0);
    b.hit(r, what.action);
    let st = b.ts(13.5, 400, b.text1());
    let (tx, ty, tw) = (r.x + INSET, r.y + PAD, r.w - 2.0 * INSET);
    let text = draft.text();
    let lines = draft_lines(text, tw, &st, m);
    let count = lines.len();
    let shown = (((r.h - 2.0 * PAD) / LINE).floor() as usize).max(1);
    let cursor = draft.caret();
    let cur_line = line_of(&lines, cursor);
    let first = view.first_line(cur_line, (cursor, draft.revision()), count, shown);
    let mut stops = vec![Vec::new(); count];
    for n in measured(first, shown, count) {
        stops[n] = line_stops(text, lines[n].clone(), &st, m);
    }
    let x_of = |n: usize, at: usize| stops[n].iter().rev().find(|s| s.0 <= at).map_or(0.0, |s| s.1);
    if text.is_empty() {
        let hs = b.ts(13.5, 400, b.p.text_tertiary);
        for (k, range) in nova_paint::wrap::ranges(hint, tw, &hs, m).into_iter().enumerate().take(shown) {
            b.line(tx, ty + k as f32 * LINE, LINE, hint[range].trim().to_string(), hs);
        }
    }
    let selection = draft.selection().filter(|_| caret);
    for (k, range) in lines.iter().enumerate().skip(first).take(shown) {
        let y = ty + (k - first) as f32 * LINE;
        if let Some(sel) = &selection {
            let (from, to) = (sel.start.max(range.start), sel.end.min(range.end));
            let more = sel.end > range.end && k + 1 < count;
            if from < to || (from == to && more && sel.start <= range.end) {
                let (x0, x1) = (tx + x_of(k, from), tx + x_of(k, to) + if more { 5.0 } else { 0.0 });
                b.highlight(RectF::new(x0, y, (x1 - x0).max(0.0), LINE));
            }
        }
        b.line(tx, y, LINE, text[range.clone()].to_string(), st);
    }
    if caret && selection.is_none() && (first..first + shown).contains(&cur_line) {
        let c = b.theme.accent.nova;
        let y = ty + (cur_line - first) as f32 * LINE + 1.0;
        b.plate("pj-notes-caret", RectF::new(tx + x_of(cur_line, cursor), y, 2.0, LINE - 2.0), PlateStyle::fill(1.0, c, c));
    }
    // A wrapped line's last place is the next line's first.
    let places = stops
        .into_iter()
        .enumerate()
        .map(|(n, mut s)| {
            if lines.get(n + 1).is_some_and(|next| next.start == lines[n].end) && s.len() > 1 {
                s.pop();
            }
            s
        })
        .collect();
    view.laid(Lines::new(lines, places), Some(draft.revision()), first, shown, (tx, ty), LINE);
}
