// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One journal entry of the transcript as rows: the user's message (a
//! bubble on the right, its files and pictures under it, the turn's plan
//! under them), the agent's answer (rows of its Markdown, laid out by `md`
//! and kept per entry), its steps (folded into one line per run, `steps`)
//! and diffs, approval cards and notes — and what else of the journal those
//! rows depend on ([`Pass::stamp`]). Which rows each kind of entry
//! makes is [`fn@entry`]; a run of the agent's work folds to one line
//! before that (`work`).

mod entry;

pub(super) use entry::entry;

use super::super::{diff, md, B};
use super::{agents, guard, question};
use super::steps::{self, Place, Run};
use crate::select::{Join, LineKey};
use nova_app::Measure;
use nova_brain::{plan::turn_plans, work::{self, Subagent}, Approval, BrainApp, Entry, Event, FileDiff, Item, PlanItem, Rewound, Tool};
use nova_paint::TextStyle;
use nova_theme::Color;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// One laid-out row of the transcript. Rows of text carry their key and
/// what joins them to the text before, for the selection.
pub(super) enum Row {
    /// The user's message: a bubble at the right, `x` from the text's left
    /// to its lines, `w` wide; one row, so it is drawn whole or in part.
    Bubble { lines: Vec<(Arc<str>, LineKey, Join)>, style: TextStyle, x: f32, w: f32 },
    /// Row `i` of an agent's answer as laid out.
    Md { laid: Arc<md::Laid>, i: usize },
    /// A file given with the user's message: the service's copy.
    Attached { path: String },
    /// A row of a gallery's tiles, each `w` wide with a picture `h` high;
    /// `right`: against the right edge, under the user's message ([`super::shots`]).
    Shots { tiles: Vec<super::shots::Tile>, w: f32, h: f32, right: bool },
    /// «Ещё N снимков» under a folded gallery, or «Свернуть» under an open one.
    ShotsMore { key: String, hidden: usize, open: bool },
    /// A side question's answer brought back with it («Вернуть в чат»): the question.
    Brought { question: String },
    /// The user's turn that is a reaction: a compact line, not a bubble ([`crate::ui::react`]).
    Reacted { reaction: nova_brain::react::Reaction },
    /// The emoji put on the entry above it: chips.
    Reactions { emoji: Vec<String> },
    /// The turn's plan, at its top.
    Plan { items: Vec<PlanItem> },
    /// A tool call and how it ended (`None` while it runs).
    Tool { tool: Tool, done: Option<bool> },
    /// A run of the agent's steps as one line that opens to their cards.
    Steps { run: Run },
    /// A run of the agent's work, folded or open, as one line ([`super::work`]).
    Work { work: super::work::Work },
    /// What went wrong in a folded run, in words.
    Failure { text: String },
    /// A file an edit changes (its hunks follow as `DiffLine`s); `id` and
    /// `done`: the call and how it ended, on the first file's head.
    DiffHead { id: Option<String>, done: Option<bool>, file: FileDiff },
    DiffLine { kind: diff::Kind, text: String },
    /// The fold under a diff (`key`: the call or approval).
    Fold { key: String, hidden: usize, open: bool },
    /// A line of a tool call's output; `key`: the call and the line's number.
    Output { key: String, text: String },
    /// `diff`: an edit's lines, shown in the card.
    /// `seq`: its entry's, the card's own of the cards of its id (`nova_brain::answers`).
    Approval { approval: Approval, seq: u64, lines: Vec<String>, diff: Option<diff::Shown> },
    /// A question with options the agent asks, as its approval ([`question`]).
    Question { approval: Approval, seq: u64, laid: question::Laid },
    Note { text: Arc<str>, style: TextStyle, key: LineKey, join: Join },
    /// A subagent's line, open to its steps or not ([`agents`]).
    Subagent { sub: Subagent, open: bool },
    /// A step of an open subagent.
    SubStep { tool: Tool, done: Option<bool> },
    /// A line of what an open subagent said last, set in like its steps.
    SubSaid { text: Arc<str>, style: TextStyle, key: LineKey, join: Join },
    /// The agent's thought, folded or open to its words ([`super::thought`]).
    Thought { key: String, open: bool },
    /// A line of an open thought, set in by its rail.
    Thinking { text: Arc<str>, style: TextStyle, key: LineKey, join: Join },
    /// «Вернуть сюда» beside the bubble `above` high over it, `room` wide
    /// left of it: no height of its own.
    Back { checkpoint: String, above: f32, bubble_w: f32 },
    /// A rewind's question: which files go back ([`super::rewind`]); `note`: its
    /// lines of what it does not cover.
    Rewind { rewound: Rewound, note: Vec<String> },
    /// «Охрана»'s warning about the step before it ([`guard`]).
    Guard { finding: Box<nova_brain::guard::Finding>, laid: guard::Laid },
    /// The head of what the service told the dispatcher of its tasks, of a
    /// message another Claude session sent through Claude's app, or of the
    /// person's words their voice passed on.
    UpdatesHead { head: Head },
    /// A mark between hairlines, its glyph before it: a run of a task that
    /// repeats begins («Запуск 7 · 22:00»), another agent takes the chat
    /// over («Дальше — Codex · …»), the autopilot decided («Автопилот · …»).
    /// `lines`: `label` wrapped to stay inside the column ([`super::mark`]).
    RunMark { label: String, lines: Vec<String>, icon: nova_paint::Icon },
    /// A line of it.
    Update { text: Arc<str>, style: TextStyle, key: LineKey, join: Join },
    Gap,
}

