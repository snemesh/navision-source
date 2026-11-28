// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session at a glance, read off its journal: its plan, the agent's
//! latest answer, the approvals that wait and how its latest turn ended.
//! The dispatcher's tools ask for it (`task_status`, `tasks`) and the
//! service builds its task updates from it, so a voice can tell how the
//! work goes without reading the whole conversation.

use crate::words::brief as w;
use crate::{
    wire::{Entry, Item, SessionInfo, State},
    Event, PlanItem, PlanStatus, Progress, Tool,
};
use serde::{Deserialize, Serialize};

/// The latest answer is kept up to this many characters.
pub const BRIEF_TEXT: usize = 1500;
/// The latest answer as a task asks it of its subtask, or a dispatcher of
/// its task (its result: a review's every remark, a research report), up
/// to this many characters. Seen in a sandbox 2026-11-06: cut at
/// [`BRIEF_TEXT`], a review's list lost its end, and the parent spent a
/// turn asking the rest; live 2026-11-13 a dispatcher's research task
/// (323) was told to the user up to its fourth section.
pub const ANSWER_TEXT: usize = 20_000;
/// Approvals' and events' lines are kept up to this many characters.
const LINE: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Brief {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    pub state: State,
    /// The agent's latest plan, whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<PlanItem>,
    /// The agent's answer in its latest turn (its last message), cut to
    /// [`BRIEF_TEXT`] characters; empty before it says anything.
    #[serde(default)]
    pub text: String,
    /// [`Brief::text`] is the head of a longer answer: the reader says so
    /// rather than pass the head on as all there is (`false` from an older
    /// service).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text_cut: bool,
    /// The answers of its turns before the latest since the last message,
    /// joined: turns its CLI started by itself (a background subagent or
    /// command ended), each of which replaced the one before as [`Brief::text`].
    /// The work's result may be here: a report, then «the subagent is done»
    /// (subtask 335, 2026-11-13). Cut as [`Brief::text`] is, its silences left out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub earlier: String,
    /// Approvals waiting for an answer, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<Waiting>,
    /// Why the latest turn went wrong, if it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The user stopped the latest turn: it is not done, and not failed
    /// either (#841).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// The latest turn runs without progress: the service's watch found
    /// its agent silent with no command under it ([`Event::Stalled`]), and
    /// nothing of the agent's work came since. Not an error: why is not
    /// known. `false` from an older service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stalled: bool,
    /// The latest notable thing that happened, as a line («▸ $ cargo test»).
    #[serde(default)]
    pub last: String,
    /// Its message waits for its LLM profile's server, busy with other
    /// tasks (`Runner::slots`); it starts when one of them finishes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
    /// The subscription's limit stopped it, and it goes on by itself then
    /// (unix ms, [`crate::wire::SessionInfo::resume_at`]): not a failure
    /// to start over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_at: Option<i64>,
    /// Its turn ended asking the person in words ([`SessionInfo::asks`]):
    /// the question. `None`: it asks nothing (and from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    /// Its entry in its dispatcher's ledger ([`SessionInfo::goal`]): what
    /// the work is for, and what shows it reached. `None`: none written
    /// (and from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<crate::ledger::Goal>,
    /// The pictures its tools gave back in its latest turn
    /// ([`Event::Shots`]): the latest [`BRIEF_SHOTS`] of them by path, and
    /// how many there were. Empty from an older service.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shot_count: usize,
}

/// How many of a turn's shots a brief names: what a parent's line shows.
pub const BRIEF_SHOTS: usize = 3;

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// An approval that waits: its id (to answer it) and what it would do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub id: String,
    /// What it would do, as a line cut to [`LINE`]: a card's, a banner's,
    /// an update's. A question's whole words are [`Waiting::asked`].
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// A question's ([`crate::QUESTION_TOOL`]) questions whole, each with
    /// its options and what they mean, for whoever must put it to the user
    /// (a dispatcher, a task asking for its subtask): cut to 200 characters
    /// in [`Waiting::what`], task 312's question lost its options and the
    /// dispatcher could not ask it (2026-11-13). Empty for any other approval.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asked: String,
    /// The approval whole, as its chat's card shows it: the user's window
    /// draws the card of a dispatcher's task in the dispatcher's chat from
    /// it, and answers it there (#1782). Only the user's door is given it:
    /// an agent reads [`Waiting::what`] and [`Waiting::asked`]. `None`
    /// from an older service, or when its card is not in memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Tool>,
}

