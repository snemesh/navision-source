// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which rows each kind of journal entry makes: one function per kind,
//! [`entry`] picks it. The heights of the gaps between them are named
//! here, the rows' own heights where they are drawn.

use crate::words::transcript as w;
use super::super::super::{diff, g, md, plan, wrap::{joined, Wraps}};
use super::super::cards::tool_text;
use super::super::steps::{self, Place};
use super::super::work::{self, Fold};
use super::super::{agents, guard, question, rewind, shots};
use super::{run_label, updates_lines, Head, Pass, Placed, Row, BUBBLE_X, BUBBLE_Y, UPDATES_HEAD, UPDATE_INDENT, UPDATE_LINE};
use crate::select::{Join, LineKey};
use nova_app::Measure;
use nova_brain::{attach, Approval, Entry, Event, FileDiff, Rewound, Tool};
use nova_paint::TextStyle;
use std::sync::Arc;

/// Above an entry that follows others: a run's mark, the service's
/// note, the user's message. The first entry of the transcript has none.
const ABOVE_RUN_MARK: f32 = 18.0;
const ABOVE_UPDATES: f32 = 10.0;
const ABOVE_USER: f32 = 14.0;
/// Under a block of the user's turn: a run's mark, the service's note,
/// the user's message with its files, the turn's plan.
const UNDER_BLOCK: f32 = 10.0;
/// Between the user's words and the files given with them.
const ABOVE_FILES: f32 = 4.0;
/// A file given with the message, as a row with its glyph and name.
const ATTACHED_ROW: f32 = 24.0;
/// Above a step's line (a tool, a diff, a subagent, a subagent's step)
/// and under the step with what it shows.
const ABOVE_STEP: f32 = 4.0;
const UNDER_STEP: f32 = 6.0;
/// Under an agent's answer.
const UNDER_ANSWER: f32 = 6.0;
/// Around a card: an approval, a question, a rewind, «Охрана»'s warning.
const ABOVE_CARD: f32 = 6.0;
const UNDER_CARD: f32 = 8.0;
/// Under the last line of a note, before what follows.
const UNDER_NOTE: f32 = 6.0;
/// Under a turn that ended well.
const UNDER_TURN: f32 = 8.0;
/// A card's text is set in by its padding on both sides (18 px each).
const CARD_INSET: f32 = 36.0;
/// The parts of an approval card around its lines (`cards::approval`):
/// the padding over the head, the head, the reason, the space over the
/// buttons, the buttons, the padding under them.
const APPROVAL_PAD: f32 = 16.0;
const APPROVAL_HEAD: f32 = 22.0;
const APPROVAL_REASON: f32 = 20.0;
const APPROVAL_ABOVE_BUTTONS: f32 = 12.0;
const APPROVAL_BUTTONS: f32 = 32.0;
/// The most lines of a plan handed over for approval the card shows;
/// of a command or another tool, the most lines of its words.
const PLAN_LINES: usize = 40;
const TOOL_LINES: usize = 4;
/// An MCP server's question, as many lines as a message Telegram takes
/// (4096 letters) needs at the narrowest window: the user agrees to what
/// they read, so it is not cut where a plan would be.
const ASKED_LINES: usize = 120;
/// The most lines of a step's output under its card.
const OUTPUT_LINES: usize = 3;
/// The most lines of what an open subagent said last, of a turn's
/// failure and of an error.
const SUB_SAID_LINES: usize = 6;
const FAILURE_LINES: usize = 6;
const ERROR_LINES: usize = 4;

/// Keys for the lines of one journal entry, in order.
struct Keys {
    seq: u64,
    n: u32,
}

impl Keys {
    fn new(seq: u64) -> Self {
        Self { seq, n: 0 }
    }
    fn next(&mut self) -> LineKey {
        self.n += 1;
        (self.seq, self.n - 1)
    }
}

