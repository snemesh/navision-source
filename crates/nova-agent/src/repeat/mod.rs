// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A repeating task: a dispatcher's task (any session, in fact) that goes
//! on by itself on a schedule, in the same chat — «Повторять» on a task in
//! the Помощник. The session keeps it in its [`crate::wire::SessionInfo`]:
//! how often ([`Every`]), in which hours, paused or not, where the result
//! goes besides the chat ([`Output`]), what each run is told, and its last
//! runs. The service runs it (`nova-agentd`'s `hub/repeat.rs`); the window
//! sets it ([`crate::wire::Request::Repeat`]). Everything here is pure:
//! times are moments with what the user's clock read then ([`Moment`]),
//! and the caller gives its time zone ([`Zone`]): a time of day is the
//! clock's, a span («каждый час», a wait) is real time (#1748).
//!
//! A task may run by GitHub events instead of the clock ([`Every::Event`],
//! [`crate::trigger`]): it keeps what it waits for ([`Repeat::on`]), the
//! events that came while a run went on ([`Repeat::waiting`]) and the keys
//! of those it took ([`Repeat::seen`]), so an event delivered twice runs once.

use jiff::{civil, SignedDuration};
pub use zone::{Moment, Zone};
use crate::trigger::{GithubEvent, Trigger};
use crate::lenient::lenient;
use crate::words;
use serde::{Deserialize, Serialize};

pub mod zone;

/// How many runs a task keeps to show (its chat keeps them all).
pub const RUNS_KEPT: usize = 20;

/// A run shorter than this broke off rather than worked (a server down, a
/// key refused): a task without a pause between runs waits [`RETRY_MIN`].
pub const BROKE_OFF_SECS: i64 = 60;

/// How long a task that broke off waits before the next run: long enough
/// not to hammer a server that is down, short enough that one back up is
/// used soon.
pub const RETRY_MIN: i64 = 10;

/// A run that started this little before its time of day is that time's
/// run. The hub's timer wakes by its own clock, which may read 09:00 a
/// moment before the wall clock does (08:59:59.999): without this, 09:00
/// would look missed and run again as soon as that run ended (#818). Not a
/// limit on anything: only which slot a start belongs to.
pub const EARLY_SECS: i64 = 60;

/// The source a run's message is journaled with ([`crate::wire::Item::said_by`]):
/// the window shows it as a run's mark, not as the user's words.
pub const SOURCE: &str = "повтор";

/// How many keys of events taken a task keeps ([`Repeat::seen`]): GitHub
/// redelivers within minutes, and a hundred events back is days of a busy
/// repository's pull requests and issues.
pub const SEEN_KEPT: usize = 100;

/// The most events that wait for a task's run to end ([`Repeat::waiting`]);
/// past it the oldest goes, logged. A task told five new pull requests in
/// one run is behind already; events of one PR or one workflow are one.
pub const WAITING_MAX: usize = 5;

/// A task's schedule and what its runs do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Repeat {
    pub every: Every,
    /// Only in these hours (Every::Hour, Every::Hours and Every::Loop); `None`: any time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<Hours>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Output::is_dialog")]
    pub output: Output,
    /// What each run is told: the task as the user set it.
    pub prompt: String,
    /// The last runs, oldest first, at most [`RUNS_KEPT`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<Run>,
    /// [`Every::Event`]: the events it runs by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<Trigger>,
    /// Events come while a run went on, oldest first, to run next.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<GithubEvent>,
    /// Keys of the events taken ([`GithubEvent::key`]), at most [`SEEN_KEPT`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
}

/// How often. Read through [`EveryWire`]: one a newer build invented is
/// [`Every::Unknown`] (#1132).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    /// An hour after the last run started.
    Hour,
    /// `n` hours after the last run started (2 and more; 1 is [`Every::Hour`]).
    Hours { n: u8 },
    /// Every day at minute `at` of the day.
    Day { at: u16 },
    /// Monday to Friday at `at`.
    Weekdays { at: u16 },
    /// On `day` (0 Monday … 6 Sunday) at `at`.
    Week { day: u8, at: u16 },
    /// Again as soon as the last run is over.
    Loop,
    /// When a GitHub event it waits for comes ([`Repeat::on`]).
    Event,
    /// A schedule a newer build invented: this one cannot tell when it is
    /// due, so the task never runs by itself here, and its chat stays in
    /// the lists (#1132). Choosing a schedule in the window replaces it.
    Unknown,
}