impl Waiting {
    /// An approval that is no question.
    pub fn new(id: &str, what: &str, reason: Option<String>) -> Self {
        Self { id: id.into(), what: what.into(), reason, asked: String::new(), tool: None }
    }
}

impl Brief {
    /// Session `info`'s brief from its journal `entries` (what of them is
    /// in memory: the latest turn at least) and the ids of its `pending`
    /// approvals.
    pub fn of(info: &SessionInfo, entries: &[Entry], pending: &[String]) -> Brief {
        Self::with_answer(info, entries, pending, BRIEF_TEXT)
    }

    /// The same, the latest answer kept up to `answer` characters.
    pub fn with_answer(info: &SessionInfo, entries: &[Entry], pending: &[String], answer_cut: usize) -> Brief {
        // The latest turn starts with the latest message (the user's or the service's).
        let turn = entries.iter().rposition(|e| matches!(e.item, Item::User { .. })).unwrap_or(0);
        let mut brief = Brief {
            id: info.id,
            title: info.title.clone(),
            state: info.state,
            plan: Vec::new(),
            text: String::new(),
            text_cut: false,
            earlier: String::new(),
            pending: Vec::new(),
            error: None,
            stopped: false,
            stalled: false,
            last: String::new(),
            queued: false,
            resume_at: info.resume_at,
            asks: info.asks.clone(),
            goal: info.goal.clone(),
            shots: Vec::new(),
            shot_count: 0,
        };
        for entry in entries {
            if let Item::Agent { event: Event::Plan { items } } = &entry.item {
                brief.plan = items.clone();
            }
        }
        // The latest answer: text entries in a row (a CLI may split one
        // answer into several, seen live 2026-10-28 as an answer quoted from
        // mid-word) are one answer. Only the agent's own step ends it
        // ([`ends_answer`]): a background subagent's steps, written between
        // the pieces as they stream, left a dispatcher the answer's last
        // piece, a link's tail (task 322, 2026-11-13). A piece of the same
        // message goes on with it whatever came between.
        let mut answer = String::new();
        let mut in_answer = false;
        let mut message: Option<&str> = None;
        // Each finished turn's answer, and whether the turn under way said any.
        let (mut finished, mut said): (Vec<String>, bool) = (Vec::new(), false);
        // The latest error's text, whole: what an [`Event::Mended`] names.
        let mut error: Option<&str> = None;
        for entry in &entries[turn..] {
            match &entry.item {
                Item::Agent { event: Event::Stalled } => brief.stalled = true,
                Item::Agent { event } if event.moves() => brief.stalled = false,
                _ => {}
            }
            if let Item::Agent { event: Event::Shots { shots, .. } } = &entry.item {
                brief.shot_count += shots.len();
                brief.shots.extend(shots.iter().filter(|s| !s.path.is_empty()).map(|s| s.path.clone()));
                let over = brief.shots.len().saturating_sub(BRIEF_SHOTS);
                brief.shots.drain(..over);
            }
            match &entry.item {
                Item::Agent { event: Event::Text { id, delta } } => {
                    if !in_answer && message != Some(id.as_str()) {
                        answer.clear();
                    }
                    (in_answer, message, said) = (true, Some(id.as_str()), true);
                    answer.push_str(delta);
                    if !answer.trim().is_empty() {
                        brief.text = cut(answer.trim(), answer_cut);
                        brief.text_cut = answer.trim().chars().nth(answer_cut).is_some();
                    }
                    continue;
                }
                item if ends_answer(item) => in_answer = false,
                _ => {}
            }
            // Any other end of the turn says its own: a later mending is not about it.
            let mended = match &entry.item {
                Item::Agent { event: Event::Mended { mends, .. } } => error.take().filter(|e| *e == mends.as_str()).is_some(),
                Item::Agent { event: Event::Error(_) } => false,
                Item::Agent { event: Event::TurnFinished { .. } } => {
                    error = None;
                    if std::mem::take(&mut said) && !answer.trim().is_empty() {
                        finished.push(answer.trim().to_string());
                    }
                    false
                }
                _ => false,
            };
            match &entry.item {
                Item::Agent { event } if event.is_stop() => (brief.error, brief.stopped) = (None, true),
                Item::Agent { event: Event::TurnFinished { ok: true, .. } } => (brief.error, brief.stopped) = (None, false),
                Item::Agent { event: Event::TurnFinished { ok: false, error } } => {
                    (brief.error, brief.stopped) = (Some(cut(error.as_deref().unwrap_or(w::turn_cut()), LINE)), false)
                }
                Item::Agent { event: Event::Error(text) } => {
                    (brief.error, brief.stopped) = (Some(cut(text, LINE)), false);
                    error = Some(text);
                }
                _ if mended => brief.error = None,
                _ => {}
            }
        }
        // A stall is of a turn that runs: one ended without a word of it (the service restarted) is no stall.
        brief.stalled &= info.state == State::Working;
        // The latest answer is a finished turn's when the turn under way said nothing yet.
        if !said {
            finished.pop();
        }
        let earlier: Vec<&str> = finished.iter().map(String::as_str).filter(|a| !crate::wire::is_silent(a)).collect();
        brief.earlier = cut(&earlier.join("\n\n"), answer_cut);
        for id in pending {
            let asked = entries.iter().rev().find_map(|e| match &e.item {
                Item::Agent { event: Event::Approval(a) } if a.id == *id => Some(a),
                _ => None,
            });
            let (what, reason) = asked.map_or((String::from("?"), None), |a| (cut(&a.tool.summary(), LINE), a.reason.as_deref().map(|r| cut(r, LINE))));
            // Bounded only as an answer is: a question an agent wrote is never that long.
            let tool = asked.map(|a| a.tool.clone());
            let asked = asked.map(|a| cut(&crate::question::told(&crate::question::questions(&a.tool)), ANSWER_TEXT)).unwrap_or_default();
            brief.pending.push(Waiting { id: id.clone(), what, reason, asked, tool });
        }
        brief.last = entries.iter().rev().find_map(notable).unwrap_or_default();
        brief
    }

