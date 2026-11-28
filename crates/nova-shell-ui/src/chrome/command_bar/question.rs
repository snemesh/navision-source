// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A question with options Nova asks in the command bar (Claude Code's
//! `AskUserQuestion`), in place of the permission's tile: the question, its
//! options as rows to press, «Отклонить» and — when several options may be
//! chosen — «Ответить». Several questions come one at a time, «1 из 2» in
//! the title. The keyboard starts on the first option: answering is no
//! permission, a habitual Enter gives nothing away.

use super::*;
use nova_paint::button::Size;
use nova_paint::{wrap, Tint};

/// The tile's numbers.
mod q {
    pub const PAD: f32 = 14.0;
    pub const HEAD: f32 = 28.0;
    pub const GAP: f32 = 8.0;
    pub const LINE: f32 = 20.0;
    /// Lines of the question shown at most.
    pub const LINES: usize = 3;
    pub const ROW: f32 = 34.0;
    pub const ROW_GAP: f32 = 4.0;
    /// Options shown at most: Claude Code asks two to four.
    pub const ROWS: usize = 6;
}

/// An option as the bar shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct AskOption {
    pub label: String,
    pub description: String,
    /// Chosen already (several may be).
    pub picked: bool,
}

/// Where the keyboard is in the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskFocus {
    Option(usize),
    /// «Ответить», when several options may be chosen.
    Reply,
    Deny,
}

/// The question Nova waits for an answer to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AskView<'a> {
    /// A word or two over it («Формат»); may be empty.
    pub header: &'a str,
    pub text: &'a str,
    pub options: &'a [AskOption],
    /// Several options may be chosen: they gather until «Ответить».
    pub multi: bool,
    /// Which question it is, from 0, of how many.
    pub at: usize,
    pub of: usize,
    pub focus: AskFocus,
}

/// The question's lines, laid out for the tile.
pub(super) struct Laid {
    lines: Vec<String>,
}

fn text_style(c: &Ctx) -> TextStyle {
    c.ts(14.0, 400, c.text_color())
}

pub(super) fn lay_out(c: &Ctx, v: &AskView, width: f32, m: &mut dyn Measure) -> Laid {
    Laid { lines: wrap::lines(v.text, width - 2.0 * q::PAD, q::LINES, &text_style(c), m).lines }
}

impl Laid {
    /// The tile's height.
    pub fn h(&self, v: &AskView) -> f32 {
        let rows = v.options.len().min(q::ROWS) as f32;
        q::PAD + q::HEAD + q::GAP + self.lines.len().max(1) as f32 * q::LINE + q::GAP + rows * (q::ROW + q::ROW_GAP) + q::PAD - q::ROW_GAP
    }
}

/// The tile at `r`.
pub(super) fn draw(c: &mut Ctx, r: RectF, v: &AskView, laid: &Laid, m: &mut dyn Measure) {
    c.plate("cmd-ans-ask", r, c.tile(14.0));
    let x = r.x + q::PAD;
    let w = r.w - 2.0 * q::PAD;
    let head = r.y + q::PAD;
    let accent = Tint::Accent(c.accent()[1]);
    let tint = |on: bool| if on { accent } else { Tint::Clear };
    let mut buttons = vec![(tint(v.focus == AskFocus::Deny), "Отклонить", Action::Nova(NovaAction::Deny))];
    if v.multi {
        buttons.push((tint(v.focus == AskFocus::Reply), "Ответить", Action::Nova(NovaAction::Reply)));
    }
    let rects = c.button_row("cmd-ask-btn", r.x + r.w - q::PAD, head, Size::S, &buttons, m);
    let ringed = match v.focus {
        AskFocus::Deny => rects.first(),
        AskFocus::Reply => rects.get(1),
        AskFocus::Option(_) => None,
    };
    if let Some(b) = ringed {
        control::focus_ring(c, *b, b.h / 2.0);
    }
    let mut title = String::from("Nova спрашивает");
    if !v.header.is_empty() {
        title = format!("{title} · {}", v.header);
    }
    if v.of > 1 {
        title = format!("{title} · {} из {}", v.at + 1, v.of);
    }
    let st = c.ts(13.0, 600, c.text_color());
    let left = rects.first().map_or(r.x + r.w, |b| b.x) - 12.0;
    c.text((x, head + (q::HEAD - 13.0 * 1.3) / 2.0), m.ellipsize(&title, left - x, &st), st);
    let mut y = head + q::HEAD + q::GAP;
    let ts = text_style(c);
    for line in &laid.lines {
        c.text((x, y + (q::LINE - 14.0 * 1.3) / 2.0), line.clone(), ts);
        y += q::LINE;
    }
    y += q::GAP;
    for (i, o) in v.options.iter().take(q::ROWS).enumerate() {
        option(c, RectF::new(x, y, w, q::ROW), i, o, v, m);
        y += q::ROW + q::ROW_GAP;
    }
}