/// [`Every`] as serde derives it: [`lenient!`] reads through it.
#[derive(Deserialize)]
#[serde(remote = "Every", rename_all = "snake_case")]
#[allow(dead_code)] // a twin for reading: never built, only read through
enum EveryWire {
    Hour,
    Hours { n: u8 },
    Day { at: u16 },
    Weekdays { at: u16 },
    Week { day: u8, at: u16 },
    Loop,
    Event,
    Unknown,
}

lenient!(Every, "EveryWire", Every::Unknown);

/// From hour `from` to hour `to` (`to` not included; past midnight when
/// `to` ≤ `from`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hours {
    pub from: u8,
    pub to: u8,
}

/// Where the result goes besides the chat: the run is told to write it.
/// Read through [`OutputWire`]: one a newer build invented is the chat.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    /// Added at the end of this file.
    Append { path: String },
    /// A new file in this folder for each run.
    NewFile { dir: String },
    /// Only in the chat; also a place a newer build invented (#1132).
    #[default]
    Dialog,
}

/// [`Output`] as serde derives it: [`lenient!`] reads through it.
#[derive(Deserialize)]
#[serde(remote = "Output", rename_all = "snake_case")]
#[allow(dead_code)] // a twin for reading: never built, only read through
enum OutputWire {
    Append { path: String },
    NewFile { dir: String },
    Dialog,
}

lenient!(Output, "OutputWire", Output::Dialog);

impl Output {
    fn is_dialog(&self) -> bool {
        *self == Output::Dialog
    }
}

/// One run: when it started and ended, or that it was skipped. A time is
/// what the user's clock read, as milliseconds since 1970 as if it were
/// UTC (a window shows it as it is), with the clock's offset then: runs
/// kept before #1748 have none ([`zone::kept_at`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub started: i64,
    /// The offset east of UTC at `started`, seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<i64>,
    /// The offset east of UTC at `ended`, seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_off: Option<i32>,
    /// Not run: the run before was still going.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skipped: bool,
    /// The event it ran by, in words («PR #812»); none by the clock or by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

fn clock(at: u16) -> String {
    format!("{:02}:{:02}", at / 60 % 24, at % 60)
}

impl Run {
    /// The moment it started.
    pub fn start_at(&self, zone: &dyn Zone) -> Moment {
        zone::kept_at(zone, self.started, self.off)
    }

    /// The moment it ended.
    pub fn end_at(&self, zone: &dyn Zone) -> Option<Moment> {
        self.ended.map(|end| zone::kept_at(zone, end, self.end_off))
    }

    /// The real moment it started (Unix ms), when it was kept with its
    /// offset.
    pub fn start_ms(&self) -> Option<i64> {
        self.off.map(|off| self.started - i64::from(off) * 1000)
    }

    /// How long it went (ms): in real time when both ends were kept with
    /// their offsets, else as the clock read (an hour off across a change
    /// of time).
    pub fn lasted(&self) -> Option<i64> {
        let end = self.ended?;
        Some(match (self.off, self.end_off) {
            (Some(a), Some(b)) => (end - i64::from(b) * 1000) - (self.started - i64::from(a) * 1000),
            _ => end - self.started,
        })
    }
}

impl Every {
    /// In words: «Каждый день в 03:00».
    pub fn said(self) -> String {
        match self {
            Every::Hour => words::every_hour().into(),
            Every::Hours { n } => words::every_hours(n),
            Every::Day { at } => words::every_day(&clock(at)),
            Every::Weekdays { at } => words::weekdays(&clock(at)),
            Every::Week { day, at } => words::weekly(day, &clock(at)),
            Every::Loop => words::nonstop().into(),
            Every::Event => words::events::on_event().into(),
            Every::Unknown => words::unknown_schedule().into(),
        }
    }

    /// The time of day it runs at, for those that have one.
    pub fn at(self) -> Option<u16> {
        match self {
            Every::Day { at } | Every::Weekdays { at } | Every::Week { at, .. } => Some(at),
            Every::Hour | Every::Hours { .. } | Every::Loop | Every::Event | Every::Unknown => None,
        }
    }
}

impl Hours {
    fn holds(self, t: civil::DateTime) -> bool {
        let h = t.hour() as u8;
        if self.from < self.to {
            (self.from..self.to).contains(&h)
        } else {
            h >= self.from || h < self.to
        }
    }

