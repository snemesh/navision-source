// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's task updates waiting to be told: a line per task, the
//! latest replacing the earlier (a plan's steps, an approval answered
//! meanwhile and the turn's end make one line, never a pile), told in one
//! message at most once per [`GAP`]. What the user said to a task
//! themselves is kept apart and told before the task's line, every
//! message: a later line must not hide it, or the dispatcher reads the
//! task's answer to the user as a task that went on without asking (seen
//! live 2026-10-27). The queue only holds and paces; when
//! an actionable item may start a turn is the hub's call
//! ([`super::dispatch`]). «Охрана»'s warnings ([`super::guard`]) are lines
//! apart: a task's progress never replaces them, each is told once, after
//! the progress. A round over the tasks the dispatcher asked for
//! ([`super::rounds`]) is one line of its own, told first. Time is passed
//! in, so tests drive it. The lines are kept over a restart of the service
//! ([`super::promises`]); the pace is not: after one they may go at once.

use crate::words::tasks as say;
use nova_agent::{board::Author, wire::{Role, State}, Brief, PlanStatus};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

mod batch;
mod source;
mod storage;
use batch::Batch;
pub(super) use source::{BoardNote, Change, JournalEvent};
use source::{Seen, Source};

/// A dispatcher is told its updates at most this often.
pub const GAP: Duration = Duration::from_secs(8);
/// An answer is quoted in an update up to this many characters.
const QUOTE: usize = 240;
/// A task at work's latest words are quoted up to this many characters: a
/// line or two of how it goes («Строка в «Аккаунтах» есть, жму
/// «Подключить»»), enough for a round to tell what moved; its whole answer
/// comes when its turn ends.
const WORDS: usize = 200;
/// What the user said to tasks themselves, kept for a dispatcher that is
/// not told (it rests, nobody listens): the latest this many.
///
/// - Why: a resting dispatcher may stay untold for days while the user
///   talks to its tasks; the queue must not grow with that.
/// - What it cuts: the oldest such lines; the tasks' own lines (one each)
///   still say where they are.
/// - Who sees it: the dispatcher, as one line saying how many went.
const SAID: usize = 32;

/// An owed question told again ([`super::owed`]): task `task`'s card
/// `approval`, told with the message after journal entry `after`, the
/// `tries`-th time without being asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Retold {
    pub task: u64,
    pub approval: String,
    pub after: u64,
    pub tries: u8,
}

/// Whether queued news asks its recipient to act or goes with its next update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Attention { Wake, WithNext }

#[derive(Default, Serialize, Deserialize)]
struct Metadata {
    #[serde(default)]
    attention: Option<Attention>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    words_from: Option<Author>,
}

struct Line {
    task: u64,
    text: String,
    meta: Metadata,
}

impl Line {
    fn new(task: u64, text: String, attention: Attention) -> Self {
        Line { task, text, meta: Metadata { attention: Some(attention), ..Metadata::default() } }
    }

    fn wakes(&self) -> bool {
        self.meta.attention == Some(Attention::Wake)
    }
}

#[derive(Default)]
pub struct Updates {
    /// Latest task state, user messages and independent warnings preserve their order.
    lines: Vec<Line>,
    said: Vec<Line>,
    warnings: Vec<Line>,
    /// An unsuccessful delivery goes first on retry, with each row’s original visibility.
    untold: Vec<Line>,
    kept: Kept,
    /// A failed delivery waits for new information. Restarting allows a retry.
    stuck: bool,
    /// Message handed to a CLI that is still starting (#1716).
    starting: Option<Batch>,
    /// When the recipient was last told. The pace starts over on restart.
    told: Option<Instant>,
}

