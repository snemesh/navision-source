// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A task that repeats, as the window shows and sets it
//! ([`nova_agent::repeat`]): its schedule in words for the chat's header,
//! the choices of its settings panel (how often, at what time, in which
//! hours, where the result goes besides the chat), its last runs in words,
//! and the changes the user makes there. A change is the service's at
//! once, as the system's Settings, with no «Сохранить»: the window shows
//! it before the service's list says so. A task may run by GitHub events
//! instead ([`Every::Event`]): the panel switches which (`TRIGGERS`).

use crate::io::Req;
use crate::words::repeat as w;
use crate::BrainApp;
pub use nova_agent::repeat::{Every, Hours, Output, Repeat, Run, SOURCE};
pub use nova_agent::trigger::Trigger;
use nova_agent::wire::{Item, Request, SessionInfo};
use nova_agent::words::RUN;

/// Which of the settings panel's choices is open under its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Every,
    Day,
    At,
    Hours,
    Save,
}

/// The settings panel's state: the choice open in it.
#[derive(Debug, Default)]
pub struct RepeatPanel {
    pub pick: Option<Pick>,
    /// How far the panel is scrolled.
    pub offset: f32,
    /// How often the next new chat repeats («Повторять» under the
    /// composer); with one it starts as a task of the dispatcher.
    pub new: Option<Every>,
}

/// How often, as the panel offers it: its words, what it means, and the
/// schedule (`None`: not repeating). A time of day comes from the one in
/// force, else [`MORNING`].
pub fn everies(now: Option<&Repeat>) -> Vec<(&'static str, String, Option<Every>)> {
    let at = now.and_then(|r| r.every.at()).unwrap_or(MORNING);
    let hours = now.and_then(|r| r.hours).map_or_else(|| w::round_the_clock().to_string(), |h| capital(&h.said()));
    // A weekly one keeps its day; a new one starts on Monday (the day is chosen under «День»).
    let day = match now.map(|r| r.every) {
        Some(Every::Week { day, .. }) => day,
        _ => 0,
    };
    let week = Every::Week { day, at };
    let mut out = vec![
        (w::no_repeat(), w::when_told().to_string(), None),
        (w::hourly(), hours, Some(Every::Hour)),
        (w::daily(), w::at(&clock(at)), Some(Every::Day { at })),
        (w::on_weekdays(), w::weekdays_at(&clock(at)), Some(Every::Weekdays { at })),
        (w::weekly(), week.said(), Some(week)),
        (w::nonstop(), w::after_last().to_string(), Some(Every::Loop)),
        (w::by_event(), w::by_event_sub().to_string(), Some(Every::Event)),
    ];
    // Every few hours, as the dispatcher set it: kept on the list while in force.
    if let Some(few @ Every::Hours { .. }) = now.map(|r| r.every) {
        out.insert(2, (w::every_few_hours(), few.said(), Some(few)));
    }
    out
}

/// The events a task can run by, as the panel offers them; a task waits
/// for any of those switched on ([`Repeat::on`]).
pub fn triggers() -> [Trigger; 3] {
    [Trigger::CiFailed, Trigger::PullOpened, Trigger::Issue { label: Some("bug".into()) }]
}

/// A new schedule `every` for a task told `prompt`: one by event waits for
/// CI failing on main until the user switches on others.
pub fn fresh(every: Every, prompt: impl Into<String>) -> Repeat {
    let mut r = Repeat::new(every, prompt);
    if every == Every::Event {
        r.on = vec![Trigger::CiFailed];
    }
    r
}

/// The days of the week offered for «Раз в неделю», Monday first, as
/// [`Every::Week`] counts them.
pub fn days() -> [&'static str; 7] {
    [w::mon(), w::tue(), w::wed(), w::thu(), w::fri(), w::sat(), w::sun()]
}

/// The times of day offered.
pub const TIMES: [u16; 8] = [3 * 60, 6 * 60, 8 * 60, 9 * 60, 12 * 60, 18 * 60, 21 * 60, 23 * 60];

/// The hours offered for «каждый час» and «без остановки».
pub const HOURS: [Option<(u8, u8)>; 5] = [None, Some((9, 18)), Some((9, 23)), Some((8, 20)), Some((22, 7))];

/// A time of day when none was chosen.
const MORNING: u16 = 9 * 60;

