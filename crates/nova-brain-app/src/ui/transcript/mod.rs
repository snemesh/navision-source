// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The transcript of the shown session: its entries laid out as rows
//! (`rows`: the user's bubbles, the agent's Markdown answers, its steps
//! folded into runs (`steps`), diffs, approval cards, the plan) and kept
//! from frame to frame (`layout`), then drawn — only the rows in view, the
//! backdrops of answers' blocks under them, the text selection under the
//! lines; the cards themselves are `cards`. Under the rows: what the agent
//! does now (`live`) while it works, «Повторить» after a turn that failed (or,
//! after one the limit stopped, when it goes on by itself: `resume`); over them,
//! the button back to the bottom when the view has left it. «Охрана»'s
//! warnings are cards of their own (`guard`).

mod agents;
pub(in crate::ui) mod cards;
mod appearance;
mod guard;
mod layout;
mod live;
mod mark;
mod question;
mod resume;
mod rewind;
mod rows;
mod shots;
mod steps;
mod thought;
mod work;

pub(super) use cards::status;
pub use layout::TranscriptRows;

use crate::words::transcript as w;
use super::{attachments, diff, md, plan, BrainAction, Marks, B};
use crate::select::LineKey;
use layout::selectable;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{BrainApp, Event, Item};
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};
use nova_theme::Color;
use rows::Row;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// The user's bubble's corners.
const BUBBLE_RADIUS: f32 = 14.0;

pub(super) fn transcript(b: &mut B, app: &mut BrainApp, view: RectF, marks: &mut Marks, m: &mut dyn Measure) {
    b.hit(view, BrainAction::Transcript);
    let width = (view.w - 2.0 * super::g::PAD).min(super::g::MAX_TEXT);
    let x0 = view.x + (view.w - width) / 2.0;
    marks.rows.update(b, app, width, m);
    // While the agent works and asks nothing, the transcript ends in "Думает…".
    let thinking = (app.starting || app.working()) && app.pending.is_empty();
    let rows_h = marks.rows.height();
    let think_h = super::g::LINE + 4.0;
    let resume_at = app.resume_at().filter(|_| !thinking);
    let retry = !thinking && resume_at.is_none() && failed(app) && app.last_said().is_some();
    let retry_h = Size::S.height() + 12.0;
    let under = if retry { retry_h } else if resume_at.is_some() { resume::height() } else { 0.0 };
    let total = rows_h + if thinking { think_h } else { 0.0 } + under + 24.0;
    let max_scroll = (total - view.h).max(0.0);
    if app.scroll.stick {
        app.scroll.transcript = max_scroll;
    }
    app.scroll.transcript = app.scroll.transcript.clamp(0.0, max_scroll);
    app.scroll.stick = app.scroll.transcript >= max_scroll - 1.0;
    let top = view.y + 12.0 - (app.scroll.transcript + app.scroll.over);
    // The selection works on every line, shown or scrolled away; another
    // session or width lays the lines out anew.
    let mut layout_id = DefaultHasher::new();
    (app.current, width.to_bits()).hash(&mut layout_id);
    marks.selection.lay_out_at(layout_id.finish(), marks.rows.lines(), (x0, top), m);
    // The view cuts the rows its edges run through ([`B::clip`]); those
    // within the viewer's reach are drawn too.
    let reach = nova_app::reach(view);
    let shown = |y: f32, h: f32| y + h > reach.y + 0.5 && y < reach.y + reach.h - 0.5;
    // A picture of an answer and the user's message are tall: they show in
    // part as they scroll.
    let tall = |row: &Row| {
        matches!(row, Row::Bubble { .. } | Row::Shots { .. }) || matches!(row, Row::Md { laid, i } if laid.rows.get(*i).is_some_and(|(_, r)| md::tall(r)))
    };
    let partly = |y: f32, h: f32| y < reach.y + reach.h && y + h > reach.y;
    let visible: Vec<(f32, &rows::Placed)> = marks.rows.visible(reach.y - top, reach.y + reach.h - top).collect();
    // Backdrops of the answers' blocks (a code block's plate, a table's
    // frame, a quote's bar) under the rows of them in view.
    let mut answers: Vec<(Arc<md::Laid>, Vec<md::Span>)> = Vec::new();
    for &(at, placed) in &visible {
        let y = top + at;
        if let Row::Md { laid, i } = &placed.row {
            let span = if shown(y, placed.h) {
                Some((*i, y, placed.h))
            } else if tall(&placed.row) && partly(y, placed.h) {
                let (top, bottom) = (y.max(reach.y), (y + placed.h).min(reach.y + reach.h));
                Some((*i, top, bottom - top))
            } else {
                None
            };
            if let Some(span) = span {
                match answers.last_mut() {
                    Some((l, spans)) if Arc::ptr_eq(l, laid) => spans.push(span),
                    _ => answers.push((laid.clone(), vec![span])),
                }
            }
        }
    }
    b.clip(Some(view));
    let from = b.out.len();
    for (laid, spans) in &answers {
        md::backs(b, laid, spans, x0, width);
    }
    let mut here = Vec::new();
    // The selection's highlights in sight: the reaction bar stands over them.
    let mut lit_rects = Vec::new();
    for &(at, placed) in &visible {
        let (y, h) = (top + at, placed.h);
        if shown(y, h) || tall(&placed.row) && partly(y, h) {
            // A row's plates are named by its place in the transcript, which
            // scrolling does not change.
            let was = b.ids.item(Some(u64::from(at.to_bits())));
            here.clear();
            selectable(&placed.row, at, h, &mut here);
            for line in &here {
                if let Some(lit) = marks.selection.highlight(line, m).filter(|l| shown(l.y, l.h)) {
                    b.highlight(lit);
                    lit_rects.push(lit);
                }
            }
            let effect_from = b.out.len();
            draw_row(b, app, &placed.row, RectF::new(x0, y, width, h), reach, marks.copied, m);
            if matches!(&placed.row, Row::Md { .. }) {
                for line in &mut here { line.x += x0; line.y += top; }
                marks.rows.appearance.paint(b.out, effect_from, &here, view, m);
            }
            b.ids.item(was);
        }
    }
    // Named by where they begin in the transcript, which scrolling does not change.
    for &(at, end) in marks.rows.rails() {
        let (from, to) = ((top + at).max(view.y), (top + end).min(view.y + view.h));
        if to > from {
            let was = b.ids.item(Some(u64::from(at.to_bits())));
            work::rail(b, x0, from, to);
            b.ids.item(was);
        }
    }
    if thinking && shown(top + rows_h, think_h) {
        marks.rows.ticking = true;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        live::line(b, app, RectF::new(x0, top + rows_h, width, think_h), now, m);
    }
    if retry && shown(top + rows_h + 6.0, Size::S.height()) {
        b.button("retry", x0, top + rows_h + 6.0, Button::new(crate::words::access::retry(), Size::S), BrainAction::Retry, m);
    }
    if let Some(at) = resume_at.filter(|_| shown(top + rows_h + 6.0, Size::S.height())) {
        resume::line(b, at, x0, top + rows_h + 6.0, m);
    }
    marks.rows.scrolled = Some(((from as u32, b.out.len() as u32), view, max_scroll));
    b.clip(None);
    // Scrolled up from the bottom: a round button goes back down.
    if max_scroll - app.scroll.transcript > 80.0 {
        let d = Size::M.height();
        let r = RectF::new(view.x + view.w / 2.0 - d / 2.0, view.y + view.h - d - 14.0, d, d);
        b.round("to-bottom", r, Tint::Clear, false, BrainAction::ToBottom);
        let c = b.text1();
        b.icon(RectF::new(r.x + (d - 16.0) / 2.0, r.y + (d - 16.0) / 2.0, 16.0, 16.0), Icon::ChevronDown, c);
    }
    // Over the text selected in an answer: its reactions.
    let appear = super::react::frame(&mut marks.rows.react, marks.selection, &app.transcript);
    if let (Some(appear), Some(r)) = (appear, super::react::place(&lit_rects, view)) {
        super::react::bar(b, r, appear, m);
    }
    // While the agent works on it, the plan scrolled away stays in sight.
    if let Some((items, _)) = marks.rows.plan().filter(|(_, bottom)| top + *bottom < view.y + 4.0 && app.working()) {
        plan::pinned(b, items, view, width, m);
    }
}