    /// `t` if the clock is in these hours then, else when they begin next.
    fn fit(self, t: Moment, zone: &dyn Zone) -> Moment {
        let local = t.naive_local();
        if self.holds(local) {
            return t;
        }
        let start = local.date().at((self.from % 24) as i8, 0, 0, 0);
        zone::moment(zone, if start > local { start } else { start + SignedDuration::from_hours(24) })
    }

    /// «с 9 до 23».
    pub fn said(self) -> String {
        words::hours(self.from, self.to)
    }
}

impl Repeat {
    pub fn new(every: Every, prompt: impl Into<String>) -> Repeat {
        let (runs, on, waiting, seen) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        Repeat { every, hours: None, paused: false, output: Output::Dialog, prompt: prompt.into(), runs, on, waiting, seen }
    }

    /// The schedule in words, its hours too, or the events it runs by:
    /// «По событию: упал CI на main, новый PR».
    pub fn said(&self) -> String {
        if self.every == Every::Event {
            let on: Vec<String> = self.on.iter().map(|t| lower_first(&t.said())).collect();
            return if on.is_empty() { self.every.said() } else { format!("{}: {}", self.every.said(), on.join(", ")) };
        }
        match (self.hours, self.every.at()) {
            (Some(h), None) => format!("{} · {}", self.every.said(), h.said()),
            _ => self.every.said(),
        }
    }

    /// The last run that started (skipped ones are not).
    pub fn last(&self) -> Option<&Run> {
        self.runs.iter().rev().find(|r| !r.skipped)
    }

    /// The next deadline to record while a timed run is active. A recorded
    /// skip advances this deadline only. Actual launches still use the last run.
    pub fn next_skip(&self, zone: &dyn Zone) -> Option<Moment> {
        match self.every {
            Every::Hour | Every::Hours { .. } | Every::Day { .. } | Every::Weekdays { .. } | Every::Week { .. } => {}
            Every::Loop | Every::Event | Every::Unknown => return None,
        }
        let at = self.runs.last()?.start_at(zone);
        // Timed schedules depend on the start alone. Evaluate from that
        // moment so an overdue deadline stays visible, even outside its hours.
        self.next(Some((at, Some(at))), at, zone)
    }

    /// When it runs next, after `now` at the earliest: `None` while paused
    /// or while a run goes on. `last` (the start and end of the last run)
    /// is read off [`Repeat::runs`] by the caller ([`Run::start_at`]). A
    /// time of day is the clock's in `zone`, so «09:00» stays 09:00 across a
    /// change of time; hours count real time (#1748). A time of day missed
    /// (the machine was off) runs once at `now`.
    pub fn next(&self, last: Option<(Moment, Option<Moment>)>, now: Moment, zone: &dyn Zone) -> Option<Moment> {
        if self.paused {
            return None;
        }
        let at = match (self.every, last) {
            (_, Some((_, None))) | (Every::Unknown, _) => return None,
            // By event: at once when one waits, else not until one comes.
            (Every::Event, _) => return (!self.waiting.is_empty()).then_some(now),
            (Every::Loop, None) | (Every::Hour, None) | (Every::Hours { .. }, None) => now,
            (Every::Loop, Some((start, Some(end)))) => {
                if (end - start).as_secs() < BROKE_OFF_SECS { end + SignedDuration::from_mins(RETRY_MIN) } else { end }
            }
            (Every::Hour, Some((start, _))) => start + SignedDuration::from_hours(1),
            (Every::Hours { n }, Some((start, _))) => start + SignedDuration::from_hours(i64::from(n.max(1))),
            (every, last) => {
                // A start a moment before its time belongs to that time (#818).
                let after = last.map(|(start, _)| start + SignedDuration::from_secs(EARLY_SECS)).unwrap_or(now - SignedDuration::from_secs(1));
                let next = next_time(every, after, zone);
                // Missed while away: once now, not every time missed.
                if last.is_some() && next < now { now } else { next }
            }
        };
        // As the clock reads it then: a start plus an hour keeps the start's offset.
        let at = zone::at(zone, at.max(now).to_utc());
        Some(match (self.hours, self.every.at()) {
            (Some(h), None) => h.fit(at, zone),
            _ => at,
        })
    }

    /// A run starts at `at` (with the offset the clock had then, as
    /// [`zone::at`] gives it): kept, the oldest forgotten past [`RUNS_KEPT`].
    pub fn started(&mut self, at: Moment) {
        self.started_by(at, None);
    }

    /// A run started at `at` by an event `by` («PR #812»).
    pub fn started_by(&mut self, at: Moment, by: Option<String>) {
        let (started, off) = zone::kept(at);
        self.push(Run { started, off: Some(off), by, ..Run::default() });
    }