/// «03:00».
pub fn clock(at: u16) -> String {
    format!("{:02}:{:02}", at / 60 % 24, at % 60)
}

/// The hours in words: «Круглые сутки», «С 9 до 18».
pub fn hours_said(h: Option<Hours>) -> String {
    h.map_or_else(|| w::round_the_clock().to_string(), |h| capital(&h.said()))
}

/// Where the result goes, in words.
pub fn output_said(o: &Output) -> &'static str {
    match o {
        Output::Dialog => w::in_dialog(),
        Output::Append { .. } => w::append(),
        Output::NewFile { .. } => w::new_file(),
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// A run in words, newest first: when («Сегодня 22:00») and how it went
/// («14 мин», «идёт 6 мин», «пропущен: прошлый ещё шёл»). `now`: the local
/// wall clock as the runs keep it (ms), for the day; `real`: the same
/// moment in Unix ms, for how long a run goes — what the clock reads jumps
/// an hour when it changes to or from summer time (#1748).
pub fn runs_said(r: &Repeat, now: i64, real: i64) -> Vec<(String, String)> {
    // By event: which one («Сегодня 14:16 · PR #812»).
    let when_by = |run: &Run| match &run.by {
        Some(by) => format!("{} · {by}", when(run.started, now)),
        None => when(run.started, now),
    };
    r.runs.iter().rev().map(|run| (when_by(run), how(run, now, real))).collect()
}

fn when(at: i64, now: i64) -> String {
    const DAY: i64 = 86_400_000;
    let (day, today) = (at.div_euclid(DAY), now.div_euclid(DAY));
    let min = at.rem_euclid(DAY) / 60_000;
    let time = clock(min as u16);
    match today - day {
        0 => w::today(&time),
        1 => w::yesterday(&time),
        _ => {
            let date = day_month(day);
            format!("{date} {time}")
        }
    }
}

/// «28.10» of day `day` since 1970 (the civil calendar, as Howard Hinnant's).
fn day_month(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{d:02}.{m:02}")
}

fn how(run: &Run, now: i64, real: i64) -> String {
    match run.lasted() {
        _ if run.skipped => w::skipped().into(),
        // Kept before #1748 without its offset: as the clock read it.
        None => w::running(&lasted(run.start_ms().map_or(now - run.started, |start| real - start))),
        Some(ms) => lasted(ms),
    }
}

/// «23 с», «6 мин», «1 ч 25 мин»: a run of seconds is not called a minute.
fn lasted(ms: i64) -> String {
    let s = (ms / 1000).max(1);
    if s < 60 {
        w::seconds(s)
    } else if s < 3600 {
        w::minutes(s / 60)
    } else if s % 3600 < 60 {
        w::hours(s / 3600)
    } else {
        w::hours_minutes(s / 3600, s % 3600 / 60)
    }
}

/// What a run's message in the journal says: «Запуск 7», from its first
/// line «[повтор · запуск 7 · …]».
pub fn run_mark(text: &str) -> Option<String> {
    let head = text.lines().next()?.trim().strip_prefix('[')?.strip_suffix(']')?;
    let n = head.split(" · ").find_map(|p| RUN.every().iter().find_map(|w| p.strip_prefix(w)?.strip_prefix(' ')))?;
    Some(w::run(n))
}

/// The event a run's message was by: «PR #812» from «[повтор · запуск 3 ·
/// PR #812]», when the message tells one (its `<github-event-…>` frame).
pub fn run_event(text: &str) -> Option<String> {
    if !text.contains("<github-event-") {
        return None;
    }
    let head = text.lines().next()?.trim().strip_prefix('[')?.strip_suffix(']')?;
    head.split(" · ").nth(2).map(str::to_string)
}

/// Where a result goes by default: a file or folder named as the task,
/// in its folder.
fn default_place(s: &SessionInfo, file: bool) -> String {
    let name: String = crate::title::shown(&s.title).chars().map(|c| if c == '/' { '-' } else { c }).collect();
    let name = if name.trim().is_empty() { w::task_file(s.id) } else { name.trim().to_string() };
    let cwd = s.cwd.trim_end_matches('/');
    if file { format!("{cwd}/{name}.md") } else { format!("{cwd}/{name}") }
}

impl BrainApp {
    /// The shown chat, any but a dispatcher: every chat can be made to
    /// repeat. The settings panel is about it.
    pub fn shown_task(&self) -> Option<&SessionInfo> {
        self.current_info().filter(|s| s.role != nova_agent::wire::Role::Dispatcher)
    }

    /// The shown chat's schedule.
    pub fn shown_repeat(&self) -> Option<&Repeat> {
        self.current_info().and_then(|s| s.repeat.as_ref())
    }

    /// Open or close a choice of the settings panel.
    pub fn repeat_pick(&mut self, pick: Pick) {
        self.repeat.pick = if self.repeat.pick == Some(pick) { None } else { Some(pick) };
    }

    /// The shown task repeats on `every` (`None`: no more), its other
    /// settings kept; a task that did not repeat is told again what it was
    /// first asked.
    pub fn set_every(&mut self, every: Option<Every>) {
        self.repeat.pick = None;
        let Some(s) = self.shown_task() else { return };
        let repeat = match (every, s.repeat.clone()) {
            (None, _) => None,
            (Some(every), Some(mut r)) => {
                r.every = every;
                if every == Every::Event && r.on.is_empty() {
                    r.on = fresh(every, "").on;
                }
                Some(r)
            }
            (Some(every), None) => Some(fresh(every, self.first_ask())),
        };
        self.send_repeat(repeat);
    }

    /// The time of day of a schedule that has one.
    pub fn set_at(&mut self, at: u16) {
        self.repeat.pick = None;
        self.change_repeat(|r| {
            r.every = match r.every {
                Every::Day { .. } => Every::Day { at },
                Every::Weekdays { .. } => Every::Weekdays { at },
                Every::Week { day, .. } => Every::Week { day, at },
                other => other,
            }
        });
    }

    /// The day of a weekly schedule: 0 Monday … 6 Sunday.
    pub fn set_day(&mut self, day: u8) {
        self.repeat.pick = None;
        self.change_repeat(|r| {
            if let Every::Week { at, .. } = r.every {
                r.every = Every::Week { day: day % 7, at };
            }
        });
    }

    pub fn set_hours(&mut self, hours: Option<(u8, u8)>) {
        self.repeat.pick = None;
        self.change_repeat(|r| r.hours = hours.map(|(from, to)| Hours { from, to }));
    }

    /// Switch the `i`th of [`triggers`] on or off for the shown task.
    pub fn toggle_trigger(&mut self, i: usize) {
        let Some(trigger) = triggers().into_iter().nth(i) else { return };
        self.change_repeat(|r| {
            if let Some(at) = r.on.iter().position(|t| *t == trigger) {
                r.on.remove(at);
            } else {
                r.on.push(trigger);
            }
        });
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.change_repeat(|r| r.paused = paused);
    }

    /// Where the result goes: 0 only the chat, 1 appended to a file, 2 a
    /// new file in a folder (named as the task, in its folder).
    pub fn set_output(&mut self, which: usize) {
        self.repeat.pick = None;
        let Some(s) = self.shown_task() else { return };
        let output = match which {
            1 => Output::Append { path: default_place(s, true) },
            2 => Output::NewFile { dir: default_place(s, false) },
            _ => Output::Dialog,
        };
        self.change_repeat(|r| {
            if std::mem::discriminant(&r.output) != std::mem::discriminant(&output) {
                r.output = output;
            }
        });
    }

    /// The next new chat repeats on `every` (`None`: an ordinary chat).
    pub fn set_new_repeat(&mut self, every: Option<Every>) {
        self.repeat.new = every;
        self.menu.open = false;
    }

    /// «Запустить сейчас».
    pub fn run_repeat_now(&mut self) {
        if let Some(id) = self.shown_task().filter(|s| s.repeat.is_some()).map(|s| s.id) {
            self.ask(Req::Plain(Request::RunNow { id }));
        }
    }

    fn change_repeat(&mut self, f: impl FnOnce(&mut Repeat)) {
        let Some(mut r) = self.shown_repeat().cloned() else { return };
        f(&mut r);
        self.send_repeat(Some(r));
    }

    /// The shown task's schedule is `repeat`: shown at once, sent.
    fn send_repeat(&mut self, repeat: Option<Repeat>) {
        let Some(id) = self.shown_task().map(|s| s.id) else { return };
        if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
            s.repeat = repeat.clone();
        }
        self.ask(Req::Plain(Request::Repeat { id, repeat }));
    }

    /// What the shown chat was first asked by the user: the task a run tells again.
    fn first_ask(&self) -> String {
        let said = self.transcript.iter().find_map(|e| match &e.item {
            Item::User { text, source: None, .. } if !text.trim().is_empty() => Some(nova_agent::said::words(text).trim().to_string()),
            _ => None,
        });
        said.unwrap_or_else(|| self.current_info().map(|s| s.title.clone()).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::{Entry, Role};

    fn task(a: &mut BrainApp) {
        let mut s = a.sessions.first().cloned().unwrap_or_else(|| serde_json::from_value(serde_json::json!({ "id": 7, "provider": "claude", "cwd": "/home/u/p", "state": "idle", "title": "Искать баги" })).unwrap());
        s.id = 7;
        s.parent = Some(1);
        s.role = Role::Chat;
        a.sessions = vec![s];
    }

    #[test]
    fn a_task_set_to_repeat_runs_what_it_was_first_asked_and_keeps_the_rest_on_change() {
        let mut a = crate::tests::app();
        task(&mut a);
        a.on_entry(7, Entry { seq: 1, at: 0, item: Item::user("Найди баги в nova-files.") });
        a.set_every(Some(Every::Hour));
        assert_eq!(a.shown_repeat().map(|r| (r.every, r.prompt.as_str())), Some((Every::Hour, "Найди баги в nova-files.")));
        a.set_hours(Some((9, 18)));
        a.set_paused(true);
        a.set_every(Some(Every::Day { at: 180 }));
        a.set_at(21 * 60);
        let r = a.shown_repeat().unwrap();
        assert_eq!((r.every, r.hours, r.paused), (Every::Day { at: 21 * 60 }, Some(Hours { from: 9, to: 18 }), true));
        a.set_output(1);
        assert_eq!(a.shown_repeat().unwrap().output, Output::Append { path: "/home/u/p/Искать баги.md".into() });
        a.set_output(1);
        assert_eq!(a.shown_repeat().unwrap().output, Output::Append { path: "/home/u/p/Искать баги.md".into() }, "a path kept");
        a.set_every(None);
        assert_eq!(a.shown_repeat(), None);
    }

    #[test]
    fn a_new_chat_set_to_repeat_starts_under_the_dispatcher_once() {
        let mut a = crate::tests::app();
        task(&mut a);
        a.sessions[0].role = Role::Dispatcher;
        a.sessions[0].parent = None;
        a.current = None;
        a.toggle_chip(crate::models::Chip::Repeat);
        a.set_new_repeat(Some(Every::Hour));
        assert!(!a.menu.open, "a pick closes the menu");
        assert_eq!(a.own_dispatcher(), Some(7));
        a.composer.draft.paste("Ищи баги");
        a.send();
        assert_eq!(a.repeat.new, None, "the next new chat is an ordinary one again");
    }

    #[test]
    fn a_task_set_to_run_by_event_waits_for_ci_first_and_switches_the_rest() {
        let mut a = crate::tests::app();
        task(&mut a);
        a.set_every(Some(Every::Event));
        assert_eq!(a.shown_repeat().map(|r| (r.every, r.on.clone())), Some((Every::Event, vec![Trigger::CiFailed])));
        a.toggle_trigger(2);
        a.toggle_trigger(0);
        assert_eq!(a.shown_repeat().unwrap().on, [Trigger::Issue { label: Some("bug".into()) }]);
        assert_eq!(a.shown_repeat().unwrap().said(), "По событию: issue с меткой bug");
        a.set_every(Some(Every::Hour));
        a.set_every(Some(Every::Event));
        assert_eq!(a.shown_repeat().unwrap().on.len(), 1, "what was switched on stays");
    }

    #[test]
    fn any_chat_can_repeat_but_a_dispatcher() {
        let mut a = crate::tests::app();
        task(&mut a);
        a.sessions[0].parent = None;
        a.set_every(Some(Every::Hour));
        assert_eq!(a.shown_repeat().map(|r| r.every), Some(Every::Hour), "a chat of the user's own");
        a.sessions[0].role = Role::Dispatcher;
        assert!(a.shown_task().is_none());
    }

    #[test]
    fn runs_and_marks_read_as_words() {
        const DAY: i64 = 86_400_000;
        let today = 20_757 * DAY; // 2026-10-31
        let mut r = Repeat::new(Every::Hour, "x");
        r.runs = vec![
            Run { started: today - 2 * DAY + 23 * 3_600_000, ended: Some(today - 2 * DAY + 23 * 3_600_000 + 1_200_000), ..Run::default() },
            Run { started: today + 20 * 3_600_000, ended: Some(today + 20 * 3_600_000), skipped: true, ..Run::default() },
            Run { started: today + 22 * 3_600_000, ended: None, ..Run::default() },
        ];
        let said = runs_said(&r, today + 22 * 3_600_000 + 6 * 60_000, 0);
        assert_eq!(said[0], ("Сегодня 22:00".to_string(), "Идёт 6 мин".to_string()));
        assert_eq!(said[1].1, "Пропущен: прошлый ещё шёл");
        assert_eq!(said[2], ("29.10 23:00".to_string(), "20 мин".to_string()));
        r.runs[2].by = Some("PR #812".into());
        assert_eq!(runs_said(&r, today + 22 * 3_600_000, 0).first().map(|s| s.0.as_str()), Some("Сегодня 22:00 · PR #812"), "a run by event names it");
        // #1748: kept with offsets, a run lasts as long as it went, across a change of time too.
        let (hour, min) = (3_600_000, 60_000);
        r.runs = vec![
            Run { started: today + 2 * hour, off: Some(7200), ended: Some(today + 2 * hour + 30 * min), end_off: Some(3600), ..Run::default() },
            Run { started: today + 22 * hour, off: Some(3600), ..Run::default() },
        ];
        let said = runs_said(&r, today + 22 * hour + 6 * min, today + 21 * hour + 6 * min);
        assert_eq!(said[0].1, "Идёт 6 мин");
        assert_eq!(said[1], ("Сегодня 02:00".to_string(), "1 ч 30 мин".to_string()), "02:00 summer → 02:30 winter");
        assert_eq!([1_200, 23_000, 59_999, 60_000, 3_600_000, 5_115_000].map(lasted), ["1 с", "23 с", "59 с", "1 мин", "1 ч", "1 ч 25 мин"]);
        assert_eq!(run_mark("[повтор · запуск 7 · каждый час]\nНайди баги."), Some("Запуск 7".into()));
        assert_eq!(run_mark("просто текст"), None);
        assert_eq!(run_event("[повтор · запуск 3 · PR #812]\nПосмотри.\n\n<github-event-ab>\n…"), Some("PR #812".into()));
        assert_eq!(run_event("[повтор · запуск 7 · каждый час]\nНайди баги."), None, "a run by the clock");
        assert_eq!(everies(None).len(), 7);
        let weekly = Repeat::new(Every::Week { day: 4, at: 600 }, "x");
        assert!(everies(Some(&weekly)).iter().any(|(_, sub, e)| *e == Some(weekly.every) && sub.contains("пятницам")));
        assert_eq!(everies(Some(&weekly)).len(), 7, "a weekly one is on the list once");
    }

    #[test]
    fn a_chat_can_be_set_to_repeat_once_a_week_on_a_day_chosen() {
        let week = everies(None).into_iter().find_map(|(_, sub, e)| matches!(e, Some(Every::Week { .. })).then_some((sub, e)));
        assert_eq!(week, Some(("По понедельникам в 09:00".to_string(), Some(Every::Week { day: 0, at: 9 * 60 }))), "offered to a new chat too");
        let mut a = crate::tests::app();
        task(&mut a);
        a.set_every(Some(Every::Week { day: 0, at: 9 * 60 }));
        a.set_day(4);
        a.set_at(18 * 60);
        assert_eq!(a.shown_repeat().unwrap().every, Every::Week { day: 4, at: 18 * 60 });
        assert_eq!(a.shown_repeat().unwrap().said(), "По пятницам в 18:00");
        assert_eq!(days()[4], "Пт");
        a.set_every(Some(Every::Day { at: 600 }));
        a.set_day(2);
        assert_eq!(a.shown_repeat().unwrap().every, Every::Day { at: 600 }, "a day of the week only for a weekly one");
    }
}