/// The remaining fields of the existing promises file. Row metadata is added
/// beside the legacy `[task, text]` groups by `storage`.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default, skip_serializing_if = "Seen::is_empty")]
    seen: Seen,
    /// A round over the tasks is due ([`super::rounds`]): its line.
    #[serde(default)]
    round: Option<String>,
    /// The service runs from a new release ([`super::release`]): its line,
    /// told before the round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    applied: Option<String>,
    /// CI failed on a default branch of its open work ([`super::ci_news`]):
    /// its line, told after the release's, and the failures told.
    #[serde(default, skip_serializing_if = "super::ci_news::CiNews::is_empty")]
    ci: super::ci_news::CiNews,
    /// On autopilot it ended a turn the service woke by asking the person
    /// ([`super::autopilot::own_question`]): its line, told first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own: Option<String>,
    /// Earlier user messages dropped over [`SAID`].
    #[serde(default)]
    dropped: usize,
    /// Tasks closed whose line is not told yet: their last word outlives
    /// them, over a restart too ([`Updates::keep_open`], [`super::outcome`]).
    #[serde(default)]
    closed: Vec<u64>,
    /// Approvals of tasks (task, approval id) whose question the user did
    /// not hear ([`super::owed`]): each is told again once the dispatcher is
    /// free, if its card still waits then. Bounded by the cards that wait.
    #[serde(default)]
    owed: Vec<(u64, String)>,
    /// Owed questions told again, waiting for the dispatcher's answer to
    /// them ([`super::owed`]): its turn must ask, else they are told again.
    /// One per owed card at most.
    #[serde(default)]
    retold: Vec<Retold>,
    /// Sessions whose line says only that they wait for the user (a chat
    /// of the user's own, [`super::decisions`]): answered before the line
    /// is told, it is dropped ([`Updates::drop_waits`]). As many as such lines.
    #[serde(default)]
    waits: Vec<u64>,
}

impl Updates {
    /// An actionable state that does not come from an individual provider event.
    pub fn note(&mut self, task: u64, line: String) {
        self.task_line(task, line, Attention::Wake, None);
    }

    /// A round brings the current task state, unless its own event already
    /// carries the result or card the dispatcher needs to act on.
    pub fn round_task(&mut self, task: u64, line: String, words_from: Option<Author>) {
        if !self.lines.iter().any(|l| l.task == task && l.wakes() && l.meta.source.is_some()) {
            self.scoped_note(task, line, words_from);
        }
    }

    /// A task's latest state. New progress can ride alongside a result or card
    /// still owed. A newer actionable state includes the current progress and
    /// replaces both previous lines, at the task's original place.
    pub(super) fn task_line(&mut self, task: u64, line: String, attention: Attention, event: Option<JournalEvent>) -> bool {
        let source = event.filter(|e| e.seq > 0).map(Source::Journal);
        if source.as_ref().is_some_and(|s| !self.kept.seen.accept(task, s)) { return false; }
        let line = Line { task, text: line, meta: Metadata { attention: Some(attention), source, words_from: None } };
        if attention == Attention::WithNext {
            match self.lines.iter_mut().find(|l| l.task == task && !l.wakes()) {
                Some(old) => *old = line,
                None => self.lines.push(line),
            }
        } else {
            self.kept.waits.retain(|t| *t != task);
            let mut latest = Some(line);
            self.lines.retain_mut(|old| {
                if old.task != task { return true; }
                let Some(new) = latest.take() else { return false };
                *old = new;
                true
            });
            self.lines.extend(latest);
        }
        self.stuck = false;
        true
    }

    /// Session `task` waits for the user and nothing else is news of it:
    /// its line is told only while it still waits ([`Self::drop_waits`]).
    pub fn note_wait(&mut self, task: u64, line: String, words_from: Option<Author>) {
        self.scoped_note(task, line, words_from);
        self.kept.waits.push(task);
    }

    fn scoped_note(&mut self, task: u64, line: String, words_from: Option<Author>) {
        self.note(task, line);
        if let Some(line) = self.lines.iter_mut().find(|l| l.task == task) {
            line.meta.words_from = words_from;
        }
    }

    /// Before the lines are told: the lines of waits that are over go
    /// (`waits` says whether the session still waits), so nobody is told
    /// «ждёт» of what the user answered meanwhile.
    pub fn drop_waits(&mut self, waits: impl Fn(u64) -> bool) {
        let over: Vec<u64> = self.kept.waits.iter().copied().filter(|t| !waits(*t)).collect();
        self.lines.retain(|l| !l.wakes() || !over.contains(&l.task));
        self.kept.waits.retain(|t| !over.contains(t));
    }

