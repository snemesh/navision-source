// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Nova's answer in the command bar, under the question: «Nova думает…»
//! until the reply comes, then the reply as it streams in (its first
//! lines; the rest is Помощник's), the last tools she ran, a permission she
//! waits for — the command in a terminal's colours, «Отклонить» and
//! «Разрешить», the keyboard on «Отклонить» first so a habitual Enter
//! never gives it — or a question she asks with its options
//! ([`super::question`]), and a foot that says what the keys do and opens the
//! conversation in Помощник.

use super::*;
use nova_paint::button::Size;
use nova_paint::{wrap, Tint};

/// The answer's numbers: its pad, the reply's lines, the tools' rows, the
/// permission's tile, the foot.
mod ans {
    pub const PAD: f32 = 20.0;
    pub const TOP: f32 = 16.0;
    pub const LINE: f32 = 22.0;
    /// Lines of the reply shown at most.
    pub const LINES: usize = 8;
    pub const STEP: f32 = 24.0;
    /// Tools shown at most, the latest.
    pub const STEPS: usize = 3;
    pub const GAP: f32 = 10.0;
    /// The permission's tile: its pad, the title row with the buttons, the
    /// command's box and its lines (at most three).
    pub const TILE_PAD: f32 = 14.0;
    pub const TILE_HEAD: f32 = 28.0;
    pub const CODE_PAD: f32 = 10.0;
    pub const CODE_LINE: f32 = 18.0;
    pub const CODE_LINES: usize = 3;
    pub const FOOT: f32 = 52.0;
}

/// A button of the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NovaAction {
    /// The permission Nova waits for: given, or refused.
    Allow,
    Deny,
    /// The conversation goes on in the Помощник window.
    Open,
    /// Option `i` of the question Nova asks: answers it, or (several may
    /// be chosen) is chosen or no longer.
    Pick(usize),
    /// «Ответить» with the options chosen.
    Reply,
}

/// A tool Nova ran: its glyph, what it did, how it ended (`None`: still running).
#[derive(Debug, Clone, PartialEq)]
pub struct AnswerStep {
    pub icon: Icon,
    pub summary: String,
    pub ok: Option<bool>,
}

/// Where the answer is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnswerPhase<'a> {
    /// The question is on its way.
    Asking,
    Working,
    Done,
    /// It stopped, and why.
    Failed(&'a str),
}

/// What the answer shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnswerView<'a> {
    pub text: &'a str,
    /// The latest are shown.
    pub steps: &'a [AnswerStep],
    /// What a permission Nova waits for would let her do.
    pub approval: Option<&'a str>,
    /// That is a command to run (else an edit or another tool).
    pub command: bool,
    /// The permission's button the keyboard is on: 0 «Разрешить», 1 «Отклонить».
    pub focus: usize,
    pub phase: AnswerPhase<'a>,
    /// The permission is a question with options: it shows in its place.
    pub question: Option<AskView<'a>>,
}

/// The answer laid out: the reply's lines (the last ending with «…» when
/// there is more of it) and the height of it all under the field's line.
pub(super) struct Laid {
    lines: Vec<String>,
    /// The permission's command in lines, when one waits.
    code: Vec<String>,
    /// The question's lines, when one waits.
    ask: Option<question::Laid>,
    pub h: f32,
}

fn code_style(c: &Ctx) -> TextStyle {
    TextStyle { mono: true, ..c.ts(13.0, 400, c.input.theme.terminal.title) }
}

/// The permission's tile with `lines` lines of its command.
fn tile_h(lines: usize) -> f32 {
    ans::TILE_PAD + ans::TILE_HEAD + ans::GAP + 2.0 * ans::CODE_PAD + lines.max(1) as f32 * ans::CODE_LINE + ans::TILE_PAD
}

fn text_style(c: &Ctx) -> TextStyle {
    c.ts(15.0, 400, c.text_color())
}