/// The rows of one entry as they are made, and what makes them.
struct Out<'a, 'p> {
    p: &'a Pass<'p>,
    wraps: &'a mut Wraps,
    m: &'a mut dyn Measure,
    keys: Keys,
    rows: Vec<Placed>,
}

impl Out<'_, '_> {
    /// A gap between messages, as dense as «Плотность» says.
    fn gap(&mut self, h: f32) {
        self.rows.push(Placed { h: h * self.p.gap, row: Row::Gap });
    }

    fn push(&mut self, h: f32, row: Row) {
        self.rows.push(Placed { h, row });
    }

    fn wrap(&mut self, text: &str, width: f32, style: &TextStyle) -> Vec<String> {
        self.wraps.wrap(text, width, style, self.m)
    }

    /// `text` wrapped `width` wide as lines of text with their keys and
    /// joins, `most` of them at most.
    fn lines(&mut self, text: &str, width: f32, style: &TextStyle, most: usize) -> Vec<(Arc<str>, LineKey, Join)> {
        let wrapped = self.wrap(text, width, style);
        joined(text, wrapped, Join::Para).into_iter().take(most).map(|(l, join)| (Arc::<str>::from(l), self.keys.next(), join)).collect()
    }
}

/// The rows of a gallery of `tiles` that starts at entry `i` ([`shots`]);
/// `right`: under the user's message.
fn gallery(out: &mut Out, tiles: &[shots::Tile], i: usize, right: bool) {
    let p = out.p;
    let key = shots::key(p.entries[i].seq);
    for (h, row) in shots::rows(tiles, p.width, &key, p.expanded.contains(&key), right) {
        out.push(h, row);
    }
}