    /// Whether a line of task `task` waits to be told.
    pub fn has(&self, task: u64) -> bool {
        self.lines.iter().any(|l| l.task == task)
    }

    /// Whether some line actually waiting now can start a turn. A wait
    /// answered or a task closed before delivery leaves no stale wake behind.
    pub fn wakes(&self) -> bool {
        self.service_news() || self.lines.iter().chain(&self.said).chain(&self.warnings).any(Line::wakes)
    }

    /// The user said something to task `task` themselves.
    pub fn heard(&mut self, task: u64, line: String) {
        self.said(task, line, Attention::Wake);
    }

    /// The same, told with the next news: the user leads that subtask.
    pub fn heard_quiet(&mut self, task: u64, line: String) {
        self.said(task, line, Attention::WithNext);
    }

    fn said(&mut self, task: u64, line: String, attention: Attention) {
        self.said.push(Line::new(task, line, attention));
        if self.said.len() > SAID {
            self.said.remove(0);
            self.kept.dropped += 1;
        }
        self.stuck = false;
    }

    /// A warning or board note stands apart from progress and is told once.
    pub fn warn(&mut self, task: u64, line: String) {
        self.warning(task, line, Attention::Wake);
    }

    /// Kept for the next needed update, including across a restart.
    pub fn warn_quiet(&mut self, task: u64, line: String) {
        self.warning(task, line, Attention::WithNext);
    }

    fn warning(&mut self, task: u64, line: String, attention: Attention) {
        match self.warnings.iter_mut().find(|l| l.task == task && l.text == line) {
            Some(old) if attention == Attention::Wake => old.meta.attention = Some(attention),
            Some(_) => {}
            None => self.warnings.push(Line::new(task, line, attention)),
        }
        self.stuck = false;
    }

    /// The last board note this recipient accepted, even if already delivered.
    pub(super) fn last_board_note(&self, project: &str) -> u64 {
        self.kept.seen.board.get(project).copied().unwrap_or_default()
    }

    /// A board note has its own durable number. Replaying the same note after
    /// a reconnect or restart neither changes its queue entry nor starts work.
    pub(super) fn board_note(&mut self, task: u64, text: String, note: BoardNote) -> bool {
        let attention = if note.wakes() { Attention::Wake } else { Attention::WithNext };
        let source = Source::Board(note);
        if !self.kept.seen.accept(task, &source) { return false; }
        self.warnings.push(Line { task, text, meta: Metadata { attention: Some(attention), source: Some(source), words_from: None } });
        self.stuck = false;
        attention == Attention::Wake
    }

    /// The question of task `task`'s approval `approval` was not heard: it
    /// is owed to the user until answered ([`super::owed`]).
    pub fn owe(&mut self, task: u64, approval: &str) {
        if !self.kept.owed.iter().any(|(t, a)| *t == task && a == approval) {
            self.kept.owed.push((task, approval.to_string()));
        }
        self.stuck = false;
    }

    /// The owed questions, to be told now or dropped as answered.
    pub fn take_owed(&mut self) -> Vec<(u64, String)> {
        std::mem::take(&mut self.kept.owed)
    }

    /// An owed question told again: its answer is looked at ([`super::owed`]).
    pub fn retold(&mut self, r: Retold) {
        self.kept.retold.retain(|o| !(o.task == r.task && o.approval == r.approval));
        self.kept.retold.push(r);
    }

    /// Whether a question of task `task` is owed, told again or held.
    pub fn owes(&self, task: u64) -> bool {
        self.kept.owed.iter().any(|(t, _)| *t == task) || self.kept.retold.iter().any(|r| r.task == task)
    }

    /// The owed questions told again, to be looked at now.
    pub fn take_retold(&mut self) -> Vec<Retold> {
        std::mem::take(&mut self.kept.retold)
    }

    /// A round over the tasks: `line` is told before their lines.
    pub fn round(&mut self, line: String) {
        self.kept.round = Some(line);
        self.stuck = false;
    }

    /// The service runs from a new release: `line` replaces an earlier such
    /// line not told yet, told before the round.
    pub fn applied(&mut self, line: String) {
        self.kept.applied = Some(line);
        self.stuck = false;
    }