    /// A run due at `at` did not start: the one before still goes.
    pub fn skipped(&mut self, at: Moment) {
        let (wall, off) = zone::kept(at);
        self.push(Run { started: wall, off: Some(off), ended: Some(wall), end_off: Some(off), skipped: true, by: None });
    }

    /// The run under way ended at `at`.
    pub fn ended(&mut self, at: Moment) {
        if let Some(run) = self.runs.iter_mut().rev().find(|r| !r.skipped && r.ended.is_none()) {
            let (wall, off) = zone::kept(at);
            (run.ended, run.end_off) = (Some(wall), Some(off));
        }
    }

    fn push(&mut self, run: Run) {
        // Skips must leave the active run available to end, even after
        // it reaches the front of the bounded history.
        let keep_first = run.skipped && self.runs.first().is_some_and(|r| !r.skipped && r.ended.is_none());
        self.runs.push(run);
        let over = self.runs.len().saturating_sub(RUNS_KEPT);
        let from = usize::from(keep_first);
        self.runs.drain(from..from + over);
    }

    /// What a run is told: its number, the task, and where to put the result.
    pub fn told(&self) -> String {
        if self.every == Every::Event {
            return self.told_by(None, "");
        }
        self.told_as(&self.said().to_lowercase(), "")
    }

    /// What a run by `event` is told: its mark names the event, and the
    /// event follows the task in a frame of tag id `frame` ([`crate::trigger::framed`]).
    /// No event: a run by hand, told so.
    pub fn told_by(&self, event: Option<&GithubEvent>, frame: &str) -> String {
        match event {
            Some(e) => self.told_as(&e.said(), &format!("\n\n{}", crate::trigger::framed(e, frame))),
            None => self.told_as(&self.said().to_lowercase(), words::events::no_event()),
        }
    }

    fn told_as(&self, mark: &str, after: &str) -> String {
        let n = self.runs.iter().filter(|r| !r.skipped).count();
        let mut text = format!("{}\n{}{after}", words::run_mark(n, mark), self.prompt.trim());
        match &self.output {
            Output::Dialog => {}
            Output::Append { path } => text.push_str(&words::append_to(path)),
            Output::NewFile { dir } => text.push_str(&words::new_file_in(dir)),
        }
        text
    }

    /// Whether an event of `key` was taken already; if not, it is now.
    pub fn saw(&mut self, key: &str) -> bool {
        if self.seen.iter().any(|k| k == key) {
            return true;
        }
        self.seen.push(key.to_string());
        let over = self.seen.len().saturating_sub(SEEN_KEPT);
        self.seen.drain(..over);
        false
    }

    /// `event` waits for the next run, in place of one of its group; the
    /// oldest goes past [`WAITING_MAX`] (returned, to be logged). The one
    /// that went was never run, so it is no longer seen: delivered again,
    /// it waits again.
    pub fn wait(&mut self, event: GithubEvent) -> Option<GithubEvent> {
        let group = event.group();
        self.waiting.retain(|e| e.group() != group);
        self.waiting.push(event);
        let dropped = (self.waiting.len() > WAITING_MAX).then(|| self.waiting.remove(0))?;
        let key = dropped.key();
        self.seen.retain(|k| *k != key);
        Some(dropped)
    }

    /// The event the next run is by, if one waits.
    pub fn next_event(&mut self) -> Option<GithubEvent> {
        (!self.waiting.is_empty()).then(|| self.waiting.remove(0))
    }

    /// What a task by event made in the window is told first in place of
    /// its task: that work waits for an event, so it is not done now.
    /// `None`: a task by the clock, whose first message is its first run.
    pub fn setup(&self) -> Option<String> {
        let on: Vec<String> = self.on.iter().map(|t| lower_first(&t.said())).collect();
        (self.every == Every::Event).then(|| words::events::setup(&on.join(", "), &self.prompt))
    }

    /// Whether this task runs by `event`.
    pub fn waits_for(&self, event: &GithubEvent) -> bool {
        self.every == Every::Event && !self.paused && self.on.iter().any(|t| t.accepts(event))
    }
}