pub(super) fn lay_out(c: &Ctx, v: &AnswerView, m: &mut dyn Measure) -> Laid {
    let width = cmd::W - 2.0 * ans::PAD;
    let lines = wrap::lines(&plain(v.text), width, ans::LINES, &text_style(c), m).lines;
    // «Nova думает…» while nothing is there yet; not over her question.
    let shown = if lines.is_empty() && v.question.is_some() { 0.0 } else { lines.len().max(1) as f32 };
    let steps = v.steps.len().min(ans::STEPS) as f32;
    let mut h = ans::TOP + shown * ans::LINE;
    if steps > 0.0 {
        h += ans::GAP + steps * ans::STEP;
    }
    let code_w = width - 2.0 * ans::TILE_PAD - 2.0 * 12.0;
    let ask = v.question.as_ref().map(|q| question::lay_out(c, q, width, m));
    let code = match ask {
        Some(_) => Vec::new(),
        None => v.approval.map(|what| wrap::lines(what, code_w, ans::CODE_LINES, &code_style(c), m).lines).unwrap_or_default(),
    };
    match (&ask, &v.question) {
        (Some(laid), Some(q)) => h += ans::GAP + laid.h(q),
        _ if v.approval.is_some() => h += ans::GAP + tile_h(code.len()),
        _ => {}
    }
    h += ans::TOP + 1.0 + ans::FOOT;
    Laid { lines, code, ask, h }
}

/// The answer under the field; each part shows as far as the bar's shape
/// has grown over it (`f`).
pub(super) fn draw(c: &mut Ctx, body: RectF, v: &AnswerView, laid: Laid, f: &Frame, m: &mut dyn Measure) {
    let x = body.x + ans::PAD;
    let w = body.w - 2.0 * ans::PAD;
    let mut y = body.y + ans::TOP;
    let line_y = |y: f32, size: f32| y + (ans::LINE - size * 1.3) / 2.0;
    let part = |c: &mut Ctx, y: f32, h: f32| c.prims.push(Prim::Opacity(f.alpha(RectF::new(body.x, y, body.w, h), Entrance::REST)));
    if laid.lines.is_empty() && v.question.is_none() {
        part(c, y, ans::LINE);
        let thinking = match v.phase {
            AnswerPhase::Asking => "Задаю вопрос…",
            AnswerPhase::Failed(_) => "Ответа нет",
            _ => "Nova думает…",
        };
        c.text((x, line_y(y, 15.0)), thinking, c.ts(15.0, 400, c.text2()));
        y += ans::LINE;
    }
    let style = text_style(c);
    for line in &laid.lines {
        part(c, y, ans::LINE);
        c.text((x, line_y(y, 15.0)), line.clone(), style);
        y += ans::LINE;
    }
    let steps = &v.steps[v.steps.len().saturating_sub(ans::STEPS)..];
    if !steps.is_empty() {
        y += ans::GAP;
        for (i, step) in steps.iter().enumerate() {
            part(c, y, ans::STEP);
            draw_step(c, i, RectF::new(x, y, w, ans::STEP), step, m);
            y += ans::STEP;
        }
    }
    if let (Some(q), Some(ask)) = (&v.question, &laid.ask) {
        y += ans::GAP;
        let h = ask.h(q);
        part(c, y, h);
        question::draw(c, RectF::new(x, y, w, h), q, ask, m);
        y += h;
    } else if v.approval.is_some() {
        y += ans::GAP;
        let h = tile_h(laid.code.len());
        part(c, y, h);
        approval(c, RectF::new(x, y, w, h), v, &laid.code, m);
        y += h;
    }
    y += ans::TOP;
    part(c, y, 1.0 + ans::FOOT);
    let line = c.pal().line;
    c.plate("cmd-ans-line", RectF::new(body.x, y, body.w, 1.0), PlateStyle::fill(0.0, line, line));
    foot(c, RectF::new(x, y + 1.0, w, ans::FOOT), v, m);
}