    /// CI failed on a default branch: `line` replaces an earlier such line
    /// not told yet. `false`: event `key` was told already.
    pub fn ci_failed(&mut self, key: String, line: String) -> bool {
        if !self.kept.ci.queue(key, line) {
            return false;
        }
        self.stuck = false;
        true
    }

    /// Put a restart reminder before queued news without replacing that news.
    pub fn recover(&mut self, line: String) {
        self.untold.insert(0, Line::plain(line));
        self.stuck = false;
    }

    /// On autopilot it asked the person what is its own to decide: `line`
    /// replaces an earlier such line not told yet, told first.
    pub fn own_question(&mut self, line: String) {
        self.kept.own = Some(line);
        self.stuck = false;
    }

    pub fn cancel_own_question(&mut self) {
        self.kept.own = None;
    }

    /// Whether a line of a new release waits to be told.
    #[cfg(test)]
    pub fn has_applied(&self) -> bool {
        self.kept.applied.is_some()
    }

    /// The CLI started and took what it was handed.
    pub fn taken(&mut self) {
        self.starting = None;
    }

    /// The CLI did not start: what it was handed is told first with the
    /// next news, as a message that could not be told ([`Self::put_back`]).
    /// `true`: something was handed.
    pub fn unheard(&mut self) -> bool {
        let Some(message) = self.starting.take() else { return false };
        self.put_back(message);
        true
    }

    /// Task `task` was closed: what of it waits is still told, also after
    /// a restart.
    pub fn closed(&mut self, task: u64) {
        self.kept.seen.journal.remove(&task);
        let waits = self.lines.iter().chain(&self.said).chain(&self.warnings).any(|l| l.task == task);
        if waits && !self.kept.closed.contains(&task) {
            self.kept.closed.push(task);
        }
    }

    /// Task `task` is gone: nothing more of it to tell.
    pub fn forget(&mut self, task: u64) {
        self.kept.seen.journal.remove(&task);
        self.kept.closed.retain(|t| *t != task);
        self.lines.retain(|l| l.task != task);
        self.said.retain(|l| l.task != task);
        self.warnings.retain(|l| l.task != task);
        self.kept.owed.retain(|(t, _)| *t != task);
        self.kept.retold.retain(|r| r.task != task);
        self.kept.waits.retain(|t| *t != task);
    }

    /// Read back after a restart ([`super::promises`]): only the tasks
    /// `open` (not closed meanwhile, or closed by this hub with their last
    /// word waiting, [`Self::closed`]) still have something to tell.
    pub fn keep_open(&mut self, role: Role, open: impl Fn(u64) -> bool) {
        // Before subtasks, dispatchers heard all queued lines and no flag was
        // written. Later versions wrote false for a queue containing only FYIs.
        let wake = role != Role::Chat;
        for line in self.lines.iter_mut().chain(&mut self.said).chain(&mut self.warnings) {
            line.meta.attention.get_or_insert(if wake { Attention::Wake } else { Attention::WithNext });
        }
        self.kept.seen.journal.retain(|task, _| open(*task));
        let closed = std::mem::take(&mut self.kept.closed);
        let open = |t: u64| open(t) || closed.contains(&t);
        self.lines.retain(|l| open(l.task));
        self.said.retain(|l| open(l.task));
        self.warnings.retain(|l| open(l.task));
        self.kept.owed.retain(|(t, _)| open(*t));
        self.kept.retold.retain(|r| open(r.task));
        self.kept.closed = closed;
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.said.is_empty() && self.warnings.is_empty() && !self.service_news() && !self.has_questions()
    }

    /// A packed turn must keep its rows until the actual server has room:
    /// a rendered string in the general message queue has no reader metadata.
    pub(super) fn has_scoped_words(&self) -> bool {
        self.untold.iter().chain(&self.lines).chain(&self.warnings).any(Line::scoped)
    }

    /// The delivered positions of open tasks persist even while the queue is empty.
    pub fn keeps_promises(&self) -> bool { !self.is_empty() || !self.kept.seen.is_empty() }