pub(super) struct Placed {
    pub h: f32,
    pub row: Row,
}

/// Whose words a block of [`Row::UpdatesHead`] holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Head {
    /// The service's word to a dispatcher of its tasks.
    Tasks,
    /// Another Claude session's message through Claude's app.
    Peer,
    /// The person's words as their voice passed them on (`Item::User`'s `relayed`).
    Voice,
}

/// What every entry of one layout pass is laid out with: the styles and
/// the look of answers, and what of the whole journal an entry's rows show
/// (the turn's plan, the edits asked about, the tools' results).
pub(super) struct Pass<'a> {
    pub width: f32,
    pub text: TextStyle,
    user: TextStyle,
    code: TextStyle,
    danger: TextStyle,
    quiet: TextStyle,
    update: TextStyle,
    /// The words of a mark between hairlines ([`super::mark`]).
    pub mark: TextStyle,
    /// The gaps between messages, as a share of the usual («Плотность»).
    gap: f32,
    pub look: Look,
    /// The turns' plans by the entry each turn starts at, in order ([`turn_plans`]).
    plans: Vec<(usize, &'a [PlanItem])>,
    entries: &'a [Entry],
    /// Edits the agent asked about: their approval card shows the lines.
    asked: Vec<&'a Tool>,
    /// The cards recorded again later, by entry: a dispatcher's ask to
    /// archive that grew in its turn shows at its latest record only.
    regrown: std::collections::HashSet<usize>,
    /// How each tool call ended: ok and its output.
    results: HashMap<&'a str, (bool, &'a str)>,
    expanded: &'a std::collections::HashSet<String>,
    /// Which entries are steps, folded into runs.
    places: HashMap<usize, Place>,
    /// Which entries are the agent's work, folded into runs ([`super::work`]).
    pub folds: HashMap<usize, super::work::Fold>,
    /// The live line shows under the transcript (the agent works and asks
    /// nothing): it names a lone step running.
    working: bool,
    /// The subagents by their call, the checkpoint before each user
    /// message (by index), and whether files may go back now (the agent
    /// is not at work).
    subs: HashMap<String, Subagent>,
    checkpoints: HashMap<usize, String>,
    idle: bool,
    /// The emoji put on each entry, by its seq ([`nova_brain::react::reactions`]).
    reactions: HashMap<u64, Vec<String>>,
    /// The galleries of shots, by the entry each starts at ([`super::shots::groups`]).
    galleries: HashMap<usize, Vec<super::shots::Tile>>,
}

impl<'a> Pass<'a> {
    pub(super) fn of(b: &B, app: &'a BrainApp, width: f32) -> Self {
        let entries = &app.transcript;
        let asked = entries
            .iter()
            .filter_map(|e| match &e.item {
                Item::Agent { event: Event::Approval(a) } if matches!(a.tool, Tool::Edit { .. }) => Some(&a.tool),
                _ => None,
            })
            .collect();
        let results = entries
            .iter()
            .filter_map(|e| match &e.item {
                Item::Agent { event: Event::ToolFinished { id, ok, output } } => Some((id.as_str(), (*ok, output.as_str()))),
                _ => None,
            })
            .collect();
        let regrown = regrown(entries);
        let places = steps::places(entries, &results, &app.expanded);
        Self {
            width,
            text: b.read.style(b.ts(14.0, 400, b.text1())),
            user: b.read.style(b.ts(14.0, 500, b.text1())),
            code: b.mono(12.5, b.text1()),
            danger: note(b, b.theme.accent.danger),
            quiet: note(b, b.text2()),
            update: b.ts(12.5, 400, b.text2()),
            mark: super::mark::style(b),
            gap: b.read.gap,
            look: Look::of(b, app),
            plans: turn_plans(entries),
            entries,
            asked,
            regrown,
            results,
            expanded: &app.expanded,
            places,
            folds: super::work::folds(entries, &app.expanded, b.read.whole),
            working: (app.starting || app.working()) && app.pending.is_empty(),
            subs: work::subagents(entries),
            checkpoints: work::checkpoints(entries),
            idle: !app.starting && !app.working() && app.pending.is_empty(),
            reactions: nova_brain::react::reactions(entries),
            galleries: super::shots::groups(entries),
        }
    }