/// A tool: its glyph under the field's, what it did where the question
/// starts, then ✓ or ✕ on a disc once it ended («…» while it runs).
fn draw_step(c: &mut Ctx, i: usize, r: RectF, step: &AnswerStep, m: &mut dyn Measure) {
    let mid = r.y + r.h / 2.0;
    c.icon(RectF::new(r.x + 2.0, mid - 7.0, 14.0, 14.0), step.icon, c.text2());
    let st = TextStyle { mono: true, ..c.ts(12.5, 400, c.text2()) };
    let tx = r.x + 32.0;
    let summary = m.ellipsize(&step.summary, r.x + r.w - 22.0 - tx, &st);
    let end = tx + m.text_width(&summary, &st) + 8.0;
    c.text((tx, mid - 12.5 * 1.3 / 2.0), summary, st);
    match step.ok {
        Some(ok) => mark_disc(c, format!("cmd-ans-mark-{i}"), RectF::new(end, mid - 7.0, 14.0, 14.0), ok),
        None => c.text((end, mid - 13.0 * 1.3 / 2.0), "…", c.ts(13.0, 400, c.text2())),
    }
}

/// The prototype's `.step.done .st`: a white ✓ on mint, or ✕ on red. Each
/// has an `id` of its own: two plates of one id are one element on the GPU.
fn mark_disc(c: &mut Ctx, id: impl Into<String>, r: RectF, ok: bool) {
    let a = &c.input.theme.accent;
    let ([top, bottom], icon) = if ok { (a.mint, Icon::Check) } else { (a.danger_soft, Icon::Close) };
    c.plate(id, r, PlateStyle::fill(r.w / 2.0, top, bottom));
    c.icon(RectF::new(r.x + 2.5, r.y + 2.5, r.w - 5.0, r.h - 5.0), icon, Color::WHITE);
}

/// The permission Nova waits for: its title and the buttons on one row,
/// the command under them in a terminal's colours (the prototype's
/// `.approve code`). The button the keyboard is on wears the accent and
/// the ring: one default, not two.
fn approval(c: &mut Ctx, r: RectF, v: &AnswerView, code: &[String], m: &mut dyn Measure) {
    c.plate("cmd-ans-ask", r, c.tile(14.0));
    let x = r.x + ans::TILE_PAD;
    let head = r.y + ans::TILE_PAD;
    let accent = Tint::Accent(c.accent()[1]);
    let (deny, allow) = if v.focus == 0 { (Tint::Clear, accent) } else { (accent, Tint::Clear) };
    let rects = c.button_row("cmd-ans-btn", r.x + r.w - ans::TILE_PAD, head, Size::S, &[(deny, "Отклонить", Action::Nova(NovaAction::Deny)), (allow, "Разрешить", Action::Nova(NovaAction::Allow))], m);
    // 0 «Разрешить» (last in the row), 1 «Отклонить».
    if let Some(b) = rects.get(if v.focus == 0 { 1 } else { 0 }) {
        control::focus_ring(c, *b, b.h / 2.0);
    }
    let title = if v.command { "Nova хочет выполнить команду" } else { "Nova просит разрешения" };
    let st = c.ts(13.0, 600, c.text_color());
    let left = rects.first().map_or(r.x + r.w, |b| b.x) - 12.0;
    c.text((x, head + (ans::TILE_HEAD - 13.0 * 1.3) / 2.0), m.ellipsize(title, left - x, &st), st);
    let bx = RectF::new(x, head + ans::TILE_HEAD + ans::GAP, r.w - 2.0 * ans::TILE_PAD, 2.0 * ans::CODE_PAD + code.len().max(1) as f32 * ans::CODE_LINE);
    let [top, bottom] = c.pal().terminal_frame;
    c.plate("cmd-ans-code", bx, PlateStyle::fill(10.0, top, bottom));
    let cs = code_style(c);
    for (i, line) in code.iter().enumerate() {
        let ly = bx.y + ans::CODE_PAD + i as f32 * ans::CODE_LINE;
        c.text((bx.x + 12.0, ly + (ans::CODE_LINE - 13.0 * 1.3) / 2.0), line, cs);
    }
}