    /// Owed and retold questions are reconciled when the dispatcher is free.
    /// A retold question may stay pending without asking for another turn.
    pub fn has_questions(&self) -> bool {
        !self.kept.owed.is_empty() || !self.kept.retold.is_empty()
    }

    fn service_news(&self) -> bool {
        self.kept.round.is_some() || !self.untold.is_empty() || self.kept.applied.is_some() || self.kept.own.is_some() || self.kept.ci.waits()
    }

    /// Until when the pace holds the updates back ([`GAP`] after the
    /// dispatcher was last told); `None` when there are none, or when the
    /// dispatcher was never told and they may go at once.
    pub fn held_until(&self) -> Option<Instant> {
        // Owed questions alone are looked at when the dispatcher is free, never by a timer.
        if !self.wakes() || self.stuck {
            return None;
        }
        self.told.map(|at| at + GAP)
    }


}

/// `at` (unix ms) on the user's clock: «18:02», or «07.11 18:02» on another day.
pub(super) fn local_clock(at: i64) -> String {
    let Some(t) = nova_time::local_ms(at) else { return String::new() };
    clock_on(t, nova_time::today())
}

/// `t` on the wall clock as [`local_clock`] says it on day `today`.
fn clock_on(t: jiff::civil::DateTime, today: jiff::civil::Date) -> String {
    match t.date() == today {
        true => t.strftime("%H:%M").to_string(),
        false => t.strftime("%d.%m %H:%M").to_string(),
    }
}

/// How a line names task `id` «title»: «Задача 3 «тесты»», or
/// «Задача 3» untitled.
pub fn head(id: u64, title: &str) -> String {
    match title.is_empty() {
        true => say::task(id),
        false => say::task_titled(id, title),
    }
}

/// What the user said to task `id` («title») themselves, as a line.
pub fn said(id: u64, title: &str, text: &str) -> String {
    say::user_wrote(&head(id, title), &nova_agent::cut(text.trim(), QUOTE))
}

/// A task's update line from its brief: «Задача 2 «тесты NovaOS»: план
/// 3/5, ждёт разрешения: $ sudo apt install …».
pub fn line(brief: &Brief) -> String {
    line_resting(brief, None, None)
}