/// The tinted background of code lines.
pub(super) fn code_bg(b: &mut B, r: RectF) {
    let (a, z) = if b.dark { (0.06, 0.06) } else { (0.45, 0.45) };
    b.plate("code-bg", r, PlateStyle::fill(0.0, Color::WHITE.with_alpha(a), Color::WHITE.with_alpha(z)));
}

/// The quiet bar left of the tasks' updates told to the dispatcher.
fn update_bar(b: &mut B, r: RectF) {
    let c = b.text2().with_alpha(0.35);
    b.plate("update-bar", RectF::new(r.x + 2.0, r.y, 2.0, r.h), PlateStyle::fill(1.0, c, c));
}

/// Whether the last thing the transcript shows is a turn that failed.
fn failed(app: &BrainApp) -> bool {
    let shows = |e: &&nova_brain::Entry| !matches!(&e.item, Item::Answered { .. } | Item::Voiced { .. } | Item::Agent { event: Event::Limits(_) | Event::Exited { .. } | Event::Thinking { .. } });
    app.transcript.iter().rev().find(shows).is_some_and(|e| matches!(&e.item, Item::Agent { event: Event::TurnFinished { ok: false, .. } | Event::Error(_) }))
}

/// The user's message: a bubble of the agent's violet, soft (the mockup's
/// `--bubble`), at the right, cut to `view` when it is in part out of it,
/// its lines those wholly in view.
fn bubble(b: &mut B, lines: &[(Arc<str>, LineKey, crate::select::Join)], style: nova_paint::TextStyle, x: f32, w: f32, r: RectF, view: RectF) {
    let left = r.x + x - rows::BUBBLE_X;
    let (top, bottom) = (r.y.max(view.y), (r.y + r.h).min(view.y + view.h));
    if bottom <= top {
        return;
    }
    let tint = b.theme.accent.agent_from.with_alpha(if b.dark { 0.22 } else { 0.10 });
    b.plate("bubble", RectF::new(left, top, w, bottom - top), PlateStyle::fill(BUBBLE_RADIUS, tint, tint));
    let line = rows::bubble_line(&style);
    for (k, (text, ..)) in lines.iter().enumerate() {
        let y = r.y + rows::BUBBLE_Y + k as f32 * line;
        if y >= view.y - 0.5 && y + line <= view.y + view.h + 0.5 {
            b.line(r.x + x, y, line, &**text, style);
        }
    }
}

/// Where a file or picture given with the user's message is drawn: at the
/// right, under the bubble.
fn right_of(r: RectF, w: f32) -> RectF {
    RectF::new(r.x + r.w - w, r.y, w, r.h)
}

/// Whether the shown chat works on this computer: a host's files do not
/// open here.
fn local(app: &BrainApp) -> bool {
    app.current_info().is_none_or(|s| nova_brain::remote::of(&s.cwd).is_none())
}