/// What the keys do now, and «Открыть в Помощнике» with its key, told
/// as the rows tell theirs; a failure says why beside a ✕.
fn foot(c: &mut Ctx, r: RectF, v: &AnswerView, m: &mut dyn Measure) {
    let mid = r.y + r.h / 2.0;
    let thinking = v.text.trim().is_empty();
    let status = match v.phase {
        // The body says it while nothing is there yet.
        AnswerPhase::Asking | AnswerPhase::Working if thinking && v.approval.is_none() => String::new(),
        _ if v.question.is_some() => "↑ ↓ выбрать · Enter — ответить".to_owned(),
        _ if v.approval.is_some() => "← → выбрать · Enter — ответить".to_owned(),
        AnswerPhase::Asking | AnswerPhase::Working => "Esc — скрыть, Nova продолжит".to_owned(),
        AnswerPhase::Done => "Готово".to_owned(),
        AnswerPhase::Failed(why) => format!("Не вышло: {why}"),
    };
    let label = "Открыть в Помощнике";
    let bw = c.button_width(Size::S, label, m);
    let rects = c.button_row("cmd-ans-open", r.x + r.w, mid - Size::S.height() / 2.0, Size::S, &[(Tint::Clear, label, Action::Nova(NovaAction::Open))], m);
    let mut left = rects.first().map_or(r.x + r.w - bw, |b| b.x);
    if v.approval.is_none() {
        // Enter opens it while no permission waits: a hint, not a button.
        let st = c.ts(12.0, 400, c.text2());
        left -= 8.0 + m.text_width("Enter", &st);
        c.text((left, mid - 12.0 * 1.3 / 2.0), "Enter", st);
    }
    let mut x = r.x;
    let failed = matches!(v.phase, AnswerPhase::Failed(_));
    if failed {
        mark_disc(c, "cmd-ans-mark", RectF::new(x, mid - 7.0, 14.0, 14.0), false);
        x += 14.0 + 8.0;
    }
    let st = c.ts(13.0, 400, if failed { c.text_color() } else { c.text2() });
    let status = m.ellipsize(&status, left - 12.0 - x, &st);
    c.text((x, mid - 13.0 * 1.3 / 2.0), status, st);
}