/// [`line()`] with the facts the service knows about a resting task's CLI.
pub(super) fn line_resting(brief: &Brief, slot: Option<&super::Slot>, report_folder: Option<&str>) -> String {
    let rest = slot.and_then(|s| s.silent_rest(brief));
    let mut heading = head(brief.id, &brief.title);
    let mut parts = Vec::new();
    if let Some(p) = brief.progress() {
        parts.push(say::plan(p.done, p.total));
    }
    // A question first: it is what a task's parent can answer.
    let asks = nova_agent::words::question("");
    if let Some(first) = brief.pending.iter().find(|w| w.what.starts_with(&asks)).or(brief.pending.first()) {
        let more = match brief.pending.len() {
            1 => String::new(),
            n => say::and_more(n - 1),
        };
        parts.push(say::waits_approval(&first.what, &more));
    } else if let Some(question) = brief.asks.as_deref().filter(|_| brief.state != State::Working && brief.error.is_none()) {
        // Its turn ended asking the person in words (#1280): a question, not «закончила».
        parts.push(say::waits_answer(question));
    } else if let Some(at) = brief.resume_at {
        parts.push(say::goes_on_after_limit(&local_clock(at)));
    } else if let Some(error) = &brief.error {
        parts.push(say::error(error));
    } else if brief.stopped && brief.state != State::Working {
        // The user's own stop: not a failure, nor work to start again (#841).
        parts.push(say::stopped_by_user().into());
    } else if brief.queued {
        parts.push(say::queued().into());
    } else {
        match brief.state {
            State::Working => {
                parts.push(say::working().into());
                // The service's watch found it silent, nothing of its work since (task 541, 18.11).
                if brief.stalled {
                    parts.push(say::no_progress(super::agents::WATCHDOG.as_secs() / 60));
                } else if let Some(step) = brief.step() {
                    parts.push(say::now(step));
                }
                // Without them a round over tasks with no plan said only «работает», and the
                // dispatcher kept silent over work that had moved (14.11, live).
                let words = brief.text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !words.is_empty() && !nova_agent::wire::is_silent(&words) {
                    parts.push(say::latest_words(&nova_agent::cut(&words, WORDS)));
                }
            }
            _ if rest.is_some() => parts.extend(rest),
            _ => {
                let done = brief.plan.iter().all(|i| i.status == PlanStatus::Done);
                if brief.text.is_empty() {
                    parts.push(if done { say::finished() } else { say::stopped() }.into());
                } else {
                    // A CLI can finish its turn while a registered job is still running. Its words are an update;
                    // the job ends with a notification to the CLI, independently of what the model wrote.
                    let running = slot.map_or(0, super::Slot::jobs_running);
                    let answer = match report_folder {
                        Some(folder) => {
                            let location = if running == 0 { say::full_report_at(folder) } else { nova_agent::words::board::folder(folder) };
                            heading = format!("{location}\n{heading}");
                            std::borrow::Cow::Borrowed(brief.text.as_str())
                        }
                        None => nova_agent::cut(&brief.text, QUOTE).into(),
                    };
                    if running > 0 {
                        parts.push(say::registered_jobs(running));
                        parts.push(say::latest_words(&answer));
                    } else {
                        parts.push(if done { say::finished_answer(&answer) } else { say::stopped_answer(&answer) });
                    }
                }
            }
        }
    }
    // The pictures its turn took (a check's shots), once it is over: their
    // paths, which the parent's window shows as pictures and its agent may open.
    if brief.state != State::Working && !brief.shots.is_empty() {
        parts.push(say::shots(brief.shot_count, &brief.shots.join(" ")));
    }
    format!("{heading}: {}", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_the_clock_today_and_with_its_day_before() {
        let wall = |s: &str| jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", s).unwrap();
        let today = wall("2026-11-07 12:00").date();
        assert_eq!(clock_on(wall("2026-11-07 18:02"), today), "18:02");
        assert_eq!(clock_on(wall("2026-11-06 08:02"), today), "06.11 08:02");
    }
    use nova_agent::{PlanItem, Waiting};

    fn brief(state: State) -> Brief {
        let (title, text, last) = ("тесты NovaOS".into(), String::new(), String::new());
        let (error, resume_at, asks) = (None, None, None);
        let (earlier, text_cut) = (String::new(), false);
        Brief { goal: None, id: 2, title, state, plan: vec![], text, text_cut, earlier, pending: vec![], error, stopped: false, stalled: false, last, queued: false, resume_at, asks, shots: vec![], shot_count: 0 }
    }

    #[test]
    fn a_turn_over_names_its_latest_shots() {
        let mut b = brief(State::Idle);
        (b.shots, b.shot_count) = (vec!["/s/5/shots/a-1.png".into(), "/s/5/shots/b-1.png".into()], 4);
        let line = line_of(&b);
        assert!(line.ends_with("закончила, снимки: 4 /s/5/shots/a-1.png /s/5/shots/b-1.png"), "{line}");
        b.state = State::Working;
        assert!(!line_of(&b).contains("/s/5/shots"), "not while it works: each round would show them again");
    }

    fn line_of(b: &Brief) -> String {
        nova_words::lang::with(nova_words::lang::Lang::Ru, || line(b))
    }

    #[test]
    fn a_task_says_one_line_the_latest_and_lines_keep_their_order() {
        let mut u = Updates::default();
        let now = Instant::now();
        assert_eq!((u.held_until(), u.take(now)), (None, None), "nothing to tell");
        u.note(2, "Задача 2: план 1/5".into());
        u.note(3, "Задача 3: работает".into());
        u.note(2, "Задача 2: план 2/5".into());
        assert_eq!(u.held_until(), None, "never told: nothing holds them back");
        assert_eq!(u.take(now).as_deref(), Some("[обновления задач]\nЗадача 2: план 2/5\nЗадача 3: работает"));
        assert!(u.is_empty() && u.take(now).is_none());
    }

    #[test]
    fn review_answered_wait_does_not_discard_newer_update_after_restart() {
        let mut queued = Updates::default();
        queued.note_wait(2, "Задача 2 ждёт ответа".into(), None);
        queued.note(2, "Задача 2: новая работа без цели".into());

        let saved = serde_json::to_vec(&queued).unwrap();
        let mut restored: Updates = serde_json::from_slice(&saved).unwrap();
        restored.drop_waits(|_| false);
        let expected = format!("{}\nЗадача 2: новая работа без цели", nova_agent::words::updates());
        assert_eq!(
            restored.take(Instant::now()).as_deref(),
            Some(expected.as_str()),
        );
    }

    #[test]
    fn a_stale_wait_or_held_retell_cannot_wake_for_progress() {
        let now = Instant::now();
        let mut u = Updates::default();
        u.note(7, "готово".into());
        assert!(u.take(now).is_some());
        u.note_wait(2, "ждёт".into(), None);
        u.task_line(2, "уже работает".into(), Attention::WithNext, None);
        u.drop_waits(|_| false);
        u.retold(Retold { task: 3, approval: "q".into(), after: 10, tries: 3 });
        assert!(u.has_questions() && !u.wakes());
        assert_eq!((u.held_until(), u.take(now + GAP)), (None, None));
        u.round("срок проверки".into());
        let message = u.take(now + GAP).unwrap();
        assert!(message.contains("уже работает") && !message.contains("ждёт"));
    }

    #[test]
    fn what_could_not_be_told_goes_first_with_the_next_news_and_wakes_nothing_meanwhile() {
        let mut u = Updates::default();
        let t0 = Instant::now();
        u.note(2, "Задача 2: закончила".into());
        let batch = u.take_batch(t0).unwrap();
        u.put_back(batch);
        assert_eq!((u.held_until(), u.take(t0 + GAP * 10)), (None, None), "no timer, no retry by itself");
        u.task_line(3, "Задача 3: работает".into(), Attention::WithNext, None);
        assert_eq!(u.take(t0 + GAP).as_deref(), Some("[обновления задач]\nЗадача 2: закончила\nЗадача 3: работает"));
    }

    #[test]
    fn what_the_user_said_to_tasks_is_bounded() {
        let mut u = Updates::default();
        for i in 0..SAID + 3 {
            u.heard(2, format!("сказал {i}"));
        }
        let told = u.take(Instant::now()).unwrap();
        assert!(told.contains("ещё 3 более ранних") && !told.contains("сказал 2\n") && told.contains(&format!("сказал {}", SAID + 2)), "{told}");
    }

    #[test]
    fn a_round_is_told_first_once() {
        let mut u = Updates::default();
        let now = Instant::now();
        u.note(2, "Задача 2: работает".into());
        u.round("Обход задач".into());
        assert_eq!(u.take(now).as_deref(), Some("[обновления задач]\nОбход задач\nЗадача 2: работает"));
        u.round("Обход задач".into());
        assert!(!u.is_empty(), "a round alone is something to tell");
        assert_eq!(u.take(now + GAP).as_deref(), Some("[обновления задач]\nОбход задач"));
        assert!(u.is_empty());
    }

    #[test]
    fn told_at_most_once_per_gap() {
        let mut u = Updates::default();
        let t0 = Instant::now();
        u.note(2, "a".into());
        assert!(u.take(t0).is_some());
        u.note(2, "b".into());
        assert_eq!(u.held_until(), Some(t0 + GAP));
        assert_eq!(u.take(t0 + GAP - Duration::from_millis(1)), None, "too soon");
        u.note(3, "c".into());
        assert_eq!(u.take(t0 + GAP).as_deref(), Some("[обновления задач]\nb\nc"), "batched");
        u.note(4, "d".into());
        u.forget(4);
        assert_eq!(u.held_until(), None, "a closed task's news is dropped");
    }

    #[test]
    fn what_the_user_said_to_a_task_is_told_first_and_not_replaced() {
        let mut u = Updates::default();
        let now = Instant::now();
        u.note(2, "Задача 2: ждёт разрешения: Edit calc.py".into());
        u.heard(2, said(2, "mul", "да"));
        u.note(2, "Задача 2: закончила".into());
        assert_eq!(u.take(now).as_deref(), Some("[обновления задач]\nЗадача 2 «mul»: человек сам написал ей: «да»\nЗадача 2: закончила"));
        u.heard(3, said(3, "", "стоп"));
        u.forget(3);
        assert!(u.is_empty(), "a closed task's words go with it");
    }

    #[test]
    fn warnings_stay_beside_the_progress_and_are_told_once() {
        let mut u = Updates::default();
        let now = Instant::now();
        u.warn(2, "Задача 2: Охрана — ключ AWS в файле".into());
        u.note(2, "Задача 2: работает".into());
        u.note(2, "Задача 2: закончила".into());
        u.warn(2, "Задача 2: Охрана — ключ AWS в файле".into());
        assert_eq!(u.take(now).as_deref(), Some("[обновления задач]\nЗадача 2: закончила\nЗадача 2: Охрана — ключ AWS в файле"), "progress replaced, the warning kept, once");
        u.warn(3, "w".into());
        u.forget(3);
        assert!(u.is_empty());
    }

    #[test]
    fn lines_say_plan_approval_error_or_answer() {
        let step = |t: &str, status| PlanItem { text: t.into(), status };
        let mut b = brief(State::Waiting);
        b.plan = vec![step("a", PlanStatus::Done), step("b", PlanStatus::Done), step("c", PlanStatus::Done), step("d", PlanStatus::InProgress), step("e", PlanStatus::Pending)];
        b.pending = vec![Waiting { id: "1".into(), what: "$ sudo apt install ripgrep".into(), reason: None, asked: String::new(), tool: None }];
        assert_eq!(line(&b), "Задача 2 «тесты NovaOS»: план 3/5, ждёт разрешения: $ sudo apt install ripgrep");
        b.pending.clear();
        b.state = State::Working;
        assert_eq!(line(&b), "Задача 2 «тесты NovaOS»: план 3/5, работает, сейчас: d");
        // What it said last tells how the work moved, with a plan or without one.
        b.text = "Сборка чистая.\n\nДобавляю тест и гоняю тесты.".into();
        assert_eq!(line(&b), "Задача 2 «тесты NovaOS»: план 3/5, работает, сейчас: d, последние слова: «Сборка чистая. Добавляю тест и гоняю тесты.»");
        let plain = Brief { text: "Строка Telegram в «Аккаунтах» есть. Нажимаю «Подключить».".into(), ..brief(State::Working) };
        assert_eq!(line(&plain), "Задача 2 «тесты NovaOS»: работает, последние слова: «Строка Telegram в «Аккаунтах» есть. Нажимаю «Подключить».»");
        assert_eq!(line(&brief(State::Working)), "Задача 2 «тесты NovaOS»: работает", "nothing said yet in its turn");
        b.text.clear();
        let mut done = brief(State::Idle);
        done.text = "Все 140 тестов прошли.".into();
        assert_eq!(line(&done), "Задача 2 «тесты NovaOS»: закончила, ответ: «Все 140 тестов прошли.»");
        done.error = Some("лимит подписки".into());
        assert_eq!(line(&done), "Задача 2 «тесты NovaOS»: ошибка: лимит подписки");
        b.state = State::Idle;
        assert!(line(&b).contains("остановилась"), "a turn that ended with steps left: {}", line(&b));
        // The limit stopped it and it goes on by itself: not an error to start over.
        let limited = Brief { error: Some("You've hit your limit".into()), resume_at: Some(1_800_000_000_000), ..brief(State::Idle) };
        assert!(line(&limited).contains("продолжит сама в") && !line(&limited).contains("ошибка"), "{}", line(&limited));
        let mut stopped = brief(State::Idle);
        stopped.stopped = true;
        assert_eq!(line(&stopped), "Задача 2 «тесты NovaOS»: её остановил пользователь", "#841");
        let asks = Brief { text: "Починил два бага.\n\nПо #1209 жду вашего решения.".into(), asks: Some("По #1209 жду вашего решения.".into()), ..brief(State::Idle) };
        assert_eq!(line(&asks), "Задача 2 «тесты NovaOS»: ждёт ответа человека: «По #1209 жду вашего решения.»", "#1280: not «закончила»");
    }
}