    /// How far the plan has got; `None` without a plan.
    pub fn progress(&self) -> Option<Progress> {
        (!self.plan.is_empty()).then(|| Progress::of(&self.plan))
    }

    /// The step under way, if the plan has one.
    pub fn step(&self) -> Option<&str> {
        self.plan.iter().find(|i| i.status == PlanStatus::InProgress).map(|i| i.text.as_str())
    }
}

/// Whether `item` is a step of the agent's own that ends its answer: a
/// piece of text after it is a new answer. What runs beside the answer —
/// thinking, a background subagent's or job's steps, the subscription's
/// and the context's numbers, the service's notes — leaves it whole.
/// The match names every event, so a new one is decided here.
fn ends_answer(item: &Item) -> bool {
    let Item::Agent { event } = item else { return false };
    match event {
        Event::ToolStarted { .. }
        | Event::ToolOutput { .. }
        | Event::ToolFinished { .. }
        | Event::Approval(_)
        | Event::Plan { .. }
        | Event::TurnStarted
        | Event::TurnFinished { .. }
        | Event::Error(_)
        | Event::Exited { .. }
        | Event::Started { .. }
        | Event::Rewound(_)
        | Event::Compacted
        | Event::Limited { .. }
        | Event::Lost { .. }
        | Event::Shots { .. } => true,
        Event::Text { .. }
        | Event::Thinking { .. }
        | Event::Sub { .. }
        | Event::Job(_)
        | Event::Limits(_)
        | Event::Context(_)
        | Event::Checkpoint { .. }
        | Event::Mode { .. }
        | Event::Mcp { .. }
        | Event::Mended { .. }
        | Event::Commands { .. }
        | Event::McpDone { .. }
        | Event::Installed(_)
        | Event::Published(_)
        | Event::RemoteDown(_)
        | Event::Bridged { .. }
        | Event::Withdrawn { .. }
        | Event::Dropped { .. }
        | Event::Instructed(_)
        | Event::Stalled => false,
    }
}

