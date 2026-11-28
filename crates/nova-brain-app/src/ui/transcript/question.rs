// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The card of a question with options the agent asks ([`nova_brain::question`]):
//! each question and its options as buttons, a click answers it. Several
//! questions, or several options of one, are chosen first, then
//! «Ответить»; the user's own words go from the composer. After, the card
//! shows the answer.

use crate::words::transcript as w;
use super::super::{g, wrap::Wraps, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{question::Question, Approval, BrainApp, Decision};
use nova_paint::button::{Size, ROW_GAP};
use nova_paint::{Button, PlateStyle, TextStyle, Tint};

/// Its questions as laid out for the card's width.
pub(in crate::ui) struct Laid {
    /// Per question: its wrapped lines and its options' rows (labels).
    questions: Vec<(Vec<String>, Vec<Vec<String>>)>,
    /// Whether the answer needs «Ответить» (not one click).
    gather: bool,
}

const PAD: f32 = 18.0;
const HEAD: f32 = 22.0;
/// The hint under the options while it waits.
const HINT: f32 = 22.0;
const OPTION_GAP: f32 = 6.0;

/// Lay `qs` out `width` wide.
pub(super) fn lay(qs: &[Question], width: f32, text: &TextStyle, wraps: &mut Wraps, m: &mut dyn Measure) -> Laid {
    let room = width - 2.0 * PAD;
    let questions = qs
        .iter()
        .map(|q| {
            let said = if q.header.is_empty() { q.text.clone() } else { format!("{} · {}", q.header, q.text) };
            let lines = wraps.wrap(&said, room, text, m);
            let mut rows: Vec<Vec<String>> = Vec::new();
            let mut x = room;
            for o in &q.options {
                let w = Button::new(&o.label, Size::S).width(m);
                if x + ROW_GAP + w > room || rows.is_empty() {
                    rows.push(Vec::new());
                    x = 0.0;
                } else {
                    x += ROW_GAP;
                }
                x += w;
                rows.last_mut().expect("a row").push(o.label.clone());
            }
            (lines, rows)
        })
        .collect();
    Laid { questions, gather: qs.len() > 1 || qs.iter().any(|q| q.multi) }
}

pub(super) fn height(laid: &Laid) -> f32 {
    let body: f32 = laid.questions.iter().map(|(lines, rows)| lines.len() as f32 * g::CODE_LINE + rows.len() as f32 * (Size::S.height() + OPTION_GAP) + 8.0).sum();
    16.0 + HEAD + body + HINT + 32.0 + 16.0
}

/// The card in `r`.
pub(super) fn card(b: &mut B, app: &BrainApp, (approval, seq): (&Approval, u64), laid: &Laid, r: RectF, m: &mut dyn Measure) {
    let active = app.waits(&approval.id, seq);
    let accent = b.theme.accent.agent_from;
    if active {
        b.raised("question", r, 16.0);
        b.plate("question-bar", RectF::new(r.x + 1.0, r.y + 14.0, 3.0, r.h - 28.0), PlateStyle::fill(1.5, accent, accent));
    } else {
        b.frost("question", r, 16.0);
    }
    let mut y = r.y + 16.0;
    let hs = b.ts(13.5, 600, b.text1());
    b.line(r.x + PAD, y, HEAD, w::agent_asks().to_string(), hs);
    y += HEAD;
    let ts = b.ts(13.0, 400, b.text1());
    for (at, (lines, rows)) in laid.questions.iter().enumerate() {
        for l in lines {
            b.line(r.x + PAD, y, g::CODE_LINE, l.clone(), ts);
            y += g::CODE_LINE;
        }
        for row in rows {
            let mut x = r.x + PAD;
            for label in row {
                let picked = app.picked(&approval.id, at, label);
                let button = Button::new(label, Size::S).disabled(!active);
                let button = if picked { button.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { button };
                x += b.button("question-option", x, y, button, BrainAction::Pick(approval.id.clone(), at, label.clone()), m) + ROW_GAP;
            }
            y += Size::S.height() + OPTION_GAP;
        }
        y += 8.0;
    }
    let quiet = b.ts(12.5, 400, b.text2());
    if active {
        b.line(r.x + PAD, y, HINT, m.ellipsize(w::own_answer(), r.w - 2.0 * PAD, &quiet), quiet);
    }
    y += HINT;
    if active {
        let mut x = r.x + PAD;
        if laid.gather {
            let ready = app.can_reply(&approval.id);
            let reply = Button::new(w::reply(), Size::M).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(!ready);
            x += b.button("question-reply", x, y, reply, BrainAction::Reply(approval.id.clone()), m) + ROW_GAP;
        }
        let keys = app.waiting().is_some_and(|w| w.id == approval.id);
        let no = if keys { w::skip_esc() } else { w::skip() };
        b.button("question-deny", x, y, Button::new(no, Size::M), BrainAction::Answer(approval.id.clone(), Decision::Deny), m);
    } else {
        let (label, color) = match (app.given(&approval.id), app.answer_of(&approval.id, seq)) {
            (Some(answers), _) => (w::answered_with(&answers.join("; ")), b.theme.accent.success),
            (None, Some(Decision::Deny)) => (crate::words::cards::unanswered().to_string(), b.text2()),
            (None, Some(_)) => (w::answered().to_string(), b.theme.accent.success),
            (None, None) if app.answered_elsewhere(&approval.id, seq) => (crate::words::cards::answered_in_claude().to_string(), b.text2()),
            (None, None) => (crate::words::cards::unanswered().to_string(), b.text2()),
        };
        let st = b.ts(13.0, 500, color);
        b.line(r.x + PAD, y, 32.0, m.ellipsize(&label, r.w - 2.0 * PAD, &st), st);
    }
}