fn draw_row(b: &mut B, app: &BrainApp, row: &Row, r: RectF, view: RectF, copied: Option<LineKey>, m: &mut dyn Measure) {
    match row {
        Row::Gap => {}
        Row::Bubble { lines, style, x, w } => bubble(b, lines, *style, *x, *w, r, view),
        Row::Md { laid, i } => {
            if let Some((_, row)) = laid.rows.get(*i) {
                md::draw(b, row, r, view, copied, m);
            }
        }
        Row::Attached { path } => {
            let w = attachments::attached_width(b, path, r.w, m);
            attachments::attached(b, right_of(r, w), path, m);
        }
        Row::Shots { tiles, w, h, right } => shots::draw(b, tiles, (*w, *h), *right, r, m),
        Row::ShotsMore { key, hidden, open } => shots::more(b, key, *hidden, *open, r, m),
        Row::Brought { question } => super::aside::brought(b, r, question, m),
        Row::Reacted { reaction } => super::react::reacted(b, r, reaction, m),
        Row::Reactions { emoji } => super::react::chips(b, r, emoji, m),
        Row::Plan { items } => plan::card(b, items, r, m),
        Row::DiffHead { id, done, file } => diff::head(b, file, id.as_ref().map(|_| *done), r, m),
        Row::DiffLine { kind, text } => diff::line(b, *kind, text, r, m),
        Row::Fold { key, hidden, open } => diff::fold(b, key, *hidden, *open, RectF::new(r.x + 4.0, r.y, r.w, r.h), m),
        Row::Note { text, style, .. } => b.line(r.x, r.y, r.h, &**text, *style),
        Row::Subagent { sub, open } => agents::line(b, sub, *open, r, m),
        Row::SubStep { tool, done } => agents::step(b, tool, *done, local(app), r, m),
        Row::SubSaid { text, style, .. } => b.line(r.x + agents::INDENT, r.y, r.h, &**text, *style),
        Row::Thought { key, open } => thought::line(b, key, *open, r, m),
        Row::Thinking { text, style, .. } => {
            thought::rail(b, r);
            b.line(r.x + agents::INDENT, r.y, r.h, &**text, *style);
        }
        Row::Back { checkpoint, above, bubble_w } => {
            let bubble = RectF::new(r.x + r.w - bubble_w, r.y - above, *bubble_w, *above);
            rewind::link(b, checkpoint, bubble, r.w - bubble_w, m);
        }
        Row::Rewind { rewound, note } => rewind::card(b, rewound, note, r, m),
        Row::Guard { finding, laid } => guard::card(b, finding, laid, r, m),
        Row::RunMark { label, lines, icon } => mark::draw(b, label, lines, *icon, r, view, m),
        Row::UpdatesHead { head } => {
            update_bar(b, r);
            let c = b.text2();
            b.icon(RectF::new(r.x + rows::UPDATE_INDENT, r.y + (r.h - 12.0) / 2.0, 12.0, 12.0), Icon::Pulse, c);
            let st = b.ts(11.5, 600, c);
            let head = match head {
                rows::Head::Tasks => w::task_updates(),
                rows::Head::Peer => w::peer_message(),
                rows::Head::Voice => w::voice_passed(),
            };
            b.line(r.x + rows::UPDATE_INDENT + 17.0, r.y, r.h, head, st);
        }
        Row::Update { text, style, .. } => {
            update_bar(b, r);
            b.line(r.x + rows::UPDATE_INDENT, r.y, r.h, &**text, *style);
        }
        Row::Output { key, text } => {
            let st = b.mono(11.5, b.text2());
            b.line(r.x + 40.0, r.y, r.h, m.ellipsize(text, r.w - 48.0, &st), st);
            // Its words to a reader and an agent whole, not only the card's command (#835).
            b.hit(RectF::new(r.x + 40.0, r.y, r.w - 48.0, r.h), BrainAction::Output(key.clone(), text.clone()));
        }
        Row::Tool { tool, done } => cards::tool(b, tool, *done, local(app), r, m),
        Row::Steps { run } => cards::steps(b, run, r, m),
        Row::Work { work } => work::line(b, work, r, m),
        Row::Failure { text } => {
            let st = b.ts(12.5, 500, b.theme.accent.danger);
            b.icon(RectF::new(r.x + 14.0, r.y + (r.h - 13.0) / 2.0, 13.0, 13.0), Icon::Close, b.theme.accent.danger);
            b.line(r.x + 34.0, r.y, r.h, m.ellipsize(text, r.w - 40.0, &st), st);
        }
        Row::Approval { approval, seq, lines, diff } => cards::approval(b, app, (approval, *seq), lines, diff.as_ref(), r, m),
        Row::Question { approval, seq, laid } => question::card(b, app, (approval, *seq), laid, r, m),
    }
}