    /// The styles every row is laid out in, as one hash.
    pub(super) fn styles(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let c = |c: Color| c.to_rgba8();
        for st in [self.text, self.user, self.code, self.danger, self.quiet, self.update, self.mark] {
            (st.size.to_bits(), st.weight, st.mono, st.read, c(st.color)).hash(&mut h);
        }
        self.gap.to_bits().hash(&mut h);
        self.look.hash.hash(&mut h);
        h.finish()
    }

    /// The plan of the turn the user's message at entry `i` starts. A search, not a walk: every update a dispatcher
    /// hears is a user's entry, and a walk for each made a frame grow with the square of a long chat (#2093).
    pub(super) fn plan_at(&self, i: usize) -> Option<&'a [PlanItem]> {
        self.plans.binary_search_by_key(&i, |(at, _)| *at).ok().map(|k| self.plans[k].1)
    }

    fn rewind_waits(&self, i: usize, r: &Rewound) -> bool {
        work::rewind_waits(self.entries, i, r, self.expanded.contains(&work::dismissed(&r.checkpoint)))
    }

    /// Whether the card at entry `i` was recorded again later: it shows
    /// at the latest record only.
    fn superseded(&self, i: usize) -> bool {
        self.regrown.contains(&i)
    }

    fn done(&self, id: &str) -> Option<bool> {
        self.results.get(id).map(|(ok, _)| *ok)
    }

    /// What the rows of entry `i` depend on besides the entry itself:
    /// another stamp lays it out again. `laid`: an answer's layout, kept
    /// by the window while nothing it shows changed.
    pub(super) fn stamp(&self, i: usize, e: &Entry, after: bool, laid: Option<&Arc<md::Laid>>) -> u64 {
        let mut h = DefaultHasher::new();
        (e.seq, e.item.piece().map_or(0, |(_, _, t)| t.len()), after, self.reactions.get(&e.seq)).hash(&mut h);
        // A run of the work, and whether the live line names its one step running.
        if let Some(fold) = self.folds.get(&i) {
            (fold, self.working).hash(&mut h);
        }
        // Its gallery (shots that came later join it) and whether it is open.
        (self.galleries.get(&i), self.expanded.contains(&super::shots::key(e.seq))).hash(&mut h);
        if let Some(laid) = laid {
            (Arc::as_ptr(laid) as usize).hash(&mut h);
        }
        match &e.item {
            Item::User { .. } => {
                for item in self.plan_at(i).unwrap_or_default() {
                    (&item.text, std::mem::discriminant(&item.status)).hash(&mut h);
                }
                (self.checkpoints.get(&i), self.idle).hash(&mut h);
            }
            Item::Agent { event: Event::ToolStarted { id, tool } } if tool.subagent().is_some() => {
                if let Some(sub) = self.subs.get(id) {
                    (sub.state, sub.step_count(), &sub.said, sub.ended, self.expanded.contains(&agents::key(id))).hash(&mut h);
                    sub.steps.iter().for_each(|(_, _, done)| done.hash(&mut h));
                }
            }
            Item::Agent { event: Event::Rewound(r) } => (self.expanded.contains(&work::dismissed(&r.checkpoint)), self.rewind_waits(i, r)).hash(&mut h),
            Item::Agent { event: Event::ToolStarted { id, tool } } => {
                let result = self.results.get(id.as_str()).map(|(ok, out)| (*ok, out.len()));
                (result, self.expanded.contains(id), self.asked.contains(&tool)).hash(&mut h);
                match self.places.get(&i) {
                    Some(Place::Head(run)) => (run, run.running && self.working).hash(&mut h),
                    Some(Place::Member { open }) => open.hash(&mut h),
                    Some(Place::Hidden) => 1.hash(&mut h),
                    None => {}
                }
            }
            Item::Agent { event: Event::Approval(a) } => (self.expanded.contains(&a.id), self.superseded(i)).hash(&mut h),
            Item::Agent { event: Event::Thinking { .. } } => {
                let folded = matches!(self.places.get(&i), Some(Place::Member { open: false }));
                (self.expanded.contains(&super::thought::key(e.seq)), folded).hash(&mut h);
            }
            _ => {}
        }
        h.finish()
    }
}

