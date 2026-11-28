// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «/btw» over the composer and the guess in it, as Claude Code's: the side
//! question's card — «Между делом», the question, the answer (or that it is
//! coming, or why there is none), «Вернуть в чат», «Скопировать» and × —
//! stands over the box and goes with × or Esc; brought back, it folds to
//! its head and a line that the answer goes with the next message; the guess of the next message stands in the
//! empty box in place of the placeholder, with the key that takes it.
//! The answer is read as plain text: its fences and marks go, the words stay.

use super::{BrainAction, B};
use crate::words::ui as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle};

/// What the card's buttons do.
#[derive(Debug, Clone, PartialEq)]
pub enum AsideAct {
    Copy,
    Close,
    /// «Вернуть в чат»: the answer goes with the next message.
    Carry,
}

/// The most lines of the answer the card shows; the rest is copied whole.
const LINES: usize = 12;
const LINE: f32 = 20.0;
const HEAD: f32 = 28.0;
const PAD: f32 = 12.0;
/// Between the card and what is under it.
const GAP: f32 = 8.0;

/// The answer as the card reads it: no fences, no bold, no code marks.
fn plain(answer: &str) -> String {
    let lines: Vec<&str> = answer.lines().filter(|l| !l.trim_start().starts_with("```")).collect();
    lines.join("\n").replace("**", "").replace('`', "")
}