/// An entry as a line of [`Brief::last`]; `None` for what is not worth a line.
fn notable(entry: &Entry) -> Option<String> {
    let line = match &entry.item {
        Item::User { text, source: None, .. } => w::message(first_line(text)),
        Item::User { .. } | Item::Answered { .. } | Item::Handoff { .. } | Item::Quick { .. } | Item::Unheard { .. }
        | Item::Autopilot { .. }
        | Item::Aside { .. }
        | Item::Voice { .. }
        | Item::Voiced { .. } => return None,
        // «Охрана»'s word: the dispatcher asking how the task goes hears it.
        Item::Guard { finding } if finding.severity != crate::guard::Severity::Note => w::guard(&finding.title),
        Item::Guard { .. } => return None,
        Item::Agent { event } => match event {
            Event::ToolStarted { tool, .. } => format!("▸ {}", tool.summary()),
            Event::Approval(a) => w::waits(&a.tool.summary()),
            Event::TurnFinished { ok: true, .. } => w::turn_done().into(),
            e if e.is_stop() => w::turn_stopped().into(),
            Event::TurnFinished { ok: false, error } => w::turn_cut_by(error.as_deref().unwrap_or("")),
            Event::Plan { items } => {
                let p = Progress::of(items);
                w::plan(p.done, p.total)
            }
            Event::Text { delta, .. } if !delta.trim().is_empty() => w::answer(first_line(delta)),
            Event::Error(text) => w::error(text),
            Event::Mended { text, .. } => text.clone(),
            _ => return None,
        },
    };
    Some(cut(&line, LINE))
}

fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