/// A line of the user's bubble: as much taller than usual as its text
/// is larger («Размер текста», [`crate::ui::read`]).
pub(super) fn bubble_line(style: &TextStyle) -> f32 {
    crate::ui::g::LINE * style.size / nova_settings::assistant_look::SIZE_DEFAULT
}

/// The entries of asks to archive recorded again before their answer
/// (`nova-agentd`'s `hub/archive_ask`: one card for a turn's asks). An id
/// alone does not say it: ids repeat in a long journal
/// ([`nova_brain::answers`]), so a card answered meanwhile is another card.
fn regrown(entries: &[Entry]) -> std::collections::HashSet<usize> {
    let mut waiting: HashMap<&str, usize> = HashMap::new();
    let mut regrown = std::collections::HashSet::new();
    for (i, e) in entries.iter().enumerate() {
        match &e.item {
            Item::Agent { event: Event::Approval(a) } if nova_brain::archive_ask::is(&a.id) => {
                if let Some(before) = waiting.insert(a.id.as_str(), i) {
                    regrown.insert(before);
                }
            }
            Item::Answered { approval, .. } => {
                waiting.remove(approval.as_str());
            }
            _ => {}
        }
    }
    regrown
}

/// The padding of the user's bubble, across and down.
pub(super) const BUBBLE_X: f32 = 16.0;
pub(super) const BUBBLE_Y: f32 = 10.0;

/// The rows of the tasks' updates: the head, a line, how far lines are set in.
pub(super) const UPDATES_HEAD: f32 = 22.0;
const UPDATE_LINE: f32 = 19.0;
pub(super) const UPDATE_INDENT: f32 = 16.0;

/// «Запуск 7 · 22:00»: the run's number from its words, the event it was
/// by («Запуск 3 · PR #812 · 14:16»), its time (`at`, Unix ms) on the local
/// clock `offset_s` from UTC.
pub(super) fn run_label(text: &str, at: i64, offset_s: i64) -> String {
    let mut n = nova_brain::repeat::run_mark(text).unwrap_or_else(|| nova_brain::words::repeat::run("").trim_end().to_string());
    if let Some(event) = nova_brain::repeat::run_event(text) {
        n = format!("{n} · {event}");
    }
    if at <= 0 {
        return n;
    }
    let min = (at.div_euclid(1000) + offset_s).rem_euclid(86_400) / 60;
    format!("{n} · {}", nova_brain::repeat::clock(min as u16))
}

/// The lines of an update told to the dispatcher, its «[обновления задач]» mark left out.
pub(super) fn updates_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !(l.starts_with('[') && l.ends_with(']')))
}

/// The style of a note (an error, the agent stopping) in `color`.
fn note(b: &B, color: Color) -> TextStyle {
    b.ts(13.0, 500, color)
}

/// What answers are laid out for besides their text and width: the
/// styles, the toggled blocks, the scale, as one hash.
pub(super) struct Look {
    styles: md::Styles,
    pub hash: u64,
    scale: f32,
    cwd: String,
}

impl Look {
    fn of(b: &B, app: &BrainApp) -> Self {
        let styles = md::Styles::of(b);
        let scale = b.scale();
        let mut toggles: Vec<&String> = app.expanded.iter().filter(|k| k.starts_with("code:")).collect();
        toggles.sort();
        let mut h = DefaultHasher::new();
        (styles.key(), toggles, scale.to_bits()).hash(&mut h);
        let cwd = app.current_info().map_or(app.new_chat.cwd.clone(), |s| s.cwd.clone());
        Self { styles, hash: h.finish(), scale, cwd }
    }
}

/// The agent's answer `text` (entry `seq`) laid out `width` wide: kept in
/// the window's store when there is one.
pub(super) fn answer(b: &mut B, app: &BrainApp, look: &Look, seq: u64, text: &str, width: f32, m: &mut dyn Measure) -> Arc<md::Laid> {
    let env = md::Env { styles: look.styles, expanded: &app.expanded, cwd: &look.cwd, scale: look.scale };
    let at = (app.current.unwrap_or(0), seq);
    match b.rich.as_deref_mut() {
        Some(rich) => rich.laid(at, text, width, &env, look.hash, m),
        None => Arc::new(md::lay(&nova_brain::markdown::parse(text), at, width, &env, None, m)),
    }
}