/// The reply without the Markdown marks the bar does not draw: headings'
/// `#`, emphasis, code ticks; list items get a bullet.
fn plain(text: &str) -> String {
    text.lines()
        .map(|line| {
            let t = line.trim_start();
            let t = t.trim_start_matches('#').trim_start();
            let t = match t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
                Some(rest) => format!("• {rest}"),
                None => t.to_owned(),
            };
            t.replace("**", "").replace("__", "").replace('`', "")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    fn answer(text: &str, approval: Option<&'static str>) -> AnswerView<'static> {
        let text: &'static str = Box::leak(text.to_owned().into_boxed_str());
        AnswerView { text, steps: &[], approval, command: true, focus: 1, phase: AnswerPhase::Working, question: None }
    }

    fn scene(a: AnswerView) -> (Scene, RectF) {
        let t = Box::leak(Box::new(theme()));
        let mut input = input(t, &[]);
        input.command_bar = Some(CommandBarView { text: "Сколько места на диске?", caret: 0, selection: None, rows: &[], selected: 0, answer: Some(a), pose: None });
        let bar = bar_rect(input.zone, &t.shell, 1);
        (build(&input, &mut Mono), bar)
    }

    #[test]
    fn the_marks_of_finished_steps_and_of_a_failure_have_ids_of_their_own() {
        let steps: &'static [AnswerStep] = Box::leak(Box::new([
            AnswerStep { icon: Icon::Check, summary: "df -h".into(), ok: Some(true) },
            AnswerStep { icon: Icon::Check, summary: "du -sh ~".into(), ok: Some(false) },
        ]));
        for phase in [AnswerPhase::Done, AnswerPhase::Failed("нет связи")] {
            let (s, _) = scene(AnswerView { steps, phase, ..answer("Свободно 214 ГБ.", None) });
            assert!(plate(&s, "cmd-ans-mark-0").is_some() && plate(&s, "cmd-ans-mark-1").is_some());
            assert_eq!(repeated_ids(&s), Vec::<String>::new(), "one id for two elements of the GPU");
        }
    }

    #[test]
    fn the_reply_takes_the_rows_place_and_the_bar_grows_with_it() {
        let (s, _) = scene(answer("Свободно 214 ГБ из 512.", None));
        assert!(texts(&s).contains(&"Свободно 214 ГБ из 512."));
        assert!(texts(&s).contains(&"Сколько места на диске?"), "the question stays in the field");
        assert!(plate(&s, "cmd-caret").is_none(), "no caret: it takes no more keys");
        assert_eq!(s.hit_test(5.0, 900.0), Some(&Action::CloseCommandBar));
        let short = plate(&s, "cmd").unwrap().h;
        let (long, _) = scene(answer(&"слово ".repeat(200), None));
        assert!(plate(&long, "cmd").unwrap().h > short, "a longer reply, a taller bar");
        assert!(texts(&long).iter().any(|t| t.ends_with('…')), "what does not fit is cut");
    }

    #[test]
    fn a_permission_waits_with_its_buttons_and_the_ring_on_one() {
        let (s, _) = scene(answer("Удалю старые логи.", Some("rm -rf /var/log/old")));
        assert!(texts(&s).contains(&"rm -rf /var/log/old"));
        let deny = s.hits.iter().find(|h| h.action == Action::Nova(NovaAction::Deny)).expect("«Отклонить»").rect;
        let ring = plate(&s, "cc-ring").expect("the keyboard's ring");
        assert!(ring.x < deny.x && ring.x + ring.w > deny.x + deny.w, "around «Отклонить» first: a habitual Enter never gives it");
        assert!(s.hits.iter().any(|h| h.action == Action::Nova(NovaAction::Allow)));
        assert!(texts(&s).contains(&"Nova хочет выполнить команду"));
        assert!(texts(&s).contains(&"← → выбрать · Enter — ответить"), "the foot says what the keys do now");
        assert!(!texts(&s).contains(&"Enter"), "Enter is the permission's then, not the window's");
        let long = "sudo apt install -y docker.io docker-compose docker-buildx containerd runc tini pigz bridge-utils ubuntu-fan";
        let (wrapped, _) = scene(answer("Поставлю.", Some(long)));
        let code = plate(&wrapped, "cmd-ans-code").unwrap();
        assert!(code.h > plate(&s, "cmd-ans-code").unwrap().h, "a long command wraps instead of being cut");
    }

    #[test]
    fn the_foot_opens_the_conversation_in_the_window() {
        let (s, _) = scene(AnswerView { phase: AnswerPhase::Done, ..answer("Готово.", None) });
        assert!(s.hits.iter().any(|h| h.action == Action::Nova(NovaAction::Open)));
        assert!(texts(&s).contains(&"Enter") && texts(&s).contains(&"Готово"));
        assert!(plate(&s, "cmd-ans-key").is_none(), "Enter is a hint, not a second button");
        let (s, _) = scene(AnswerView { phase: AnswerPhase::Failed("служба не отвечает"), ..answer("", None) });
        assert!(texts(&s).contains(&"Не вышло: служба не отвечает"));
        let (s, _) = scene(AnswerView { phase: AnswerPhase::Asking, ..answer("", None) });
        assert!(texts(&s).contains(&"Задаю вопрос…") && !texts(&s).iter().any(|t| t.starts_with("Esc")), "one status, in the body");
    }

    #[test]
    fn markdown_marks_go_and_lines_wrap() {
        assert_eq!(plain("## План\n- **Найти** `тест`\n* второй"), "План\n• Найти тест\n• второй");
        let st = TextStyle { size: 10.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let w = wrap::lines("один два три\n\n\nчетыре", 50.0, 8, &st, &mut Mono);
        assert_eq!((w.lines, w.cut), (vec!["один два".to_owned(), "три".to_owned(), String::new(), "четыре".to_owned()], false));
        let w = wrap::lines(&"а ".repeat(100), 20.0, 3, &st, &mut Mono);
        assert!(w.cut && w.lines.len() == 3 && w.lines[2].ends_with('…'));
    }
}