/// The rows of entry `i`, `e`. `after`: rows of earlier entries come
/// before it; `laid`: the answer it is, laid out ([`super::answer`]).
pub(in super::super) fn entry(p: &Pass, wraps: &mut Wraps, i: usize, e: &Entry, after: bool, laid: Option<Arc<md::Laid>>, m: &mut dyn Measure) -> Vec<Placed> {
    use nova_brain::Item;
    let mut out = Out { p, wraps, m, keys: Keys::new(e.seq), rows: Vec::new() };
    // A run of the agent's work: its line at its first entry, its rows only while it is open.
    match p.folds.get(&i) {
        // One step still running and nothing else: the live line names it (as `step` does a run of one).
        Some(Fold::Head(work)) if !work.open && work.only.is_some() && work.tally.running == 1 && p.working => return out.rows,
        Some(Fold::Head(work)) => {
            out.gap(ABOVE_STEP);
            out.push(work::LINE, Row::Work { work: work.clone() });
            if !work.open {
                if !work.tiles.is_empty() {
                    out.gap(ABOVE_STEP);
                    gallery(&mut out, &work.tiles, i, false);
                }
                out.gap(UNDER_STEP);
                return out.rows;
            }
        }
        Some(Fold::Member { open: false }) => return out.rows,
        _ => {}
    }
    match &e.item {
        // A run of a task that repeats: its mark, not the words it is told again.
        Item::User { text, source: Some(s), .. } if s == nova_brain::repeat::SOURCE => run_mark(&mut out, text, e.at, after),
        // The service went on after the limit: a mark, not its words to the agent.
        Item::User { source: Some(s), .. } if s == nova_brain::RESUMED => resumed_mark(&mut out, e.at, after),
        // A reaction on a fragment: a compact line, not the words the agent heard.
        Item::User { reaction: Some(r), .. } => reacted(&mut out, r, after),
        // Another Claude session's message through Claude's app: a note of its own.
        Item::User { text, source: Some(s), .. } if s == nova_brain::publish::PEER => updates(&mut out, i, text, Head::Peer, after),
        // The person's word as their voice passed it on: their own words are the talk's entry before it.
        Item::User { text, relayed: true, .. } => {
            updates(&mut out, i, text, Head::Voice, after);
            plan_of(&mut out, i);
        }
        // Told by the service, not said by the user: a compact note.
        Item::User { text, source: Some(_), .. } => updates(&mut out, i, text, Head::Tasks, after),
        Item::User { text, attachments, aside, .. } => user(&mut out, i, text, attachments, aside.as_ref(), after),
        // The quick voice's «сейчас гляну» was heard, not written: the answer follows.
        // The words that answered a card aloud show on the card.
        Item::Answered { .. } | Item::Voiced { .. } | Item::Quick { .. } | Item::Unheard { .. } => {}
        Item::Handoff { handed } => handoff_mark(&mut out, handed, after),
        // A talk with this chat's voice, where it was said: the person's words as theirs, the voice's answer as an answer.
        Item::Voice { text, answer: false } => user(&mut out, i, text, &[], None, after),
        Item::Voice { answer: true, .. } => {
            if let Some(laid) = laid {
                out.rows.extend(laid.rows.iter().enumerate().map(|(i, (h, _))| Placed { h: *h, row: Row::Md { laid: laid.clone(), i } }));
                out.gap(UNDER_ANSWER);
            }
        }
        // Said near the microphone to someone else: a quiet line, the agent never heard it (#1771).
        Item::Aside { text, .. } => {
            out.gap(if after { ABOVE_RUN_MARK } else { 0.0 });
            mark(&mut out, nova_brain::words::talk::aside(text.trim()), nova_paint::Icon::MicOff);
            out.gap(UNDER_BLOCK);
        }
        // The autopilot's record: who decided what in the user's name, a quiet line.
        Item::Autopilot { note } => {
            out.gap(if after { ABOVE_RUN_MARK } else { 0.0 });
            mark(&mut out, nova_brain::autopilot::line(note), nova_paint::Icon::Bolt);
            out.gap(UNDER_BLOCK);
        }
        Item::Guard { finding } => {
            let laid = guard::lay(finding, p.width, &p.update, out.wraps, out.m);
            out.gap(ABOVE_CARD);
            out.push(guard::height(&laid), Row::Guard { finding: Box::new(finding.clone()), laid });
            out.gap(UNDER_CARD);
        }
        Item::Agent { event: Event::Thinking { delta, .. } } => thought(&mut out, i, e.seq, delta),
        Item::Agent { event } => agent(&mut out, i, event, laid),
    }
    // The emoji put on it, under what it shows.
    if let Some(emoji) = p.reactions.get(&e.seq).filter(|_| !out.rows.is_empty()) {
        out.push(crate::ui::react::CHIPS_ROW, Row::Reactions { emoji: emoji.clone() });
        out.gap(UNDER_ANSWER);
    }
    out.rows
}

