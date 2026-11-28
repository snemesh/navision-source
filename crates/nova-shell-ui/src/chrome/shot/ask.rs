// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What ⇧⊞4 expects, at the top of the screen under the bar: its keys in
//! a capsule, or, when an agent asks the user to show it something
//! (`pick_shot`), the question in a card of its own with the agent's
//! violet glow, the keys under it.

use super::{PickerView, ShotMode};
use crate::chrome::Ctx;
use crate::Measure;
use nova_anim::RectF;
use nova_paint::{wrap, Icon, PlateStyle};

/// The question's lines at most.
const QUESTION_LINES: usize = 2;
const CARD_MAX_W: f32 = 640.0;

/// The keys of ⇧⊞4 in `mode`.
pub(super) fn keys(mode: ShotMode) -> &'static str {
    match mode {
        ShotMode::Window => "Пробел — область · Esc — отмена",
        ShotMode::Screen => "Щёлкните экран · Esc — отмена",
        ShotMode::Area => "Пробел — окно · Esc — отмена",
    }
}

/// What to do in `mode`, with its keys.
fn hint(mode: ShotMode) -> String {
    match mode {
        ShotMode::Window => format!("Щёлкните окно · {}", keys(mode)),
        ShotMode::Screen => keys(mode).to_owned(),
        ShotMode::Area => format!("Выделите область · {}", keys(mode)),
    }
}

/// The capsule of ⇧⊞4, or the agent's question.
pub(super) fn top(c: &mut Ctx, v: &PickerView, m: &mut dyn Measure) {
    match v.hint {
        Some(question) => card(c, question, v.mode, m),
        None if v.text => capsule(c, "Выделите текст — он будет скопирован · Esc — отмена", m),
        None => capsule(c, &hint(v.mode), m),
    }
}

/// Where things on top start: under the top bar.
fn top_y(c: &Ctx) -> f32 {
    let sh = c.shell();
    c.input.zone.y + sh.top_bar_inset + sh.top_bar_height + 14.0
}

fn capsule(c: &mut Ctx, text: &str, m: &mut dyn Measure) {
    let st = c.ts(13.0, 500, c.text_color());
    let text = m.ellipsize(text, c.input.zone.w - 48.0, &st);
    let w = m.text_width(&text, &st) + 32.0;
    let z = c.input.zone;
    let r = RectF::new((z.x + (z.w - w) / 2.0).round(), top_y(c), w, 34.0);
    c.glass_pane("shot-hint", r, 17.0, &c.glass_drops());
    c.text((r.x + 16.0, r.y + (34.0 - 13.0 * 1.3) / 2.0), text, st);
}

/// The agent's question: ✦ and who asks, the question large, the keys small.
fn card(c: &mut Ctx, question: &str, mode: ShotMode, m: &mut dyn Measure) {
    const PAD: f32 = 18.0;
    let z = c.input.zone;
    let big = c.ts(17.0, 600, c.text_color());
    let small = c.ts(12.5, 500, c.text2());
    let w = (z.w - 48.0).min(CARD_MAX_W);
    let lines = wrap::lines(question, w - 2.0 * PAD, QUESTION_LINES, &big, m).lines;
    let line_h = (17.0 * 1.35f32).round();
    let h = PAD + 22.0 + 10.0 + lines.len() as f32 * line_h + 10.0 + 16.0 + PAD;
    let r = RectF::new((z.x + (z.w - w) / 2.0).round(), top_y(c), w, h.round());
    let violet = c.violet();
    let glow = [(0.0, 0.0, 1.5, violet[1].with_alpha(0.55)), (10.0, 36.0, -6.0, violet[1].with_alpha(0.35))];
    c.glass_pane("shot-ask", r, 22.0, &glow);
    // ✦ and who asks.
    let ic = RectF::new(r.x + PAD, r.y + PAD, 22.0, 22.0);
    c.plate("shot-ask-ic", ic, PlateStyle::fill(11.0, violet[0], violet[1]));
    c.icon(RectF::new(ic.x + 4.5, ic.y + 4.5, 13.0, 13.0), Icon::Spark, c.on_accent());
    c.text((ic.x + 30.0, ic.y + (22.0 - 12.5 * 1.3) / 2.0), "Агент просит показать", small);
    let mut y = ic.y + 22.0 + 10.0;
    for line in lines {
        c.text((r.x + PAD, y), line, big);
        y += line_h;
    }
    let keys = m.ellipsize(&hint(mode), w - 2.0 * PAD, &small);
    c.text((r.x + PAD, y + 10.0), keys, small);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;
    use super::*;

    #[test]
    fn an_agents_question_gets_a_card_of_its_own_with_the_keys_under_it() {
        let theme = theme();
        let input = input(&theme);
        let mut p = picker(ShotKind::Quick, ShotMode::Area);
        p.hint = Some("Выделите кнопку, которая съехала");
        let scene = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        let t = texts(&scene);
        assert!(t.iter().any(|t| t == "Выделите кнопку, которая съехала"), "{t:?}");
        assert!(t.iter().any(|t| t == "Агент просит показать"));
        assert!(t.iter().any(|t| t.starts_with("Выделите область") && t.ends_with("Esc — отмена")));
        // Without a question: the capsule.
        let plain = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Quick, ShotMode::Window)), ..Default::default() }, &mut Mono);
        assert!(texts(&plain).iter().any(|t| t == "Щёлкните окно · Пробел — область · Esc — отмена"));
    }

    #[test]
    fn a_long_question_wraps_into_two_lines_and_the_rest_is_cut() {
        let st = nova_paint::TextStyle { size: 10.0, weight: 500, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        // Mono: 6 px a character, so 10 characters a line.
        assert_eq!(wrap::lines("один два три", 60.0, 2, &st, &mut Mono).lines, ["один два", "три"]);
        let long = wrap::lines("раз два три четыре пять шесть", 60.0, 2, &st, &mut Mono).lines;
        assert_eq!(long.len(), 2);
        assert!(long[1].ends_with('…'), "{long:?}");
    }
}