/// What the card says under its head: the answer's lines, else that it is
/// coming or why there is none, and whether some of it did not fit.
fn body(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> (Vec<String>, nova_paint::TextStyle, bool) {
    let Some(aside) = app.shown_aside() else { return (Vec::new(), b.ts(14.0, 400, b.text1()), false) };
    match &aside.answer {
        None => (vec![w::aside_waiting().into()], b.ts(14.0, 400, b.p.text_tertiary), false),
        Some(Err(why)) => {
            let st = b.ts(13.0, 500, b.theme.accent.danger);
            (nova_paint::wrap::lines(why, w, 3, &st, m).lines, st, false)
        }
        Some(Ok(text)) => {
            let st = b.ts(14.0, 400, b.text1());
            let wrapped = nova_paint::wrap::lines(&plain(text), w, LINES, &st, m);
            (wrapped.lines, st, wrapped.cut)
        }
    }
}

/// How tall the card is, margin included, `w` wide; nothing without one.
pub(super) fn height(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    let Some(aside) = app.shown_aside() else { return 0.0 };
    if aside.carried {
        return PAD + HEAD + LINE + PAD + GAP;
    }
    let (lines, _, cut) = body(b, app, w - 2.0 * PAD, m);
    PAD + HEAD + (lines.len().max(1) + usize::from(cut)) as f32 * LINE + PAD + GAP
}

/// The card at `r` (its height from [`height`]).
pub(super) fn card(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let Some(aside) = app.shown_aside() else { return };
    let r = RectF::new(r.x, r.y, r.w, r.h - GAP);
    b.frost("aside", r, 16.0);
    b.hit(r, BrainAction::Composer);
    let (x, y, inner) = (r.x + PAD, r.y + PAD, r.w - 2.0 * PAD);
    // The head: a violet dot, «Между делом», the question; Copy and × at the right.
    let violet = b.theme.accent.agent_from;
    b.plate("aside-dot", RectF::new(x, y + (HEAD - 8.0) / 2.0 - 4.0, 8.0, 8.0), PlateStyle::fill(4.0, violet, violet));
    let mut right = r.x + r.w - PAD + 4.0;
    let mut button = |b: &mut B, icon, act| {
        right -= 26.0;
        let at = RectF::new(right, y - 4.0, 24.0, 24.0);
        b.round("aside-button", at, nova_paint::Tint::Clear, false, BrainAction::Aside(act));
        b.icon(RectF::new(at.x + 5.0, at.y + 5.0, 14.0, 14.0), icon, b.text2());
    };
    button(b, Icon::Close, AsideAct::Close);
    if matches!(aside.answer, Some(Ok(_))) {
        button(b, Icon::Copy, AsideAct::Copy);
    }
    // «Вернуть в чат», until it is: a word button left of the icons.
    if matches!(aside.answer, Some(Ok(_))) && !aside.carried {
        let carry = Button::new(w::aside_carry(), Size::S).icon(Icon::Undo);
        right -= carry.width(m) + 6.0;
        b.button("aside-carry", right, y - 4.0 + (24.0 - Size::S.height()) / 2.0, carry, BrainAction::Aside(AsideAct::Carry), m);
    }
    let ts = b.ts(12.5, 600, b.text2());
    let title_w = m.text_width(w::aside(), &ts);
    let head_y = y - 6.0;
    b.line(x + 16.0, head_y, HEAD - 8.0, w::aside(), ts);
    let qs = b.ts(12.5, 400, b.text2());
    let room = right - 8.0 - (x + 16.0 + title_w + 8.0);
    if room > 30.0 {
        let shown = m.ellipsize(&aside.question, room, &qs);
        b.said(RectF::new(x + 16.0 + title_w + 8.0, head_y, room, HEAD - 8.0), shown, w::aside_brought(&aside.question), qs);
    }
    if aside.carried {
        // Folded: what happens to it, by the arrow it went back with.
        let note = b.ts(12.5, 400, b.text2());
        let ly = y + HEAD - 6.0;
        b.icon(RectF::new(x, ly + (LINE - 13.0) / 2.0, 13.0, 13.0), Icon::Undo, b.text2());
        b.said(RectF::new(x + 19.0, ly, inner - 19.0, LINE), m.ellipsize(w::aside_carried(), inner - 19.0, &note), w::aside_carried(), note);
        return;
    }
    let (lines, st, cut) = body(b, app, inner, m);
    let mut ly = y + HEAD - 6.0;
    // Told whole, as «Скопировать» takes it: the card may show only its start.
    let told = match &aside.answer {
        Some(Ok(text)) => plain(text),
        _ => lines.join(" "),
    };
    b.tell(RectF::new(x, ly, inner, lines.len().max(1) as f32 * LINE), told);
    for line in lines {
        b.line(x, ly, LINE, line, st);
        ly += LINE;
    }
    let note = if cut { w::aside_cut() } else { w::aside_note() };
    let ns = b.ts(11.5, 400, b.p.text_tertiary);
    b.said(RectF::new(x, ly, inner, LINE), m.ellipsize(note, inner, &ns), note, ns);
}

/// Under a user message in `r`, at its right: the side question whose
/// answer it brought back to the chat, quiet, by the arrow it went with.
pub(super) fn brought(b: &mut B, r: RectF, question: &str, m: &mut dyn Measure) {
    let st = b.ts(12.0, 400, b.p.text_tertiary);
    let said = m.ellipsize(&w::aside_brought(question), r.w * 0.7, &st);
    let tw = m.text_width(&said, &st);
    let x = r.x + r.w - tw - 4.0;
    b.icon(RectF::new(x - 18.0, r.y + (r.h - 12.0) / 2.0, 12.0, 12.0), Icon::Undo, b.p.text_tertiary);
    b.said(RectF::new(x, r.y, tw, r.h), said, w::aside_brought(question), st);
}

/// The guess in the empty box at `(x, y)`, `w` wide and `h` high: its words
/// in the placeholder's ink, and the key that takes it in a small cap.
pub(super) fn ghost(b: &mut B, next: &str, x: f32, y: f32, w: f32, h: f32, m: &mut dyn Measure) {
    let ks = b.ts(11.0, 500, b.text2());
    let key = w::next_key();
    let key_w = m.text_width(key, &ks) + 12.0;
    let ps = b.ts(14.0, 400, b.p.text_tertiary);
    let room = (w - key_w - 10.0).max(20.0);
    let shown = m.ellipsize(next, room, &ps);
    let text_w = m.text_width(&shown, &ps);
    b.line(x, y, h, shown, ps);
    let cap = RectF::new(x + text_w + 10.0, y + (h - 18.0) / 2.0, key_w, 18.0);
    if cap.x + cap.w <= x + w {
        let style = PlateStyle { ring: b.p.line, ring_w: 1.0, ..PlateStyle::fill(5.0, b.p.hover, b.p.hover) };
        b.plate("next-key", cap, style);
        b.line(cap.x + 6.0, cap.y, cap.h, key, ks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_read_as_plain_words() {
        assert_eq!(plain("**PTY** — это `псевдо`терминал.\n```sh\nls\n```"), "PTY — это псевдотерминал.\nls");
    }
}