/// What the agent did: its answer, steps, cards and notes.
fn agent(out: &mut Out, i: usize, event: &Event, laid: Option<Arc<md::Laid>>) {
    let p = out.p;
    match event {
        Event::Text { .. } => {
            if let Some(laid) = laid {
                out.rows.extend(laid.rows.iter().enumerate().map(|(i, (h, _))| Placed { h: *h, row: Row::Md { laid: laid.clone(), i } }));
                out.gap(UNDER_ANSWER);
            }
        }
        Event::ToolStarted { id, tool: edit @ Tool::Edit { files, .. } } if !files.is_empty() => {
            out.gap(ABOVE_STEP);
            diff_rows(out, id, files, p.asked.contains(&edit));
            out.gap(UNDER_STEP);
        }
        Event::ToolStarted { id, tool } if tool.subagent().is_some() => subagent(out, id),
        Event::ToolStarted { id, tool } => step(out, i, id, tool),
        Event::Rewound(r) => rewound(out, i, r),
        // A check's shots: a gallery at the first of those in a row ([`shots::groups`]).
        Event::Shots { .. } => {
            if let Some(tiles) = p.galleries.get(&i) {
                out.gap(ABOVE_STEP);
                gallery(out, tiles, i, false);
                out.gap(UNDER_STEP);
            }
        }
        // Recorded again later (an ask to archive that grew): shown there.
        Event::Approval(_) if p.superseded(i) => {}
        Event::Approval(a) if !nova_brain::question::questions(&a.tool).is_empty() => {
            let laid = question::lay(&nova_brain::question::questions(&a.tool), p.width, &p.text, out.wraps, out.m);
            out.gap(ABOVE_CARD);
            out.push(question::height(&laid), Row::Question { approval: a.clone(), seq: out.keys.seq, laid });
            out.gap(UNDER_CARD);
        }
        Event::Approval(a) => approval(out, a),
        // The subscription's limit stopped it: said plainly and quietly, not
        // the CLI's English as an error — it goes on after the reset.
        Event::TurnFinished { ok: false, .. } if limited(p, i).is_some() => {
            let clock = super::super::super::sidebar::clock();
            let msg = nova_brain::resume::stopped(limited(p, i).flatten(), clock.now_ms, clock.offset_s);
            note(out, &msg, p.quiet, 1, UNDER_NOTE);
        }
        // The user's own stop: said quietly, not as a failure (#780).
        e @ Event::TurnFinished { .. } if e.is_stop() => note(out, w::turn_stopped_by_user(), p.quiet, 1, UNDER_NOTE),
        Event::TurnFinished { ok: false, error } => {
            // Wrapped as an error is: a long one (a server's answer) is read whole, not cut at the edge.
            let msg = w::turn_stopped(&error.as_deref().map(steps::human_error).unwrap_or_default());
            note(out, &msg, p.danger, FAILURE_LINES, UNDER_NOTE);
        }
        Event::TurnFinished { .. } => out.gap(UNDER_TURN),
        Event::Compacted => note(out, w::compacted(), p.quiet, 1, UNDER_NOTE),
        Event::Installed(i) => installed(out, i, p),
        Event::Error(err) => note(out, &w::error(&steps::human_error(err)), p.danger, ERROR_LINES, 0.0),
        // No progress is the live line's to say while it lasts (`live::state`), not an error row.
        Event::Stalled => {}
        // The service's word that an earlier error is over: quiet, not a failure (#1111).
        Event::Mended { text, .. } => note(out, text, p.quiet, 1, UNDER_NOTE),
        Event::Exited { code } if *code != Some(0) => {
            let key = out.keys.next();
            let text = w::agent_stopped().into();
            out.push(g::LINE + UNDER_NOTE, Row::Note { text, style: p.quiet, key, join: Join::Para });
        }
        _ => {}
    }
}

/// A package the agent put in place past «Настроить»: what, where, the
/// check's verdict and its worst findings, in red unless it is safe.
fn installed(out: &mut Out, i: &nova_brain::Installed, p: &Pass) {
    let kind = if i.kind == "plugin" { w::installed_plugin() } else { w::installed_skill() };
    let (verdict, style) = match i.verdict.as_str() {
        "safe" => (w::installed_safe(), p.quiet),
        "questions" => (w::installed_questions(), p.danger),
        _ => (w::installed_danger(), p.danger),
    };
    let mut text = w::installed(kind, &i.name, &nova_paths::xdg::tilde(&i.path), verdict);
    for f in &i.findings {
        text.push_str("\n· ");
        text.push_str(f);
    }
    note(out, &text, style, 1 + i.findings.len() * 2, UNDER_NOTE);
}

/// The limit that stopped the turn entry `i` ends, if one did: its reset
/// (unix s), `None` inside when not known.
fn limited(p: &Pass, i: usize) -> Option<Option<i64>> {
    p.entries[..i].iter().rev().take_while(|e| !matches!(e.item, nova_brain::Item::User { .. })).find_map(|e| match &e.item {
        nova_brain::Item::Agent { event: Event::Limited { resets_at } } => Some(*resets_at),
        _ => None,
    })
}