/// «Новый PR» → «новый PR»: a trigger's words inside a line.
fn lower_first(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

/// The first time after `after` that `every` (one with a time of day) runs.
fn next_time(every: Every, after: Moment, zone: &dyn Zone) -> Moment {
    let after = zone::at(zone, after.to_utc());
    let Some(at) = every.at() else { return after };
    let time = civil::time((at / 60 % 24) as i8, (at % 60) as i8, 0, 0);
    let mut day: civil::Date = after.naive_local().date();
    for _ in 0..15 {
        let t = day.to_datetime(time);
        let fits = match every {
            Every::Weekdays { .. } => zone::from_monday(day.weekday()) < 5,
            Every::Week { day: d, .. } => zone::from_monday(day.weekday()) == d % 7,
            _ => true,
        };
        if fits {
            let next = zone::moment(zone, t);
            // By the real moment, not by what the clock reads: in a repeated
            // hour the slot is its first occurrence, though the clock reads an
            // earlier time again in the second pass; in a skipped hour it is as
            // long after the jump, though the clock reads a later time by then.
            if next > after {
                return next;
            }
        }
        day = day.tomorrow().unwrap_or(day);
    }
    after
}

#[cfg(test)]
mod tests {
    use super::*;
    use zone::CentralEurope;

    /// A time on a clock in Central Europe.
    fn t(s: &str) -> Moment {
        zone::moment(&CentralEurope, civil::DateTime::strptime("%Y-%m-%d %H:%M", s).unwrap())
    }

    impl Repeat {
        /// [`Repeat::next`] in Central Europe.
        fn next_ce(&self, last: Option<(Moment, Option<Moment>)>, now: Moment) -> Option<Moment> {
            self.next(last, now, &CentralEurope)
        }
    }

    #[test]
    fn every_few_hours_counts_from_the_last_start() {
        let r = Repeat::new(Every::Hours { n: 2 }, "x");
        assert_eq!(r.every.said(), "Каждые 2 ч");
        assert_eq!(r.next_ce(None, t("2026-10-30 10:00")), Some(t("2026-10-30 10:00")));
        assert_eq!(r.next_ce(Some((t("2026-10-30 10:00"), Some(t("2026-10-30 10:20")))), t("2026-10-30 10:30")), Some(t("2026-10-30 12:00")));
        let json = serde_json::to_string(&r.every).unwrap();
        assert_eq!(serde_json::from_str::<Every>(&json).unwrap(), Every::Hours { n: 2 }, "{json}");
    }

    #[test]
    fn hourly_runs_an_hour_after_the_last_start_within_its_hours() {
        let mut r = Repeat::new(Every::Hour, "x");
        assert_eq!(r.next_ce(None, t("2026-10-30 10:00")), Some(t("2026-10-30 10:00")), "never ran: now");
        assert_eq!(r.next_ce(Some((t("2026-10-30 10:00"), Some(t("2026-10-30 10:20")))), t("2026-10-30 10:30")), Some(t("2026-10-30 11:00")));
        assert_eq!(r.next_ce(Some((t("2026-10-30 10:00"), None)), t("2026-10-30 10:30")), None, "a run goes on");
        r.hours = Some(Hours { from: 9, to: 23 });
        assert_eq!(r.next_ce(Some((t("2026-10-30 22:10"), Some(t("2026-10-30 22:30")))), t("2026-10-30 22:40")), Some(t("2026-10-31 09:00")), "after hours: next morning");
        r.hours = Some(Hours { from: 22, to: 6 });
        assert_eq!(r.next_ce(None, t("2026-10-30 12:00")), Some(t("2026-10-30 22:00")), "a night window");
        assert_eq!(r.next_ce(None, t("2026-10-31 02:00")), Some(t("2026-10-31 02:00")));
        r.paused = true;
        assert_eq!(r.next_ce(None, t("2026-10-30 12:00")), None);
    }

    #[test]
    fn a_time_of_day_runs_at_it_once_even_when_missed() {
        let r = Repeat::new(Every::Day { at: 3 * 60 }, "x");
        assert_eq!(r.next_ce(None, t("2026-10-30 10:00")), Some(t("2026-10-31 03:00")));
        assert_eq!(r.next_ce(None, t("2026-10-30 02:00")), Some(t("2026-10-30 03:00")));
        let ran = Some((t("2026-10-30 03:00"), Some(t("2026-10-30 03:20"))));
        assert_eq!(r.next_ce(ran, t("2026-10-30 10:00")), Some(t("2026-10-31 03:00")));
        assert_eq!(r.next_ce(ran, t("2026-11-02 10:00")), Some(t("2026-11-02 10:00")), "missed days: once, now");
        // 2026-10-30 is a Friday.
        let w = Repeat::new(Every::Weekdays { at: 9 * 60 }, "x");
        assert_eq!(w.next_ce(Some((t("2026-10-30 09:00"), Some(t("2026-10-30 09:05")))), t("2026-10-30 12:00")), Some(t("2026-11-02 09:00")), "Friday → Monday");
        let mon = Repeat::new(Every::Week { day: 0, at: 9 * 60 }, "x");
        assert_eq!(mon.next_ce(None, t("2026-10-30 12:00")), Some(t("2026-11-02 09:00")));
    }

    #[test]
    fn a_new_daily_schedule_uses_only_the_first_pass_of_the_repeated_hour() {
        let daily = Repeat::new(Every::Day { at: 2 * 60 + 30 }, "x");
        let first = t("2026-10-25 02:30");
        let before_first = first - SignedDuration::from_mins(1);
        let before_second = zone::at(&CentralEurope, before_first.to_utc() + SignedDuration::from_hours(1));
        assert_eq!(daily.next_ce(None, before_first), Some(first));
        assert_eq!(daily.next_ce(None, before_second), Some(t("2026-10-26 02:30")), "the first pass has already gone");
    }

    /// 25.10.2026 and 28.03.2027 are Sundays: a weekly slot in the hour that
    /// comes twice or not at all is found as a daily one is.
    #[test]
    fn a_new_weekly_schedule_in_a_changed_hour_is_found_by_the_real_moment() {
        let weekly = Repeat::new(Every::Week { day: 6, at: 2 * 60 + 30 }, "x");
        let first = t("2026-10-25 02:30");
        let second_pass = zone::at(&CentralEurope, (first - SignedDuration::from_mins(10)).to_utc() + SignedDuration::from_hours(1));
        assert_eq!(second_pass.to_rfc3339(), "2026-10-25T02:20:00+01:00");
        assert_eq!(weekly.next_ce(None, first - SignedDuration::from_mins(10)), Some(first), "before the first pass: that one");
        assert_eq!(weekly.next_ce(None, second_pass), Some(t("2026-11-01 02:30")), "the first pass has gone: next Sunday, not at once");
        // The skipped hour: 02:30 is 03:30 that day, still ahead at 03:10.
        assert_eq!(weekly.next_ce(None, t("2027-03-28 03:10")), Some(t("2027-03-28 03:30")), "that day, not a week late");
        let weekdays = Repeat::new(Every::Weekdays { at: 2 * 60 + 30 }, "x");
        assert_eq!(weekdays.next_ce(None, t("2027-03-28 03:10")), Some(t("2027-03-29 02:30")), "Sunday is no weekday");
    }

    #[test]
    fn a_run_started_a_moment_before_its_time_is_that_times_run() {
        // 06.11: the 09:00 run was written as 08:59:59.999 and ran again when it ended (#818).
        let r = Repeat::new(Every::Day { at: 9 * 60 }, "x");
        let early = t("2026-11-06 09:00") - SignedDuration::from_millis(1);
        assert_eq!(r.next_ce(Some((early, Some(t("2026-11-06 09:38")))), t("2026-11-06 09:38")), Some(t("2026-11-07 09:00")));
        let w = Repeat::new(Every::Weekdays { at: 9 * 60 }, "x");
        assert_eq!(w.next_ce(Some((early, Some(t("2026-11-06 09:38")))), t("2026-11-06 09:38")), Some(t("2026-11-09 09:00")), "Friday → Monday");
        // Run by hand two minutes before its time: the time still comes.
        let by_hand = t("2026-11-06 08:58");
        assert_eq!(r.next_ce(Some((by_hand, Some(t("2026-11-06 08:59")))), t("2026-11-06 08:59")), Some(t("2026-11-06 09:00")));
    }

    #[test]
    fn a_loop_runs_when_the_last_is_over_and_waits_after_one_that_broke_off() {
        let r = Repeat::new(Every::Loop, "x");
        assert_eq!(r.next_ce(Some((t("2026-10-30 10:00"), Some(t("2026-10-30 10:30")))), t("2026-10-30 10:30")), Some(t("2026-10-30 10:30")));
        let broke = Some((t("2026-10-30 10:00"), Some(t("2026-10-30 10:00") + SignedDuration::from_secs(20))));
        assert_eq!(r.next_ce(broke, t("2026-10-30 10:01")).map(|x| x.naive_local().minute()), Some(10), "ten minutes after it broke off");
    }

    #[test]
    fn skips_keep_a_legacy_active_run_until_it_ends() {
        let start = t("2026-10-30 10:00");
        let saved = format!(r#"{{"every":"hour","prompt":"x","runs":[{{"started":{}}}]}}"#, zone::kept(start).0);
        let mut r: Repeat = serde_json::from_str(&saved).unwrap();
        let mut at = start;
        for _ in 0..=RUNS_KEPT {
            at += SignedDuration::from_hours(1);
            assert_eq!(r.next_skip(&CentralEurope), Some(at));
            r.skipped(at);
        }
        assert_eq!(r.runs.len(), RUNS_KEPT);
        assert_eq!(r.last().unwrap().off, None);
        assert_eq!(r.last().unwrap().start_at(&CentralEurope), start);
        r.ended(at);
        assert_eq!(r.last().unwrap().end_at(&CentralEurope), Some(at));
    }

    #[test]
    fn runs_are_kept_up_to_a_limit_and_a_run_is_told_its_number_and_output() {
        let mut r = Repeat::new(Every::Hour, "Найди баги.");
        let at = |i: i64| t("2026-10-30 10:00") + SignedDuration::from_mins(i);
        for i in 0..25 {
            r.started(at(i));
            r.ended(at(i + 1));
        }
        r.skipped(at(100));
        assert_eq!(r.runs.len(), RUNS_KEPT);
        assert_eq!(r.last().unwrap().start_at(&CentralEurope), at(24));
        r.output = Output::Append { path: "~/f.md".into() };
        let told = r.told();
        assert!(told.starts_with("[повтор · запуск 19 · каждый час]\nНайди баги."), "{told}");
        assert!(told.contains("допиши в конец файла ~/f.md"));
        assert_eq!(Every::Week { day: 0, at: 570 }.said(), "По понедельникам в 09:30");
        let json = serde_json::to_string(&Repeat::new(Every::Day { at: 180 }, "x")).unwrap();
        assert_eq!(json, r#"{"every":{"day":{"at":180}},"prompt":"x"}"#);
        assert_eq!(serde_json::from_str::<Repeat>(&json).unwrap(), Repeat::new(Every::Day { at: 180 }, "x"));
    }

    #[test]
    fn a_time_of_day_stays_on_the_clock_and_hours_are_real_across_a_change_of_time() {
        // #1748: in Central Europe the clock goes back an hour at 03:00 on 25.10.2026 and on at 02:00 on 28.03.2027.
        let day = Repeat::new(Every::Day { at: 9 * 60 }, "x");
        let ran = |s: &str| Some((t(s), Some(t(s) + SignedDuration::from_mins(5))));
        let next = day.next_ce(ran("2026-10-24 09:00"), t("2026-10-24 09:05")).unwrap();
        assert_eq!(next.to_rfc3339(), "2026-10-25T09:00:00+01:00");
        assert_eq!((next - t("2026-10-24 09:00")).as_hours(), 25);
        let next = day.next_ce(ran("2027-03-27 09:00"), t("2027-03-27 09:05")).unwrap();
        assert_eq!(next.to_rfc3339(), "2027-03-28T09:00:00+02:00");
        assert_eq!((next - t("2027-03-27 09:00")).as_hours(), 23);
        // Hourly through the hour that comes twice: 02:30 summer, 02:30 winter, 03:30.
        let hour = Repeat::new(Every::Hour, "x");
        let first = t("2026-10-25 02:30");
        let second = hour.next_ce(Some((first, Some(first + SignedDuration::from_mins(5)))), first + SignedDuration::from_mins(5)).unwrap();
        assert_eq!(second.to_rfc3339(), "2026-10-25T02:30:00+01:00");
        let mut r = hour.clone();
        r.started(second);
        r.ended(second + SignedDuration::from_mins(5));
        let run = r.last().unwrap();
        let third = r.next_ce(Some((run.start_at(&CentralEurope), run.end_at(&CentralEurope))), second + SignedDuration::from_mins(5)).unwrap();
        assert_eq!(third.to_rfc3339(), "2026-10-25T03:30:00+01:00", "kept with its offset: the second 02:30, not the first");
        // A time of day in the hour skipped in spring: as long after the jump.
        let early = Repeat::new(Every::Day { at: 2 * 60 + 30 }, "x");
        assert_eq!(early.next_ce(ran("2027-03-27 02:30"), t("2027-03-27 03:00")).unwrap().to_rfc3339(), "2027-03-28T03:30:00+02:00");
    }

    #[test]
    fn a_run_across_a_change_of_time_lasts_as_long_as_it_went_and_old_runs_still_read() {
        let mut r = Repeat::new(Every::Day { at: 2 * 60 }, "x");
        r.started(t("2026-10-25 02:00"));
        r.ended(zone::at(&CentralEurope, (t("2026-10-25 02:00") + SignedDuration::from_mins(90)).to_utc()));
        let run = r.last().unwrap();
        assert_eq!((run.started, run.ended.map(|e| e - run.started)), (zone::kept(t("2026-10-25 02:00")).0, Some(30 * 60_000)), "the clock read 02:00 → 02:30");
        assert_eq!(run.lasted(), Some(90 * 60_000), "it went an hour and a half");
        assert_eq!(run.start_ms(), Some(t("2026-10-25 02:00").timestamp_millis()));
        // Kept before #1748: no offsets, read as before.
        let old: Run = serde_json::from_str(r#"{"started":1000,"ended":61000}"#).unwrap();
        assert_eq!((old.off, old.start_ms(), old.lasted()), (None, None, Some(60_000)));
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"started":1000,"ended":61000}"#, "written back as it was");
    }

    fn pr(number: u64) -> GithubEvent {
        GithubEvent { kind: crate::trigger::Kind::PullOpened, repo: "snemesh/navision-source".into(), number, title: "Fix".into(), ..Default::default() }
    }

    #[test]
    fn a_task_by_event_runs_only_when_one_waits_and_once_per_key() {
        let mut r = Repeat::new(Every::Event, "Посмотри PR.");
        r.on = vec![Trigger::PullOpened, Trigger::CiFailed];
        assert_eq!(r.said(), "По событию: новый PR, упал CI на main");
        assert_eq!(r.next_ce(None, t("2026-11-06 10:00")), None, "no event: no run, whatever the clock");
        assert!(r.waits_for(&pr(812)));
        assert!(!r.saw(&pr(812).key()));
        assert!(r.saw(&pr(812).key()), "delivered again: taken already");
        r.wait(pr(812));
        assert_eq!(r.next_ce(None, t("2026-11-06 10:00")), Some(t("2026-11-06 10:00")));
        assert_eq!(r.next_ce(Some((t("2026-11-06 09:00"), None)), t("2026-11-06 10:00")), None, "a run goes on");
        r.paused = true;
        assert!(!r.waits_for(&pr(813)) && r.next_ce(None, t("2026-11-06 10:00")).is_none());
        for i in 0..SEEN_KEPT + 5 {
            r.saw(&format!("k{i}"));
        }
        assert_eq!(r.seen.len(), SEEN_KEPT);
    }

    #[test]
    fn events_waiting_are_bounded_and_one_per_group_and_a_run_is_told_its_event_framed() {
        let mut r = Repeat::new(Every::Event, "Посмотри PR.");
        let ci = |n| GithubEvent { kind: crate::trigger::Kind::CiFailed, number: n, workflow: "CI".into(), ..Default::default() };
        r.wait(ci(1));
        assert!(!r.saw(&pr(812).key()));
        r.wait(pr(812));
        r.wait(ci(2));
        assert_eq!(r.waiting.iter().map(|e| e.number).collect::<Vec<_>>(), [812, 2], "the latest failure stands for the first");
        for n in 0..WAITING_MAX as u64 - 1 {
            r.wait(pr(900 + n));
        }
        assert_eq!(r.waiting.len(), WAITING_MAX);
        assert_eq!(r.waiting[0].number, 2, "the oldest went");
        // Dropped unrun, PR #812 is no longer taken: delivered again, it waits.
        assert!(!r.saw(&pr(812).key()), "a dropped event is not seen: {:?}", r.seen);
        let event = r.next_event().unwrap();
        r.started(t("2026-11-06 10:00"));
        let told = r.told_by(Some(&event), "f00");
        assert!(told.starts_with("[повтор · запуск 1 · упал CI]\nПосмотри PR.\n\n<github-event-f00>"), "{told}");
        assert!(r.told().contains("вручную, без события"), "run by hand: {}", r.told());
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Repeat>(&json).unwrap(), r);
        assert_eq!(serde_json::to_string(&Every::Event).unwrap(), r#""event""#);
        r.on = vec![Trigger::PullOpened];
        let setup = r.setup().unwrap();
        assert!(setup.contains("(новый PR)") && setup.contains("Посмотри PR.") && setup.contains("ничего не делай"), "{setup}");
        assert_eq!(Repeat::new(Every::Hour, "x").setup(), None, "a task by the clock runs its first message");
    }
}