/// `text` cut to `max` characters, with «…» when it was longer. The cut
/// falls between words when a space is in the last third: a word cut in
/// two («…проверю по…») reads as a different word (seen live 2026-10-29).
pub fn cut(text: &str, max: usize) -> String {
    let Some((at, next)) = text.char_indices().nth(max) else { return text.to_string() };
    let head = &text[..at];
    let head = match head.rfind(char::is_whitespace) {
        Some(space) if !next.is_whitespace() && head[..space].chars().count() >= max - max / 3 => &head[..space],
        _ => head,
    };
    format!("{}…", head.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Approval, Tool};

    fn info(state: State) -> SessionInfo {
        serde_json::from_value(serde_json::json!({ "id": 7, "provider": "claude", "cwd": "/p", "title": "тесты NovaOS", "state": state })).unwrap()
    }

    fn entries(items: Vec<Item>) -> Vec<Entry> {
        items.into_iter().enumerate().map(|(i, item)| Entry { seq: i as u64 + 1, at: 0, item }).collect()
    }

    fn agent(event: Event) -> Item {
        Item::Agent { event }
    }

    fn step(text: &str, status: PlanStatus) -> PlanItem {
        PlanItem { text: text.into(), status }
    }

    #[test]
    fn the_latest_turn_plan_answer_and_waiting_approvals() {
        let ask = Approval { id: "a1".into(), tool: Tool::Command { command: "sudo apt install ripgrep".into(), cwd: None }, reason: Some("root".into()) };
        let journal = entries(vec![
            Item::user("прогони тесты"),
            agent(Event::Text { id: "t1".into(), delta: "Старый ответ".into() }),
            agent(Event::Plan { items: vec![step("собрать", PlanStatus::Done), step("тесты", PlanStatus::InProgress), step("отчёт", PlanStatus::Pending)] }),
            agent(Event::TurnFinished { ok: false, error: Some("boom".into()) }),
            Item::user("ещё раз"),
            agent(Event::Text { id: "t2".into(), delta: "Запускаю тесты.".into() }),
            agent(Event::Approval(ask)),
        ]);
        let b = Brief::of(&info(State::Waiting), &journal, &["a1".to_string()]);
        assert_eq!((b.id, b.title.as_str(), b.state), (7, "тесты NovaOS", State::Waiting));
        assert_eq!(b.text, "Запускаю тесты.", "the latest turn's answer");
        assert_eq!(b.error, None, "the earlier turn's error is history");
        assert_eq!(b.progress(), Some(Progress { done: 1, total: 3 }));
        assert_eq!(b.step(), Some("тесты"));
        let tool = Some(Tool::Command { command: "sudo apt install ripgrep".into(), cwd: None });
        assert_eq!(b.pending, [Waiting { id: "a1".into(), what: "$ sudo apt install ripgrep".into(), reason: Some("root".into()), asked: String::new(), tool }]);
        assert_eq!(b.last, "ждёт разрешения: $ sudo apt install ripgrep");
    }

    /// Task 541, 2026-11-18: the answer was written whole, then nothing came
    /// and the service's watch spoke up. The brief says «no progress», not
    /// an error the turn failed with, and keeps the answer whole; the
    /// agent's next step takes it back. The serialized event is the typed
    /// one an older window skips, not words to compare.
    #[test]
    fn a_stall_is_no_progress_until_the_agent_moves_again() {
        let text = |d: &str| agent(Event::Text { id: "m".into(), delta: d.into() });
        let mut items = vec![Item::user("сверь"), text("Требования "), text("переданы."), agent(Event::Stalled)];
        let b = Brief::of(&info(State::Working), &entries(items.clone()), &[]);
        assert!(b.stalled && b.error.is_none(), "{b:?}");
        assert_eq!(b.text, "Требования переданы.", "the watch's word does not cut the answer");
        items.push(agent(Event::Mcp { servers: Vec::new() }));
        assert!(Brief::of(&info(State::Working), &entries(items.clone()), &[]).stalled, "the CLI's list of servers is no progress");
        items.push(agent(Event::Thinking { id: "k".into(), delta: String::new() }));
        assert!(!Brief::of(&info(State::Working), &entries(items), &[]).stalled, "the agent thinks again");
        assert_eq!(serde_json::to_string(&Event::Stalled).unwrap(), r#"{"type":"stalled"}"#);
    }

    #[test]
    fn an_answer_split_into_pieces_is_one_answer() {
        let text = |id: &str, d: &str| agent(Event::Text { id: id.into(), delta: d.into() });
        let journal = entries(vec![Item::user("x"), text("a", "Сначала смотрю."), agent(Event::ToolStarted { id: "c".into(), tool: Tool::Read { path: "/p".into() } }), text("b", "Нашёл три бага: они проверя"), agent(Event::Thinking { id: "k".into(), delta: "…".into() }), text("c", "ют не то.")]);
        let b = Brief::of(&info(State::Idle), &journal, &[]);
        assert_eq!(b.text, "Нашёл три бага: они проверяют не то.", "the pieces after the last step, whole");
    }

    /// A background subagent's steps come between the pieces of the
    /// agent's answer as it streams: the answer stays whole. Live
    /// 2026-11-13 (task 322) the dispatcher read only its last piece, the
    /// tail of a link.
    #[test]
    fn a_subagents_steps_between_the_pieces_leave_the_answer_whole() {
        let text = |id: &str, d: &str| agent(Event::Text { id: id.into(), delta: d.into() });
        let sub = || {
            let event = Box::new(Event::ToolStarted { id: "s".into(), tool: Tool::Read { path: "/p".into() } });
            agent(Event::Sub { parent: "bg".into(), event })
        };
        let job = || {
            let job = serde_json::json!({ "id": "j", "kind": "agent", "title": "проверка", "state": "running" });
            agent(Event::Job(serde_json::from_value(job).unwrap()))
        };
        let journal = entries(vec![
            Item::user("x"),
            agent(Event::ToolStarted { id: "c".into(), tool: Tool::Read { path: "/p".into() } }),
            agent(Event::ToolFinished { id: "c".into(), ok: true, output: String::new() }),
            text("m:1", "## Анонсы\n"),
            sub(),
            text("m:1", "- Dessa\n"),
            job(),
            text("m:1", "- [Muse](https://about.fb.com/news/2026/11/introducing-muse-ai"),
            sub(),
            job(),
            text("m:1", "-voice-expressive-avatars/)"),
            agent(Event::TurnFinished { ok: true, error: None }),
        ]);
        let b = Brief::of(&info(State::Idle), &journal, &[]);
        assert_eq!(b.text, "## Анонсы\n- Dessa\n- [Muse](https://about.fb.com/news/2026/11/introducing-muse-ai-voice-expressive-avatars/)");
        assert!(!b.text_cut);
        let step = agent(Event::ToolFinished { id: "c".into(), ok: true, output: String::new() });
        let after_step = entries(vec![Item::user("x"), text("a", "Смотрю."), step, text("a", " И ещё.")]);
        assert_eq!(Brief::of(&info(State::Idle), &after_step, &[]).text, "Смотрю. И ещё.", "a piece of the same message goes on with it");
    }

    /// A background subagent ended after the turn: the CLI started a turn
    /// by itself, with no message, and its few words replaced the report as
    /// the latest answer. The report stays in [`Brief::earlier`] (subtask 335,
    /// 2026-11-13).
    #[test]
    fn a_turn_the_cli_started_by_itself_keeps_the_report_before_it() {
        let text = |id: &str, d: &str| agent(Event::Text { id: id.into(), delta: d.into() });
        let (start, end) = (|| agent(Event::TurnStarted), || agent(Event::TurnFinished { ok: true, error: None }));
        let mut items = vec![Item::user("x"), start(), text("a", "Смотрю."), agent(Event::ToolFinished { id: "c".into(), ok: true, output: String::new() })];
        items.extend([text("r", "## Отчёт\nКОНЕЦ"), end(), start()]);
        let journal = entries(items.clone());
        let b = Brief::of(&info(State::Working), &journal, &[]);
        assert_eq!((b.text.as_str(), b.earlier.as_str()), ("## Отчёт\nКОНЕЦ", ""), "the new turn said nothing yet");
        items.extend([text("n", "Субагент закончил."), end()]);
        let b = Brief::of(&info(State::Idle), &entries(items.clone()), &[]);
        assert_eq!((b.text.as_str(), b.earlier.as_str()), ("Субагент закончил.", "## Отчёт\nКОНЕЦ"));
        items.extend([start(), text("q", "[молчу]"), end(), start(), text("m", "Ещё.")]);
        let b = Brief::of(&info(State::Working), &entries(items.clone()), &[]);
        assert_eq!(b.earlier, "## Отчёт\nКОНЕЦ\n\nСубагент закончил.", "every turn's answer since the message, silences left out");
        items.push(Item::user("дальше"));
        assert_eq!(Brief::of(&info(State::Working), &entries(items), &[]).earlier, "", "a new message starts the work over");
    }

    /// A question longer than a line: its card line is cut, its words and
    /// options are kept whole beside it (task 312, 2026-11-13).
    #[test]
    fn a_long_question_waits_whole_beside_its_line() {
        let long = "Быстрый голос: по журналам 13:32 фраза кончилась в :11,2, первое слово ответа — :17,0. ".repeat(4) + "Как быть?";
        let options = serde_json::json!([{ "label": "Не слать в ход", "description": "ответ на ~2 с раньше" }, { "label": "Оставить как есть" }]);
        let input = serde_json::json!({ "questions": [{ "question": long, "header": "Фраза в ход", "options": options, "multiSelect": false }] });
        let ask = Approval { id: "q1".into(), tool: Tool::Other { name: crate::QUESTION_TOOL.into(), input }, reason: None };
        let journal = entries(vec![Item::user("x"), agent(Event::Approval(ask))]);
        let w = &Brief::of(&info(State::Waiting), &journal, &["q1".to_string()]).pending[0];
        assert!(w.what.starts_with("Вопрос: Быстрый голос") && w.what.chars().count() <= LINE + 1, "a line: {}", w.what);
        let want = format!("Question 1 «Фраза в ход» (one to choose): {long}\n  - Не слать в ход — ответ на ~2 с раньше\n  - Оставить как есть");
        assert_eq!(w.asked, want, "the question whole, options and what they mean");
        let other = entries(vec![Item::user("x"), agent(Event::Approval(Approval { id: "a".into(), tool: Tool::Read { path: "/p".into() }, reason: None }))]);
        assert_eq!(Brief::of(&info(State::Waiting), &other, &["a".to_string()]).pending[0].asked, "", "no question, nothing asked");
    }

    #[test]
    fn a_failed_turn_and_long_text_are_cut() {
        let long = "я".repeat(BRIEF_TEXT + 10);
        let journal = entries(vec![Item::user("x"), agent(Event::Text { id: "t".into(), delta: long }), agent(Event::TurnFinished { ok: false, error: Some("лимит".into()) })]);
        let b = Brief::of(&info(State::Idle), &journal, &[]);
        assert_eq!((b.text.chars().count(), b.text_cut), (BRIEF_TEXT + 1, true), "cut, with «…», and says so");
        assert_eq!((b.error.as_deref(), b.last.as_str()), (Some("лимит"), "ход прерван: лимит"));
        let empty = Brief::of(&info(State::Asleep), &[], &[]);
        assert_eq!((empty.text.as_str(), empty.progress(), empty.last.as_str()), ("", None, ""));
        assert_eq!(cut("abc", 2), "ab…");
    }

    #[test]
    fn a_turn_the_user_stopped_is_no_error() {
        for end in [Event::TurnFinished { ok: false, error: None }, Event::TurnFinished { ok: false, error: Some("interrupted".into()) }] {
            let journal = entries(vec![Item::user("x"), agent(Event::Text { id: "t".into(), delta: "Начинаю.".into() }), agent(end)]);
            let b = Brief::of(&info(State::Idle), &journal, &[]);
            assert_eq!((b.error, b.stopped, b.last.as_str()), (None, true, "ход остановлен"), "#841");
        }
        let again = entries(vec![Item::user("x"), agent(Event::TurnFinished { ok: false, error: None }), Item::user("ещё"), agent(Event::TurnFinished { ok: true, error: None })]);
        assert!(!Brief::of(&info(State::Idle), &again, &[]).stopped, "the next turn went on");
    }

    /// The disk refused the chat's journal and took it again: the task's
    /// state has no error left, though its chat keeps the story (#1111).
    #[test]
    fn a_mended_error_is_no_error_and_only_that_error_is_mended() {
        let disk = "Этот чат не записывается на диск: Too many open files";
        let mended = || agent(Event::Mended { mends: disk.into(), text: "Чат снова записывается на диск.".into() });
        let journal = entries(vec![Item::user("x"), agent(Event::Error(disk.into())), agent(Event::Text { id: "t".into(), delta: "Дальше.".into() }), mended()]);
        let b = Brief::of(&info(State::Working), &journal, &[]);
        assert_eq!((b.error, b.last.as_str()), (None, "Чат снова записывается на диск."));
        let other = entries(vec![Item::user("x"), agent(Event::Error(disk.into())), agent(Event::Error("сеть пропала".into())), mended()]);
        assert_eq!(Brief::of(&info(State::Idle), &other, &[]).error.as_deref(), Some("сеть пропала"), "a later error is not mended");
        let ended = entries(vec![Item::user("x"), agent(Event::Error(disk.into())), agent(Event::TurnFinished { ok: false, error: Some("boom".into()) }), mended()]);
        assert_eq!(Brief::of(&info(State::Idle), &ended, &[]).error.as_deref(), Some("boom"), "nor the turn's own end");
    }

    #[test]
    fn a_cut_falls_between_words() {
        assert_eq!(cut("проверю покажу", 10), "проверю…", "not «проверю по…» of «покажу»");
        assert_eq!(cut("проверю по коду", 10), "проверю по…", "a cut at a space keeps the word");
        assert_eq!(cut("a verylongwordwithoutspaces", 12), "a verylongwo…", "no space near the end: by characters");
    }

    #[test]
    fn updates_told_by_the_service_start_a_turn_but_are_no_event_line() {
        let journal = entries(vec![Item::user("начни"), agent(Event::TurnFinished { ok: true, error: None }), Item::said_by(crate::wire::UPDATES, "[обновления задач] …")]);
        let b = Brief::of(&info(State::Working), &journal, &[]);
        assert_eq!(b.last, "закончила ход");
    }
}