/// A note of the agent's turn in `style`, `most` lines at most; the last
/// is `under` taller, to stand off what follows.
fn note(out: &mut Out, text: &str, style: TextStyle, most: usize, under: f32) {
    // Measured as body text, drawn in `style`: the lines break where an
    // answer's would, whatever the note's colour and weight.
    let body = out.p.text;
    let lines = out.lines(text, out.p.width, &body, most);
    let n = lines.len();
    for (k, (text, key, join)) in lines.into_iter().enumerate() {
        let h = if k + 1 == n { g::LINE + under } else { g::LINE };
        out.push(h, Row::Note { text, style, key, join });
    }
}

/// A mark between hairlines saying `label`, wrapped to stay inside the
/// column: an autopilot's line quotes what it answered and runs long.
fn mark(out: &mut Out, label: String, icon: nova_paint::Icon) {
    let (style, room) = (out.p.mark, super::super::mark::room(out.p.width));
    let lines = if out.m.text_width(&label, &style) <= room { vec![label.clone()] } else { out.wrap(&label, room, &style) };
    out.push(super::super::mark::height(lines.len()), Row::RunMark { label, lines, icon });
}

/// A run of a task that repeats begins: its mark, «Запуск 7 · 22:00».
fn run_mark(out: &mut Out, text: &str, at: i64, after: bool) {
    out.gap(if after { ABOVE_RUN_MARK } else { 0.0 });
    let label = run_label(text, at, super::super::super::sidebar::clock().offset_s);
    mark(out, label, nova_paint::Icon::Restart);
    out.gap(UNDER_BLOCK);
}

/// Another agent takes the chat over (`docs/system-brain/switch-agent.md`):
/// its mark, «Дальше — Codex · из чата передано 14 из 30».
fn handoff_mark(out: &mut Out, handed: &nova_brain::handoff::Handed, after: bool) {
    out.gap(if after { ABOVE_RUN_MARK } else { 0.0 });
    let to = handed.to_name();
    use nova_brain::words::chat as said;
    let label = match (handed.lost, handed.kept >= handed.total) {
        _ if handed.compacted.is_some() => said::compacted(&to, handed.compacted.unwrap_or(0)),
        (false, true) => said::handed_all(&to),
        (false, false) => said::handed(&to, handed.kept, handed.total),
        (true, true) => said::lost_handed_all(&to),
        (true, false) => said::lost_handed(&to, handed.kept, handed.total),
    };
    mark(out, label, nova_paint::Icon::Spark);
    out.gap(UNDER_BLOCK);
}

/// The service went on after the subscription's limit: «Лимит сбросился, продолжаю · 15:01».
fn resumed_mark(out: &mut Out, at: i64, after: bool) {
    out.gap(if after { ABOVE_RUN_MARK } else { 0.0 });
    let said = nova_brain::words::chat::resumed();
    let offset = super::super::super::sidebar::clock().offset_s;
    let label = match at {
        ..=0 => said.to_string(),
        at => format!("{said} · {}", nova_brain::repeat::clock(((at.div_euclid(1000) + offset).rem_euclid(86_400) / 60) as u16)),
    };
    mark(out, label, nova_paint::Icon::Restart);
    out.gap(UNDER_BLOCK);
}

