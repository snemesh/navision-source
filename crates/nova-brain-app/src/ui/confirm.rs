// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The card that asks before a step that cannot be taken back, over any
//! page where the press that opened it was: a question, what it touches
//! one line each, a warning or a quiet note, then «Отмена» and the step's own button. A
//! press beside it is the window's to leave it. «Удалить навсегда»
//! ([`super::erase`]) and the archive of work ([`super::archive_work`])
//! draw it.

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint};

const W: f32 = 380.0;
const PAD: f32 = 16.0;
const TITLE: f32 = 22.0;
const LINE: f32 = 18.0;
/// A list line's mark and the room it takes.
const BULLET: f32 = 14.0;

/// What the card says and does.
pub(super) struct Confirm<'a> {
    pub question: &'a str,
    pub lines: Vec<String>,
    /// In red under the lines.
    pub warn: Option<&'a str>,
    /// Quietly under the lines: what the step leaves as it is.
    pub note: Option<&'a str>,
    /// Where the press that opened it was.
    pub at: (f32, f32),
    /// The step's own button, its icon and whether it is red; its id for agents.
    pub go: (&'a str, Icon, bool, &'static str, BrainAction),
    /// «Отмена», and its id.
    pub no: (&'a str, &'static str, BrainAction),
    /// A press on the card's own ground (nothing), and one beside it (leaves it).
    pub card: BrainAction,
    pub beside: BrainAction,
}

/// Draw `c` over `body`.
pub(super) fn card(b: &mut B, c: Confirm<'_>, body: RectF, m: &mut dyn Measure) {
    let w = W.min(body.w - 16.0);
    let iw = w - 2.0 * PAD;
    let ts = b.ts(14.0, 600, b.text1());
    let ls = b.ts(12.5, 400, b.text2());
    let question = wrapped(c.question, iw, &ts, m);
    let lines: Vec<Vec<String>> = c.lines.iter().map(|l| wrapped(l, iw - BULLET, &ls, m)).collect();
    let rows: usize = lines.iter().map(Vec::len).sum();
    let note: Vec<String> = c.note.map(|n| wrapped(n, iw, &ls, m)).unwrap_or_default();
    let warn = if c.warn.is_some() { LINE } else { 0.0 } + note.len() as f32 * LINE;
    let h = PAD + question.len().max(1) as f32 * TITLE + 8.0 + rows as f32 * LINE + 6.0 * lines.len() as f32 + warn + 14.0 + Size::S.height() + PAD;
    let x = c.at.0.min(body.x + body.w - w - 8.0).max(body.x + 8.0);
    let y = c.at.1.min(body.y + body.h - h - 8.0).max(body.y + 8.0);
    let r = RectF::new(x, y, w, h);
    b.hit(body, c.beside);
    super::project::menu_card(b, r);
    b.hit(r, c.card);
    let mut ty = r.y + PAD - 2.0;
    for t in question {
        b.line(r.x + PAD, ty, TITLE, t, ts);
        ty += TITLE;
    }
    ty += 8.0;
    let dot = b.ts(12.5, 400, b.p.text_tertiary);
    for line in lines {
        b.line(r.x + PAD, ty, LINE, "•", dot);
        for l in line {
            b.line(r.x + PAD + BULLET, ty, LINE, l, ls);
            ty += LINE;
        }
        ty += 6.0;
    }
    if let Some(text) = c.warn {
        let st = b.ts(12.5, 600, b.theme.accent.danger);
        b.line(r.x + PAD, ty, LINE, text, st);
        ty += LINE;
    }
    let ns = b.ts(12.5, 600, b.text2());
    for l in note {
        b.line(r.x + PAD, ty, LINE, l, ns);
        ty += LINE;
    }
    let by = r.y + r.h - PAD - Size::S.height();
    let (label, icon, red, id, action) = c.go;
    let mut go = Button::new(label, Size::S).icon(icon);
    if red {
        go = go.tint(Tint::Accent(b.theme.accent.danger));
    }
    let gw = go.width(m);
    b.button(id, r.x + r.w - PAD - gw, by, go, action, m);
    let (label, id, action) = c.no;
    let no = Button::new(label, Size::S);
    let nw = no.width(m);
    b.button(id, r.x + r.w - PAD - gw - 8.0 - nw, by, no, action, m);
}

/// `text` in lines of at most `max`.
fn wrapped(text: &str, max: f32, st: &nova_paint::TextStyle, m: &mut dyn Measure) -> Vec<String> {
    nova_paint::wrap::ranges(text, max, st, m).into_iter().map(|r| text[r].trim_end().to_string()).collect()
}