/// One option: its number (the key that picks it), a box when several may
/// be chosen, the label and, dimmer, what it means. The one the keyboard
/// is on wears the ring.
fn option(c: &mut Ctx, r: RectF, i: usize, o: &AskOption, v: &AskView, m: &mut dyn Measure) {
    let action = Action::Nova(NovaAction::Pick(i));
    let (hovered, _) = c.touch(r, &action);
    let focused = v.focus == AskFocus::Option(i);
    let fill = if o.picked {
        c.accent()[1].with_alpha(0.18)
    } else if hovered || focused {
        c.pal().line
    } else {
        Color::TRANSPARENT
    };
    c.plate(format!("cmd-ask-opt-{i}"), r, PlateStyle::fill(10.0, fill, fill));
    if focused {
        control::focus_ring(c, r, 10.0);
    }
    c.hits.push(Hit { rect: r, action });
    let mid = r.y + r.h / 2.0;
    let small = c.ts(12.0, 500, c.text2());
    let mut tx = r.x + 10.0;
    c.text((tx, mid - 12.0 * 1.3 / 2.0), format!("{}", i + 1), small);
    tx += 18.0;
    if v.multi {
        let b = RectF::new(tx, mid - 7.0, 14.0, 14.0);
        if o.picked {
            let [top, bottom] = c.accent();
            c.plate(format!("cmd-ask-box-{i}"), b, PlateStyle::fill(4.0, top, bottom));
            c.icon(RectF::new(b.x + 2.0, b.y + 2.0, 10.0, 10.0), Icon::Check, Color::WHITE);
        } else {
            let line = c.text2();
            c.plate(format!("cmd-ask-box-{i}"), b, PlateStyle { ring: line, ring_w: 1.5, ..PlateStyle::fill(4.0, Color::TRANSPARENT, Color::TRANSPARENT) });
        }
        tx += 22.0;
    }
    let right = r.x + r.w - 10.0;
    let label = c.ts(14.0, 500, c.text_color());
    let shown = m.ellipsize(&o.label, right - tx, &label);
    let lw = m.text_width(&shown, &label);
    c.text((tx, mid - 14.0 * 1.3 / 2.0), shown, label);
    let dx = tx + lw + 10.0;
    if !o.description.is_empty() && dx + 24.0 < right {
        let st = c.ts(12.5, 400, c.text2());
        c.text((dx, mid - 12.5 * 1.3 / 2.0), m.ellipsize(&o.description, right - dx, &st), st);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    fn options(picked: &[usize]) -> &'static [AskOption] {
        let all = [("PDF", "для печати"), ("PNG", ""), ("SVG", "векторный")];
        let v: Vec<AskOption> = all.iter().enumerate().map(|(i, (l, d))| AskOption { label: (*l).into(), description: (*d).into(), picked: picked.contains(&i) }).collect();
        Box::leak(v.into_boxed_slice())
    }

    fn scene(ask: AskView<'static>) -> Scene {
        let t = Box::leak(Box::new(theme()));
        let mut input = input(t, &[]);
        let answer = AnswerView { text: "", steps: &[], approval: Some("Вопрос: Какой формат?"), command: false, focus: 1, phase: AnswerPhase::Working, question: Some(ask) };
        input.command_bar = Some(CommandBarView { text: "Сделай отчёт", caret: 0, selection: None, rows: &[], selected: 0, answer: Some(answer), pose: None });
        build(&input, &mut Mono)
    }

    fn ask(multi: bool, focus: AskFocus, picked: &[usize]) -> AskView<'static> {
        AskView { header: "Формат", text: "Какой формат?", options: options(picked), multi, at: 0, of: 1, focus }
    }

    #[test]
    fn the_boxes_of_a_question_of_several_answers_have_ids_of_their_own() {
        let s = scene(ask(true, AskFocus::Option(0), &[0]));
        assert!((0..3).all(|i| plate(&s, &format!("cmd-ask-box-{i}")).is_some()));
        assert_eq!(repeated_ids(&s), Vec::<String>::new(), "one id for several elements of the GPU");
    }

    #[test]
    fn the_question_shows_its_options_to_press() {
        let s = scene(ask(false, AskFocus::Option(0), &[]));
        let t = texts(&s);
        assert!(t.contains(&"Nova спрашивает · Формат") && t.contains(&"Какой формат?"), "{t:?}");
        assert!(t.contains(&"PDF") && t.contains(&"для печати") && t.contains(&"SVG"));
        assert!(!t.contains(&"Вопрос: Какой формат?"), "not the permission's line");
        for i in 0..3 {
            assert!(s.hits.iter().any(|h| h.action == Action::Nova(NovaAction::Pick(i))), "option {i}");
        }
        assert!(s.hits.iter().any(|h| h.action == Action::Nova(NovaAction::Deny)));
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Nova(NovaAction::Allow | NovaAction::Reply))), "one click answers it");
        let first = plate(&s, "cmd-ask-opt-0").unwrap();
        let ring = plate(&s, "cc-ring").expect("the keyboard's ring");
        assert!(ring.x < first.x && ring.y < first.y, "on the first option");
        assert!(texts(&s).contains(&"↑ ↓ выбрать · Enter — ответить"));
        assert!(!texts(&s).contains(&"Nova думает…"), "she asks, she does not think");
    }

    #[test]
    fn several_choices_gather_until_reply() {
        let s = scene(AskView { at: 1, of: 2, ..ask(true, AskFocus::Reply, &[0, 2]) });
        assert!(texts(&s).contains(&"Nova спрашивает · Формат · 2 из 2"));
        let reply = s.hits.iter().find(|h| h.action == Action::Nova(NovaAction::Reply)).expect("«Ответить»").rect;
        let ring = plate(&s, "cc-ring").unwrap();
        assert!(ring.x < reply.x && ring.x + ring.w > reply.x + reply.w, "the ring on «Ответить»");
        assert_eq!(s.prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("cmd-ask-box-"))).count(), 3, "a box per option");
        assert!(plate(&s, "cmd-ask-opt-0").unwrap().h > 0.0);
    }
}