/// What the service told the dispatcher of its tasks (or, `peer`, what
/// another Claude session sent): a head and its lines.
fn updates(out: &mut Out, i: usize, text: &str, head: Head, after: bool) {
    let style = out.p.update;
    let width = out.p.width - UPDATE_INDENT;
    out.gap(if after { ABOVE_UPDATES } else { 0.0 });
    out.push(UPDATES_HEAD, Row::UpdatesHead { head });
    let mut join = Join::Para;
    // A subtask's latest shots, named by their paths: shown as pictures under the lines.
    let mut tiles = Vec::new();
    for line in updates_lines(text) {
        let (line, paths) = shots::pictures_in(line);
        let head = line.split(": ").next().unwrap_or("").to_string();
        tiles.extend(paths.into_iter().map(|path| shots::Tile { path, caption: head.clone() }));
        let wrapped = out.wrap(&line, width, &style);
        for (l, join) in joined(&line, wrapped, join) {
            let key = out.keys.next();
            out.push(UPDATE_LINE, Row::Update { text: l.into(), style, key, join });
        }
        join = Join::Break;
    }
    if !tiles.is_empty() {
        out.gap(ABOVE_FILES);
        gallery(out, &tiles, i, false);
    }
    out.gap(UNDER_BLOCK);
}

/// The user's turn that is a reaction: its line at the right.
fn reacted(out: &mut Out, r: &nova_brain::react::Reaction, after: bool) {
    if after {
        out.gap(ABOVE_USER);
    }
    out.push(crate::ui::react::REACTED_ROW, Row::Reacted { reaction: r.clone() });
    out.gap(UNDER_BLOCK);
}

/// The user's message: a bubble at the right, «Вернуть сюда» beside it
/// while the agent rests, the files given with it, the turn's plan.
fn user(out: &mut Out, i: usize, text: &str, attachments: &[String], aside: Option<&nova_brain::aside::Carried>, after: bool) {
    let p = out.p;
    if after {
        out.gap(ABOVE_USER);
    }
    // As wide as its words, at most 85 % of the column (the mockup's `.user`).
    let room = p.width * 0.85 - 2.0 * BUBBLE_X;
    let (mut lines, mut join) = (Vec::new(), Join::Para);
    // The user's words, not what a tool sent with them (the terminal's screen: #726).
    for line in nova_brain::said::words(text).lines() {
        let wrapped = out.wrap(line, room, &p.user);
        for (l, join) in joined(line, wrapped, join) {
            lines.push((Arc::<str>::from(l), out.keys.next(), join));
        }
        join = Join::Break;
    }
    let w = lines.iter().map(|(l, ..)| out.m.text_width(l, &p.user)).fold(0.0, f32::max).min(room) + 2.0 * BUBBLE_X;
    let h = lines.len().max(1) as f32 * super::bubble_line(&p.user) + 2.0 * BUBBLE_Y;
    out.push(h, Row::Bubble { lines, style: p.user, x: p.width - w + BUBBLE_X, w });
    // Going back to before this message, while the agent rests.
    if let Some(checkpoint) = p.checkpoints.get(&i).filter(|_| p.idle) {
        out.push(0.0, Row::Back { checkpoint: checkpoint.clone(), above: h, bubble_w: w });
    }
    if !attachments.is_empty() || aside.is_some() {
        out.gap(ABOVE_FILES);
    }
    if let Some(a) = aside {
        out.push(ATTACHED_ROW, Row::Brought { question: a.question.clone() });
    }
    let picture = |p: &&String| attach::Kind::of(std::path::Path::new(p.as_str())) == attach::Kind::Image;
    let tiles: Vec<shots::Tile> = attachments.iter().filter(picture).map(|p| shots::Tile { path: p.clone(), caption: String::new() }).collect();
    gallery(out, &tiles, i, true);
    for path in attachments.iter().filter(|p| !picture(p)) {
        out.push(ATTACHED_ROW, Row::Attached { path: path.clone() });
    }
    out.gap(UNDER_BLOCK);
    plan_of(out, i);
}

/// The plan of the turn entry `i` began, under it.
fn plan_of(out: &mut Out, i: usize) {
    if let Some(items) = out.p.plan_at(i) {
        out.push(plan::height(items), Row::Plan { items: items.to_vec() });
        out.gap(UNDER_BLOCK);
    }
}