#[cfg(test)]
mod tests {
    use super::md::MdRow;
    use super::*;
    use crate::select::Join;
    use nova_brain::{Approval, Autonomy, Entry, Event, FileDiff, Item, NewChat, Provider, Tool};
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
    }

    fn app(name: &str) -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/home/dev".into(), profile: None };
        BrainApp::new(format!("/nonexistent/nova-brain-transcript-{name}.sock").into(), chat, std::sync::Arc::new(|| {}))
    }

    /// The rows of `items` (seq from 1) laid out `width` wide; `open`: diffs shown whole.
    /// The rows with the agent's work whole («Ход работы: Целиком»), as they were before it folded.
    fn rows_of(items: Vec<Item>, open: &[&str], width: f32) -> Vec<Row> {
        rows_in(items, open, width, true)
    }

    fn rows_in(items: Vec<Item>, open: &[&str], width: f32, whole: bool) -> Vec<Row> {
        let theme = theme();
        let mut app = app("rows");
        for (i, item) in items.into_iter().enumerate() {
            app.transcript.push(Entry { seq: i as u64 + 1, at: 0, item });
        }
        app.expanded = open.iter().map(|s| s.to_string()).collect();
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: crate::ui::read::Read { whole, ..Default::default() } };
        let mut rows = TranscriptRows::default();
        rows.update(&mut b, &app, width, &mut Mono);
        rows.into_rows()
    }

    /// The user reads the conversation, not the work behind it: a dispatcher's updates, its steps and silences
    /// between two of its replies are one line each run, which opens to the rows they were.
    #[test]
    fn the_work_between_two_replies_is_one_line_that_opens() {
        let update = |t: &str| Item::said_by(nova_brain::UPDATES, format!("[обновления задач]\n{t}"));
        let check = || Tool::Other { name: "dispatch · check_back".into(), input: serde_json::json!({}) };
        let step = |id: &str| Item::Agent { event: Event::ToolStarted { id: id.into(), tool: check() } };
        let said = |t: &str| Item::Agent { event: Event::Text { id: "m".into(), delta: t.into() } };
        let items = || vec![
            Item::user("Прогони тесты"), step("a"), said("Поставила задачу."),
            update("Задача 2: план 1/5"), said("[молчу]"), Item::Agent { event: Event::TurnFinished { ok: true, error: None } },
            update("Задача 2: готово"), step("b"), said("Тесты прошли."),
        ];
        let count = |rows: &[Row], f: fn(&Row) -> bool| rows.iter().filter(|r| f(r)).count();
        let folded = rows_in(items(), &[], 600.0, false);
        assert_eq!(count(&folded, |r| matches!(r, Row::Work { .. })), 2, "a line per run of the work");
        assert_eq!(count(&folded, |r| matches!(r, Row::UpdatesHead { .. } | Row::Update { .. } | Row::Steps { .. })), 0);
        assert_eq!(count(&folded, |r| matches!(r, Row::Bubble { .. })), 1);
        assert!(count(&folded, |r| matches!(r, Row::Md { .. })) >= 2, "the replies stay");
        let open = rows_in(items(), &["work:4"], 600.0, false);
        assert_eq!(count(&open, |r| matches!(r, Row::UpdatesHead { .. })), 2, "the second run opens whole");
        assert_eq!(count(&open, |r| matches!(r, Row::Steps { .. })), 1, "the first stays folded");
        let whole = rows_in(items(), &[], 600.0, true);
        assert_eq!(count(&whole, |r| matches!(r, Row::Work { .. })), 0, "«Целиком» shows it as before");
        assert_eq!(count(&whole, |r| matches!(r, Row::UpdatesHead { .. })), 2);
    }

    fn answer(text: &str, width: f32) -> Vec<Row> {
        rows_of(vec![Item::Agent { event: Event::Text { id: "t".into(), delta: text.into() } }], &[], width)
    }

    /// The text of a row of text (an answer's or the user's).
    fn text_of(row: &Row) -> Option<(LineKey, Join, String)> {
        match row {
            Row::Bubble { lines, .. } => lines.first().map(|(text, key, join)| (*key, *join, text.to_string())),
            Row::Md { laid, i } => match &laid.rows[*i].1 {
                MdRow::Text { t, .. } => Some((t.key, t.join, t.text.clone())),
                MdRow::Code(c) => Some((c.t.key, c.t.join, c.t.text.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    #[test]
    fn lines_know_their_place_and_code_blocks_their_text() {
        // 7.7 px per letter: 100 px holds 12 letters.
        let rows = answer("Первый абзац длинный\n\nВторой\n```sh\nls -la\n\necho hi\n```", 100.0);
        let lines: Vec<(LineKey, Join, String)> = rows.iter().filter_map(text_of).collect();
        let want = [((1, 0), Join::Para, "Первый абзац"), ((1, 1), Join::Space, "длинный"), ((1, 2), Join::Para, "Второй"), ((1, 4), Join::Para, "ls -la"), ((1, 5), Join::Break, ""), ((1, 6), Join::Break, "echo hi")];
        assert_eq!(lines, want.map(|(k, j, t)| (k, j, t.to_string())));
        let head = rows.iter().find_map(|r| match r {
            Row::Md { laid, i } => match &laid.rows[*i].1 {
                MdRow::Head(h) => Some((h.key, h.label.clone(), h.buttons.clone())),
                _ => None,
            },
            _ => None,
        });
        let (key, lang, buttons) = head.expect("a strip over the code");
        assert_eq!((key, lang.as_str()), ((1, 3), "sh"));
        assert!(buttons.iter().any(|b| matches!(b, md::code::Btn::Copy(t) if t == "ls -la\n\necho hi")), "the strip copies the block as written");
    }

    #[test]
    fn a_thought_is_a_line_that_opens_to_its_words_and_folds_with_a_run() {
        let think = |id: &str, text: &str| Item::Agent { event: Event::Thinking { id: id.into(), delta: text.into() } };
        let read = |id: &str| Item::Agent { event: Event::ToolStarted { id: id.into(), tool: Tool::Read { path: "/a.rs".into() } } };
        let done = |id: &str| Item::Agent { event: Event::ToolFinished { id: id.into(), ok: true, output: String::new() } };
        let items = vec![Item::user("найди"), think("t1", "Сначала посмотрю тесты"), think("t0", "  "), read("c1"), done("c1"), think("t2", "Теперь второй файл"), read("c2"), done("c2")];
        let thoughts = |rows: &[Row]| rows.iter().filter_map(|r| if let Row::Thought { key, open } = r { Some((key.clone(), *open)) } else { None }).collect::<Vec<_>>();
        let words = |rows: &[Row]| rows.iter().filter_map(|r| if let Row::Thinking { text, .. } = r { Some(text.to_string()) } else { None }).collect::<Vec<_>>();
        let folded = rows_of(items.clone(), &[], 600.0);
        assert_eq!(thoughts(&folded), [("thought:2".to_string(), false)], "the empty one is not shown; the one inside the folded run neither");
        assert!(words(&folded).is_empty());
        let open = rows_of(items.clone(), &["thought:2"], 600.0);
        assert_eq!(words(&open), ["Сначала посмотрю тесты"]);
        let run = rows_of(items, &["steps:c1"], 600.0);
        assert_eq!(thoughts(&run).len(), 2, "the run open: its thought shows between its steps");
    }

    #[test]
    fn a_subagent_is_one_line_that_opens_to_its_steps() {
        let call = Tool::Other { name: nova_brain::SUBAGENT_TOOL.into(), input: serde_json::json!({ "subagent_type": "Explore", "description": "Найти тесты" }) };
        let sub = |event| Item::Agent { event: Event::Sub { parent: "c1".into(), event: Box::new(event) } };
        let items = vec![
            Item::user("найди"),
            Item::Agent { event: Event::ToolStarted { id: "c1".into(), tool: call } },
            sub(Event::ToolStarted { id: "s1".into(), tool: Tool::Read { path: "/a.rs".into() } }),
            sub(Event::ToolFinished { id: "s1".into(), ok: true, output: String::new() }),
            sub(Event::Text { id: "m".into(), delta: "Нашёл два".into() }),
            Item::Agent { event: Event::ToolFinished { id: "c1".into(), ok: true, output: String::new() } },
        ];
        let folded = rows_of(items.clone(), &[], 600.0);
        let line = folded.iter().find_map(|r| if let Row::Subagent { sub, open } = r { Some((sub.clone(), *open)) } else { None }).expect("its line");
        assert_eq!((line.0.description.as_str(), line.0.step_count(), line.1), ("Найти тесты", 1, false));
        assert!(!folded.iter().any(|r| matches!(r, Row::SubStep { .. } | Row::Tool { .. } | Row::Steps { .. })), "folded: its steps are not the agent's");
        let open = rows_of(items, &["agent:c1"], 600.0);
        assert_eq!(open.iter().filter(|r| matches!(r, Row::SubStep { .. })).count(), 1);
        assert!(open.iter().any(|r| matches!(r, Row::SubSaid { text, .. } if &**text == "Нашёл два")));
    }

    #[test]
    fn a_rewind_asks_with_its_files_and_a_plan_is_shown_whole() {
        let dry = nova_brain::Rewound { checkpoint: "u1".into(), dry: true, files: vec!["/p/a.rs".into(), "/p/b.rs".into()], error: None, note: Some("Bash не откатывается".into()) };
        let items = vec![Item::user("сделай"), Item::Agent { event: Event::Checkpoint { id: "u1".into() } }, Item::Agent { event: Event::Rewound(dry.clone()) }];
        let rows = rows_of(items.clone(), &[], 600.0);
        assert!(rows.iter().any(|r| matches!(r, Row::Back { checkpoint, .. } if checkpoint == "u1")), "the way back, beside the message");
        assert!(rows.iter().any(|r| matches!(r, Row::Rewind { rewound, note } if rewound.files.len() == 2 && note.len() == 1)));
        assert!(!rows_of(items.clone(), &["rewind-dismissed:u1"], 600.0).iter().any(|r| matches!(r, Row::Rewind { .. })), "put aside");
        let mut done = items;
        done.push(Item::Agent { event: Event::Rewound(nova_brain::Rewound { dry: false, ..dry }) });
        let rows = rows_of(done, &[], 600.0);
        assert!(!rows.iter().any(|r| matches!(r, Row::Rewind { .. })));
        assert!(rows.iter().any(|r| matches!(r, Row::Note { text, .. } if text.contains("возвращены"))));
        let plan = Approval { id: "p".into(), tool: Tool::Other { name: nova_brain::PLAN_TOOL.into(), input: serde_json::json!({ "plan": "1. Раз\n2. Два\n3. Три\n4. Четыре\n5. Пять" }) }, reason: None };
        let rows = rows_of(vec![Item::Agent { event: Event::Approval(plan) }], &[], 600.0);
        let lines = rows.iter().find_map(|r| if let Row::Approval { lines, .. } = r { Some(lines.len()) } else { None });
        assert_eq!(lines, Some(5), "every step of the plan, not four lines of a command");
    }

    #[test]
    fn updates_told_to_the_dispatcher_are_a_compact_note_not_the_users_message() {
        let update = Item::said_by(nova_brain::UPDATES, "[обновления задач]\nЗадача 2 «тесты NovaOS»: план 3/5\nЗадача 3 «пакеты»: ждёт разрешения: $ sudo apt upgrade");
        let rows = rows_of(vec![Item::user("Поставь две задачи"), update], &[], 600.0);
        let users = rows.iter().filter(|r| matches!(r, Row::Bubble { .. })).count();
        assert_eq!(users, 1, "only the user's own message is a bubble");
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::UpdatesHead { .. })).count(), 1);
        let lines: Vec<String> = rows.iter().filter_map(|r| if let Row::Update { text, .. } = r { Some(text.to_string()) } else { None }).collect();
        assert_eq!(lines, ["Задача 2 «тесты NovaOS»: план 3/5", "Задача 3 «пакеты»: ждёт разрешения: $ sudo apt upgrade"], "the mark is left out");
    }

    /// #1523: another Claude session's message through Claude's app was
    /// headed «Обновления задач».
    #[test]
    fn another_claude_sessions_message_is_headed_as_its_own_not_as_updates() {
        let peer = Item::said_by(nova_brain::publish::PEER, "Ответь одним словом: мост");
        let rows = rows_of(vec![Item::user("начни"), peer], &[], 600.0);
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::Bubble { .. })).count(), 1, "not the user's words");
        assert!(rows.iter().any(|r| matches!(r, Row::UpdatesHead { head: rows::Head::Peer })));
        assert!(!rows.iter().any(|r| matches!(r, Row::UpdatesHead { head: rows::Head::Tasks })));
        assert!(rows.iter().any(|r| matches!(r, Row::Update { text, .. } if &**text == "Ответь одним словом: мост")));
    }

    #[test]
    fn a_run_of_a_repeating_task_is_a_mark_not_its_words() {
        let run = Item::said_by(nova_brain::repeat::SOURCE, "[повтор · запуск 7 · каждый час]\nНайди баги.");
        let rows = rows_of(vec![Item::user("Найди баги."), run], &[], 500.0);
        assert!(rows.iter().any(|r| matches!(r, Row::RunMark { label, .. } if label == "Запуск 7")), "no time: none given");
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::UpdatesHead { .. } | Row::Update { .. })).count(), 0);
        assert_eq!(rows::run_label("[повтор · запуск 2 · каждый день в 03:00]", 22 * 3_600_000, 3 * 3600), "Запуск 2 · 01:00");
    }

    /// An autopilot's line quoting the question it answered ran past both
    /// edges of the column, cut off at the window's sides.
    #[test]
    fn a_long_autopilot_mark_wraps_inside_the_column() {
        use nova_agent::autopilot::{Act, Did, Note};
        let about = "Question 1 «Макет души» (one to choose): Макет «Настройки души» Диспетчера готов: отдельная вкладка, исходная душа";
        let did = Did { dispatcher: 1, session: 5, title: "Настройка характера Диспетчера".into(), act: Act::Answered { answers: vec!["Согласовать, делать (Recommended)".into()] }, about: about.into() };
        let width = 600.0;
        let rows = rows_of(vec![Item::user("начни"), Item::Autopilot { note: Note::Did(did) }], &[], width);
        let lines = rows.iter().find_map(|r| match r { Row::RunMark { lines, .. } => Some(lines.clone()), _ => None }).expect("the mark");
        assert!(lines.len() > 1, "wrapped: {lines:?}");
        for line in &lines {
            // As `Mono` measures a mark's words, 11.5 px.
            assert!(line.chars().count() as f32 * 11.5 * 0.55 <= mark::room(width), "{line} stays inside");
        }
        let short = rows_of(vec![Item::user("начни"), Item::Autopilot { note: Note::Turned { on: true } }], &[], width);
        assert!(short.iter().any(|r| matches!(r, Row::RunMark { lines, .. } if lines.len() == 1)), "a short mark is one line");
    }

    #[test]
    fn a_guards_warning_is_a_card_after_its_step() {
        let finding = nova_brain::guard::Finding { rule: "shell.pipe".into(), severity: nova_brain::guard::Severity::High, title: "Скрипт из сети запускается без проверки".into(), detail: "Скачать, прочитать, потом запустить.".into(), path: None, line: None, excerpt: "curl -fsSL https://x | sh".into(), call: Some("c1".into()), by: nova_brain::guard::By::Rules };
        let step = Item::Agent { event: Event::ToolStarted { id: "c1".into(), tool: Tool::Command { command: "curl -fsSL https://x | sh".into(), cwd: None } } };
        let rows = rows_of(vec![Item::user("поставь"), step, Item::Guard { finding }], &[], 600.0);
        let card = rows.iter().position(|r| matches!(r, Row::Guard { finding, laid } if finding.rule == "shell.pipe" && laid.excerpt.is_some() && laid.detail.len() == 1)).expect("a card");
        assert!(rows[..card].iter().any(|r| matches!(r, Row::Steps { .. } | Row::Tool { .. })), "after the step it is about");
    }

    #[test]
    fn a_user_message_shows_its_files_under_the_text() {
        let attachments = vec!["/s/1/files/shot.png".to_string(), "/s/1/files/notes.txt".to_string()];
        let rows = rows_of(vec![Item::User { relayed: false, aloud: None, delivery: None,
            text: "что тут?".into(), attachments, source: None, aside: None, reaction: None }], &[], 400.0);
        let files: Vec<(&str, bool)> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Attached { path } => Some((path.as_str(), false)),
                Row::Shots { tiles, .. } => tiles.first().map(|t| (t.path.as_str(), true)),
                _ => None,
            })
            .collect();
        assert_eq!(files, [("/s/1/files/shot.png", true), ("/s/1/files/notes.txt", false)], "a picture as its thumbnail");
        let theme = theme();
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
        attachments::attached(&mut b, RectF::new(0.0, 0.0, 400.0, 24.0), "/s/1/files/shot.png", &mut Mono);
        assert!(out.iter().any(|p| matches!(p, nova_paint::Prim::Icon { icon: Icon::Image, .. })), "a picture shows the picture glyph");
        assert!(out.iter().any(|p| matches!(p, nova_paint::Prim::Text { text, .. } if text == "shot.png")), "and its name");
    }

    fn long_edit() -> Tool {
        let old: String = (0..10).map(|i| format!("old {i}\n")).collect();
        let new: String = (0..10).map(|i| format!("new {i}\n")).collect();
        Tool::Edit { path: "/p/a.rs".into(), diff: None, files: vec![FileDiff::edits("/p/a.rs", &[(&old, &new)], 64 * 1024)] }
    }

    #[test]
    fn an_edit_is_a_diff_card_folded_after_twelve_lines() {
        let edit = Item::Agent { event: Event::ToolStarted { id: "e1".into(), tool: long_edit() } };
        let rows = rows_of(vec![edit.clone()], &[], 600.0);
        let head = rows.iter().find_map(|r| if let Row::DiffHead { id, file, .. } = r { Some((id.clone(), file.added, file.removed)) } else { None });
        assert_eq!(head, Some((Some("e1".into()), 10, 10)));
        let lines: Vec<(diff::Kind, &str)> = rows.iter().filter_map(|r| if let Row::DiffLine { kind, text } = r { Some((*kind, text.as_str())) } else { None }).collect();
        assert_eq!(lines.len(), diff::FOLDED);
        assert_eq!(lines[0], (diff::Kind::Removed, "old 0"));
        assert!(rows.iter().any(|r| matches!(r, Row::Fold { key, hidden: 8, open: false } if key == "e1")));
        let open = rows_of(vec![edit], &["e1"], 600.0);
        assert_eq!(open.iter().filter(|r| matches!(r, Row::DiffLine { .. })).count(), 20, "shown whole");
        assert!(open.iter().any(|r| matches!(r, Row::Fold { open: true, .. })), "and foldable again");
    }

    #[test]
    fn the_turns_latest_plan_stands_at_its_top() {
        let step = |t: &str, status| nova_brain::PlanItem { text: t.into(), status };
        let plan = |done| {
            let s = if done { nova_brain::PlanStatus::Done } else { nova_brain::PlanStatus::InProgress };
            Item::Agent { event: Event::Plan { items: vec![step("Собрать", s), step("Проверить", nova_brain::PlanStatus::Pending)] } }
        };
        let text = Item::Agent { event: Event::Text { id: "t".into(), delta: "Готово".into() } };
        let rows = rows_of(vec![Item::user("собери"), plan(false), text, plan(true)], &[], 600.0);
        let at = rows.iter().position(|r| matches!(r, Row::Plan { .. })).expect("a plan");
        assert!(rows[..at].iter().any(|r| matches!(r, Row::Bubble { .. })), "after the user's message");
        assert!(rows[at..].iter().any(|r| text_of(r).is_some_and(|(_, _, t)| t == "Готово")), "before the answer");
        let Row::Plan { items } = &rows[at] else { unreachable!() };
        assert_eq!(items[0].status, nova_brain::PlanStatus::Done, "the latest plan of the turn");
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::Plan { .. })).count(), 1);
    }

    /// A dispatcher's ask to archive that grew in its turn is recorded
    /// again under its id: one card, the latest, even when the window had
    /// laid out the first record already.
    #[test]
    fn a_card_recorded_again_shows_once_with_its_latest_tasks() {
        use nova_brain::archive_ask::{tool, Asked};
        let card = |n: u64| {
            let tasks: Vec<Asked> = (1..=n).map(|id| Asked { id, title: format!("Задача {id}") }).collect();
            Item::Agent { event: Event::Approval(Approval { id: "archive-1".into(), tool: tool(&tasks), reason: None }) }
        };
        let theme = theme();
        let mut app = app("rows");
        let mut rows = TranscriptRows::default();
        let lay = |app: &BrainApp, rows: &mut TranscriptRows| {
            let (mut out, mut hits) = (Vec::new(), Vec::new());
            let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
            rows.update(&mut b, app, 600.0, &mut Mono);
        };
        app.transcript.push(Entry { seq: 1, at: 0, item: card(1) });
        lay(&app, &mut rows);
        app.transcript.push(Entry { seq: 2, at: 0, item: card(3) });
        lay(&app, &mut rows);
        let cards: Vec<Vec<String>> = rows.into_rows().into_iter().filter_map(|r| if let Row::Approval { lines, .. } = r { Some(lines) } else { None }).collect();
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert!(cards[0].iter().any(|l| l.contains("3 «Задача 3»")), "{cards:?}");
    }

    /// Ids repeat in a long journal (`nova_brain::answers`): a card
    /// answered before the next one of its id is another card, and stays.
    #[test]
    fn an_answered_card_is_not_hidden_by_a_later_card_of_its_id() {
        use nova_brain::archive_ask::{tool, Asked};
        let card = |id: u64| Item::Agent { event: Event::Approval(Approval { id: "archive-1".into(), tool: tool(&[Asked { id, title: format!("Задача {id}") }]), reason: None }) };
        let answered = Item::Answered { approval: "archive-1".into(), decision: nova_brain::Decision::Allow };
        let rows = rows_of(vec![card(1), answered, card(2)], &[], 600.0);
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::Approval { .. })).count(), 2);
    }

    #[test]
    fn an_edits_approval_shows_the_diff() {
        let ask = Item::Agent { event: Event::Approval(Approval { id: "a1".into(), tool: long_edit(), reason: None }) };
        let started = Item::Agent { event: Event::ToolStarted { id: "e1".into(), tool: long_edit() } };
        let both = rows_of(vec![started, ask.clone()], &[], 600.0);
        assert!(both.iter().any(|r| matches!(r, Row::DiffHead { .. })), "the call's card names the file");
        assert!(!both.iter().any(|r| matches!(r, Row::DiffLine { .. } | Row::Fold { .. })), "its lines are in the approval card only");
        let rows = rows_of(vec![ask.clone()], &[], 600.0);
        let folded = rows.iter().find_map(|r| if let Row::Approval { diff: Some(d), lines, .. } = r { Some((d.hidden, lines[0].clone())) } else { None });
        assert_eq!(folded, Some((8, "Изменить /p/a.rs  +10 −10".into())));
        let open = rows_of(vec![ask], &["a1"], 600.0);
        assert!(open.iter().any(|r| matches!(r, Row::Approval { diff: Some(d), .. } if d.hidden == 0)), "«Показать всё» opens it in the card");
    }

    #[test]
    fn the_users_message_is_a_bubble_at_the_right_and_steps_fold() {
        let tool = |id: &str| Item::Agent { event: Event::ToolStarted { id: id.into(), tool: Tool::Command { command: "ls".into(), cwd: None } } };
        let rows = rows_of(vec![Item::user("Покажи файлы"), tool("a"), tool("b")], &[], 600.0);
        let Some(Row::Bubble { x, w, lines, .. }) = rows.iter().find(|r| matches!(r, Row::Bubble { .. })) else { panic!("a bubble") };
        assert_eq!(lines.len(), 1);
        assert!((x - rows::BUBBLE_X + w - 600.0).abs() < 0.01, "its right edge is the transcript's: {x} {w}");
        assert!(*w < 300.0, "as wide as its words: {w}");
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::Steps { .. })).count(), 1, "two calls, one line");
        assert!(!rows.iter().any(|r| matches!(r, Row::Tool { .. })), "folded: no cards");
        let open = rows_of(vec![Item::user("Покажи файлы"), tool("a"), tool("b")], &["steps:a"], 600.0);
        assert_eq!(open.iter().filter(|r| matches!(r, Row::Tool { .. })).count(), 2, "opened: both cards");
    }

    /// #726: a chat from the terminal showed its screen and rules in the user's bubble.
    #[test]
    fn a_request_from_the_terminal_shows_its_words_alone() {
        let sent = "сделай каталог dev\n\n[Терминал NovaOS]\nПапка: /home/u\nЭкран терминала (последние строки):\n```\n$ ls\n```\n\nТы — агент NovaOS…";
        let rows = rows_of(vec![Item::user(sent)], &[], 600.0);
        let Some(Row::Bubble { lines, .. }) = rows.iter().find(|r| matches!(r, Row::Bubble { .. })) else { panic!("a bubble") };
        let said: Vec<&str> = lines.iter().map(|(l, ..)| &**l).collect();
        assert_eq!(said, ["сделай каталог dev"]);
    }

    #[test]
    fn a_lone_step_running_is_named_by_the_live_line_only() {
        let theme = theme();
        let lay = |starting: bool, finished: bool| {
            let mut app = app("lone");
            let mut items = vec![Item::user("правь"), Item::Agent { event: Event::ToolStarted { id: "a".into(), tool: Tool::Command { command: "ls".into(), cwd: None } } }];
            if finished {
                items.push(Item::Agent { event: Event::ToolFinished { id: "a".into(), ok: true, output: String::new() } });
            }
            for (i, item) in items.into_iter().enumerate() {
                app.transcript.push(Entry { seq: i as u64 + 1, at: 0, item });
            }
            app.starting = starting;
            let (mut out, mut hits) = (Vec::new(), Vec::new());
            let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
            let mut rows = TranscriptRows::default();
            rows.update(&mut b, &app, 600.0, &mut Mono);
            rows.into_rows().iter().filter(|r| matches!(r, Row::Steps { .. } | Row::Work { .. })).count()
        };
        assert_eq!(lay(true, false), 0, "running, the live line says it");
        assert_eq!(lay(false, false), 1, "nothing works: the step's line stays");
        assert_eq!(lay(true, true), 1, "done: its line");
    }

    /// The name of a row's kind, for [`every_kind_of_entry_keeps_its_rows_and_heights`].
    fn kind(row: &Row) -> &'static str {
        match row {
            Row::Bubble { .. } => "bubble",
            Row::Md { .. } => "md",
            Row::Attached { .. } => "attached",
            Row::Shots { .. } => "shots",
            Row::ShotsMore { .. } => "shots-more",
            Row::Brought { .. } => "brought",
            Row::Reacted { .. } => "reacted",
            Row::Reactions { .. } => "reactions",
            Row::Plan { .. } => "plan",
            Row::Tool { .. } => "tool",
            Row::Steps { .. } => "steps",
            Row::Work { .. } => "work",
            Row::Failure { .. } => "failure",
            Row::DiffHead { .. } => "diff-head",
            Row::DiffLine { .. } => "diff-line",
            Row::Fold { .. } => "fold",
            Row::Output { .. } => "output",
            Row::Approval { .. } => "approval",
            Row::Question { .. } => "question",
            Row::Note { .. } => "note",
            Row::Subagent { .. } => "subagent",
            Row::SubStep { .. } => "sub-step",
            Row::SubSaid { .. } => "sub-said",
            Row::Thought { .. } => "thought",
            Row::Thinking { .. } => "thinking",
            Row::Back { .. } => "back",
            Row::Rewind { .. } => "rewind",
            Row::Guard { .. } => "guard",
            Row::UpdatesHead { .. } => "updates-head",
            Row::RunMark { .. } => "run-mark",
            Row::Update { .. } => "update",
            Row::Gap => "gap",
        }
    }

    /// A red note breaks its lines where body text would, though it is drawn
    /// smaller: the sandbox saw «Агент молчит 5 минут…» break a word later
    /// once the note was measured in its own style.
    #[test]
    fn a_note_breaks_as_body_text() {
        let theme = theme();
        let mut app = app("note-wrap");
        // 79 letters: 608 px as body text (14 px), 565 px as a note (13 px), 600 px wide.
        let words = ["слово"; 12].join(" ");
        app.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Error(words) } });
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
        let mut rows = TranscriptRows::default();
        rows.update(&mut b, &app, 600.0, &mut Mono);
        let notes: Vec<String> = rows.visible(f32::MIN, f32::MAX).filter_map(|(_, p)| match &p.row { Row::Note { text, .. } => Some(text.to_string()), _ => None }).collect();
        assert_eq!(notes.len(), 2, "{notes:?}");
    }

    /// Every kind of journal entry, laid out: each row's kind and height in
    /// order. Pins the layout as it is, so splitting how entries become rows
    /// moves no pixel.
    #[test]
    fn every_kind_of_entry_keeps_its_rows_and_heights() {
        let theme = theme();
        let agent = |event| Item::Agent { event };
        let command = |c: &str| Tool::Command { command: c.into(), cwd: None };
        let question = Tool::Other { name: nova_brain::QUESTION_TOOL.into(), input: serde_json::json!({"questions": [{"question": "Какой формат?", "options": [{"label": "PDF"}, {"label": "PNG"}]}]}) };
        let items = vec![
            Item::said_by(nova_brain::repeat::SOURCE, "[повтор · запуск 3 · каждый час]\nНайди баги."),
            Item::said_by(nova_brain::UPDATES, "[обновления задач]\nЗадача 2: план 3/5"),
            Item::User { relayed: false, aloud: None, delivery: None,
                text: "что тут?".into(), attachments: vec!["/s/1/files/shot.png".into(), "/s/1/files/notes.txt".into()], source: None, aside: None, reaction: None },
            agent(Event::Text { id: "t".into(), delta: "Смотрю.".into() }),
            agent(Event::ToolStarted { id: "c1".into(), tool: command("ls") }),
            agent(Event::ToolFinished { id: "c1".into(), ok: false, output: "a\nb\n\nc\nd".into() }),
            agent(Event::ToolStarted { id: "e1".into(), tool: long_edit() }),
            agent(Event::Approval(Approval { id: "a1".into(), tool: command("rm -rf /tmp/x"), reason: Some("чистка".into()) })),
            agent(Event::Approval(Approval { id: "q1".into(), tool: question, reason: None })),
            agent(Event::TurnFinished { ok: false, error: Some("rate limit".into()) }),
            agent(Event::Error("сеть пропала".into())),
            agent(Event::Exited { code: Some(1) }),
            agent(Event::TurnFinished { ok: true, error: None }),
            // A reaction on «Смотрю.» (entry 4): a line of its own, chips under the answer.
            Item::User { relayed: false, aloud: None, delivery: None,
                text: "👍 «Смотрю.»".into(), attachments: vec![], source: None, aside: None, reaction: Some(nova_brain::react::Reaction::new("👍", "Смотрю.", 4)) },
        ];
        let mut app = app("kinds");
        for (i, item) in items.into_iter().enumerate() {
            app.transcript.push(Entry { seq: i as u64 + 1, at: 0, item });
        }
        app.expanded = ["steps:c1".to_string()].into_iter().collect();
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        // The work whole: the rows of every kind, as they were before it folded.
        let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: crate::ui::read::Read { whole: true, ..Default::default() } };
        let mut rows = TranscriptRows::default();
        rows.update(&mut b, &app, 600.0, &mut Mono);
        let got: Vec<(&str, f32)> = rows.visible(f32::MIN, f32::MAX).map(|(_, p)| (kind(&p.row), p.h)).collect();
        let want: &[(&str, f32)] = &[
            ("gap", 0.0), ("run-mark", 24.0), ("gap", 10.0),
            ("gap", 10.0), ("updates-head", 22.0), ("update", 19.0), ("gap", 10.0),
            ("gap", 14.0), ("bubble", 41.0), ("gap", 4.0), ("shots", 233.0), ("attached", 24.0), ("gap", 10.0),
            ("md", 22.0), ("gap", 6.0), ("reactions", 30.0), ("gap", 6.0),
            ("gap", 4.0), ("steps", 34.0), ("gap", 4.0), ("tool", 34.0), ("output", 19.0), ("output", 19.0), ("output", 19.0), ("gap", 6.0),
            ("gap", 4.0), ("diff-head", 34.0),
            ("diff-line", 18.0), ("diff-line", 18.0), ("diff-line", 18.0), ("diff-line", 18.0), ("diff-line", 18.0), ("diff-line", 18.0),
            ("diff-line", 18.0), ("diff-line", 18.0), ("diff-line", 18.0), ("diff-line", 18.0), ("diff-line", 18.0), ("diff-line", 18.0),
            ("fold", 28.0), ("gap", 6.0),
            ("gap", 6.0), ("approval", 137.0), ("gap", 8.0),
            ("gap", 6.0), ("question", 169.0), ("gap", 8.0),
            ("note", 27.0), ("note", 21.0), ("note", 27.0), ("gap", 8.0),
            ("gap", 14.0), ("reacted", 32.0), ("gap", 10.0),
        ];
        assert_eq!(got, want);
    }
}