/// A subagent's line, and when it is open its steps and what it said last.
/// The agent's thought of entry `seq` (`i`), unless it is empty or folded
/// into a run of steps.
fn thought(out: &mut Out, i: usize, seq: u64, text: &str) {
    let p = out.p;
    if text.trim().is_empty() || matches!(p.places.get(&i), Some(Place::Member { open: false })) {
        return;
    }
    let key = super::super::thought::key(seq);
    let open = p.expanded.contains(&key);
    out.gap(ABOVE_STEP);
    out.push(g::TOOL - 6.0, Row::Thought { key, open });
    if open {
        let style = p.update;
        for (text, key, join) in out.lines(text.trim(), p.width - super::super::agents::INDENT, &style, super::super::thought::LINES) {
            out.push(g::LINE, Row::Thinking { text, style, key, join });
        }
    }
    out.gap(UNDER_STEP);
}

fn subagent(out: &mut Out, id: &str) {
    let p = out.p;
    let Some(sub) = p.subs.get(id) else { return };
    let open = p.expanded.contains(&agents::key(id));
    out.gap(ABOVE_STEP);
    out.push(g::TOOL, Row::Subagent { sub: sub.clone(), open });
    if open {
        for (_, tool, done) in sub.steps.iter().filter(|(_, t, _)| !agents::hidden(t)) {
            out.gap(ABOVE_STEP);
            out.push(g::TOOL, Row::SubStep { tool: tool.clone(), done: *done });
        }
        let said = sub.said.trim();
        if !said.is_empty() {
            out.gap(ABOVE_STEP);
            let style = p.update;
            for (text, key, join) in out.lines(said, p.width - agents::INDENT, &style, SUB_SAID_LINES) {
                out.push(g::LINE, Row::SubSaid { text, style, key, join });
            }
        }
    }
    out.gap(UNDER_STEP);
}

/// A step of the agent: the line of its run (folded or not), then, when
/// open, its card and the first lines of its output.
fn step(out: &mut Out, i: usize, id: &str, tool: &Tool) {
    let p = out.p;
    let open = match p.places.get(&i) {
        // One step still running: the live line under the
        // transcript names it, a line of its own would say it twice.
        Some(Place::Head(run)) if run.running && run.steps == 1 && !run.open && p.working => return,
        Some(Place::Head(run)) => {
            out.gap(ABOVE_STEP);
            out.push(g::TOOL, Row::Steps { run: run.clone() });
            match &run.failure {
                Some(text) if !run.open => out.push(g::CODE_LINE + 4.0, Row::Failure { text: text.clone() }),
                _ => {}
            }
            // The pictures it read, whole: the files' names under them.
            let name = |p: &String| std::path::Path::new(p).file_name().map_or(p.clone(), |n| n.to_string_lossy().into_owned());
            let named = |p: &String| shots::Tile { path: p.clone(), caption: name(p) };
            let tiles: Vec<shots::Tile> = run.pictures.iter().map(named).collect();
            if !tiles.is_empty() {
                out.gap(ABOVE_STEP);
                gallery(out, &tiles, i, false);
            }
            run.open
        }
        Some(Place::Member { open }) => *open,
        Some(Place::Hidden) => false,
        None => true,
    };
    if !open {
        if !out.rows.is_empty() {
            out.gap(UNDER_STEP);
        }
        return;
    }
    out.gap(ABOVE_STEP);
    out.push(g::TOOL, Row::Tool { tool: tool.clone(), done: p.done(id) });
    if let Some((_, output)) = p.results.get(id) {
        for (n, l) in output.lines().filter(|l| !l.trim().is_empty()).take(OUTPUT_LINES).enumerate() {
            out.push(g::CODE_LINE, Row::Output { key: format!("{id}:{n}"), text: l.to_string() });
        }
    }
    out.gap(UNDER_STEP);
}

/// A rewind: its question while it waits, else a note of how it went.
fn rewound(out: &mut Out, i: usize, r: &Rewound) {
    let p = out.p;
    if p.rewind_waits(i, r) {
        let note: Vec<String> = match r.note.as_deref() {
            Some(n) => out.wrap(n, p.width - CARD_INSET, &p.update),
            None => Vec::new(),
        };
        out.gap(ABOVE_CARD);
        out.push(rewind::height(r, note.len()), Row::Rewind { rewound: r.clone(), note });
        out.gap(UNDER_CARD);
    } else if let Some((text, bad)) = rewind::outcome(r).filter(|_| !(r.dry && r.error.is_none() && !r.files.is_empty())) {
        let style = if bad { p.danger } else { p.quiet };
        let key = out.keys.next();
        out.push(g::LINE + UNDER_NOTE, Row::Note { text: text.into(), style, key, join: Join::Para });
    }
}

/// An approval card: what is asked (a plan whole, as text; a tool's
/// words, a few lines), an edit's diff folded in it, the reason.
fn approval(out: &mut Out, a: &Approval) {
    let p = out.p;
    let asked = nova_brain::elicit::read(&a.tool);
    let (what, style, most) = match (a.tool.plan(), asked) {
        // Its Markdown headings read as plain lines.
        (Some(plan), _) => (plan.lines().map(|l| l.trim_start_matches('#').trim_start()).collect::<Vec<_>>().join("\n"), p.text, PLAN_LINES),
        // A server's question is read whole: the text it would send is in it.
        (_, Some(asked)) => (asked.message.to_string(), p.text, ASKED_LINES),
        _ => (tool_text(&a.tool), p.code, TOOL_LINES),
    };
    let mut lines: Vec<String> = Vec::new();
    for l in what.lines() {
        lines.extend(out.wrap(l, p.width - CARD_INSET, &style));
    }
    if lines.len() > most {
        lines.truncate(most);
        if let Some(l) = lines.last_mut() {
            l.push('…');
        }
    }
    // An edit shows what it changes, folded like a diff card.
    let diff = match &a.tool {
        Tool::Edit { files, .. } if !files.is_empty() => Some(diff::shown(files, p.expanded.contains(&a.id))),
        _ => None,
    };
    let diff_h = diff.as_ref().map_or(0.0, diff::card_height);
    let reason_h = if a.reason.is_some() { APPROVAL_REASON } else { 0.0 };
    let h = APPROVAL_PAD + APPROVAL_HEAD + lines.len() as f32 * g::CODE_LINE + diff_h + reason_h + APPROVAL_ABOVE_BUTTONS + APPROVAL_BUTTONS + APPROVAL_PAD;
    out.gap(ABOVE_CARD);
    out.push(h, Row::Approval { approval: a.clone(), seq: out.keys.seq, lines, diff });
    out.gap(UNDER_CARD);
}

/// The rows of an edit's diff card: per file its head and lines, then the
/// fold when there is one; `heads`: the heads alone (the edit's approval
/// card shows its lines: they are not shown twice).
fn diff_rows(out: &mut Out, id: &str, files: &[FileDiff], heads: bool) {
    let p = out.p;
    let open = p.expanded.contains(id);
    let mut shown = diff::shown(files, open);
    if heads {
        shown.parts.retain(|p| matches!(p, diff::Part::File(_)));
        shown.foldable = false;
    }
    for part in shown.parts {
        match part {
            diff::Part::File(k) => {
                let f = &files[k];
                if k > 0 {
                    out.gap(ABOVE_STEP);
                }
                let file = FileDiff { path: f.path.clone(), kind: f.kind, hunks: String::new(), added: f.added, removed: f.removed, cut: f.cut };
                out.push(diff::HEAD, Row::DiffHead { id: (k == 0).then(|| id.to_string()), done: p.done(id), file });
            }
            diff::Part::Line(kind, text) => out.push(diff::LINE, Row::DiffLine { kind, text }),
        }
    }
    if shown.foldable {
        out.push(diff::MORE, Row::Fold { key: id.to_string(), hidden: shown.hidden, open });
    }
}
