// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the «Задачи» page lists, worked out from the list, the archive and
//! the briefs without drawing: all the agents' work — a dispatcher's task,
//! a chat the user started, a repeating one, on any model — in its group
//! (it waits for the user, it works, it failed, it is done, it is
//! archived), the
//! latest first, the line under its name, where it came from and who does
//! it, and how long ago it last changed. Nothing is left out by how it was
//! started (2026-11-01: a chat on Local agent, started apart from the
//! dispatcher, could be found nowhere but deep in the sidebar).

use crate::words::{snooze::back_at, tasks as w};
use nova_agent::wire::{Role, SessionInfo, State};
use nova_agent::Brief;

/// How long a finished chat stays among «Готово»: the work of the last
/// days that may still need a look; older ones are in the sidebar, and
/// whatever waits or works is shown however old.
pub const RECENT_MS: i64 = 3 * 24 * 3600 * 1000;

/// What a task needs, and where the page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// An approval or a question waits for the user.
    Waiting,
    /// At work, or queued for its own server.
    Working,
    /// Its last turn ended in an error (a failed sign-in, a limit, a
    /// crash): what it was asked is not done. Apart from «Готово» so that
    /// the count of done work counts only work that got done (#727).
    Failed,
    /// Its turn ended well, or the user stopped it: read it, then
    /// archive it.
    Done,
    /// Put away until a time ([`crate::snooze`]): out of «Все», here
    /// until it is back.
    Snoozed,
    /// Closed (by the dispatcher or the user): it can come back.
    Archived,
}

impl Group {
    pub const ALL: [Group; 6] = [Group::Waiting, Group::Working, Group::Failed, Group::Done, Group::Snoozed, Group::Archived];

    /// Not counted in «Все» nor listed under it: the archive, and what is
    /// put away for now.
    pub fn apart(self) -> bool {
        matches!(self, Group::Snoozed | Group::Archived)
    }

    /// The group's heading.
    pub fn label(self) -> &'static str {
        match self {
            Group::Waiting => w::waiting(),
            Group::Working => w::working(),
            Group::Failed => w::failed(),
            Group::Done => w::done(),
            Group::Snoozed => w::snoozed(),
            Group::Archived => w::archived(),
        }
    }
}

/// Where a piece of work came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A dispatcher started it.
    Dispatcher,
    /// The user started it as a chat.
    Chat,
    /// Another task or chat started it (`docs/system-brain/subtasks.md`).
    Subtask,
}

impl Source {
    /// Where `info` came from, its parent looked up in `sessions` (one not
    /// there is taken for a dispatcher, as an older service had no other).
    pub fn of(info: &SessionInfo, sessions: &[SessionInfo]) -> Source {
        match info.parent.map(|p| sessions.iter().find(|s| s.id == p)) {
            None => Source::Chat,
            Some(Some(p)) if p.role != Role::Dispatcher => Source::Subtask,
            Some(_) => Source::Dispatcher,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::Dispatcher => w::via_dispatcher(),
            Source::Chat => w::your_chat(),
            Source::Subtask => w::subtask(),
        }
    }
}

/// Who does it: the profile («Local agent») or the CLI on its
/// subscription («Claude · подписка»).
pub fn who(info: &SessionInfo) -> String {
    match &info.profile {
        Some(p) => p.clone(),
        None => w::on_subscription(short_cli(info.provider.label())),
    }
}

/// «Claude Code» → «Claude»: the chip is short.
fn short_cli(label: &str) -> &str {
    label.strip_suffix(" Code").unwrap_or(label)
}

/// Whether open session `info` is on the page as of `now` (Unix ms): a
/// dispatcher's task until it is archived; a chat of the user's at work or
/// waiting whenever, finished lately; never a dispatcher itself.
pub fn listed(info: &SessionInfo, now: i64) -> bool {
    let open = matches!(info.state, State::Working | State::Waiting) || info.waits_for_user() || now - info.updated <= RECENT_MS;
    info.role != Role::Dispatcher && (info.parent.is_some() || info.snoozed.is_some() || open)
}

/// Which tasks the page shows: all or one group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Only(Group),
}

impl Filter {
    /// «Все» is what is open, as its count says: the archive and what is
    /// snoozed are apart.
    pub fn shows(self, g: Group) -> bool {
        (self == Filter::All && !g.apart()) || self == Filter::Only(g)
    }
}

/// How the line under a task's name reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// It waits for the user.
    Warn,
    /// Its turn went wrong.
    Error,
}

/// A task's row: the task, its brief once read, its group and its line;
/// where it came from, how deep it stands under the task that started it
/// (0: on its own), and the group its tree is shown in ([`super::nest`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Row<'a> {
    pub info: &'a SessionInfo,
    pub brief: Option<&'a Brief>,
    pub group: Group,
    pub line: (String, Tone),
    pub source: Source,
    pub depth: usize,
    pub place: Group,
}

impl Row<'_> {
    /// The approval the row answers in place: a lone permission, not a
    /// question (a question has options: it is answered in the task).
    pub fn approval(&self) -> Option<&str> {
        let b = self.brief.filter(|_| self.group == Group::Waiting)?;
        match b.pending.as_slice() {
            [one] if !is_question(&one.what) => Some(&one.id),
            _ => None,
        }
    }
}

/// The work in `sessions` as of `now` (Unix ms) and the `archived`
/// sessions, by group, the latest first, a session's subtasks under it
/// ([`super::nest`]); `brief` gives a session's brief when it has been read.
pub fn rows<'a>(sessions: &'a [SessionInfo], archived: &'a [SessionInfo], now: i64, brief: impl Fn(u64) -> Option<&'a Brief>) -> Vec<Row<'a>> {
    let open = sessions.iter().filter(|s| listed(s, now)).map(|info| {
        let brief = brief(info.id);
        let group = group(info, brief);
        let line = match info.snoozed.filter(|_| group == Group::Snoozed) {
            Some(at) => (back_at(&crate::snooze::when(crate::snooze::local(at), crate::snooze::local(now))), Tone::Plain),
            None => line(info, brief, group),
        };
        Row { info, brief, group, line, source: Source::of(info, sessions), depth: 0, place: group }
    });
    // A session reopened a moment ago may still be in the archive as last read.
    let closed = archived.iter().filter(|a| a.role != Role::Dispatcher && !sessions.iter().any(|s| s.id == a.id));
    let closed = closed.map(|info| {
        let source = Source::of(info, sessions);
        Row { info, brief: None, group: Group::Archived, line: (String::new(), Tone::Plain), source, depth: 0, place: Group::Archived }
    });
    super::nest::trees(open.chain(closed).collect())
}

/// How many rows each group has, in [`Group::ALL`]'s order.
pub fn counts(rows: &[Row]) -> [usize; Group::ALL.len()] {
    let mut n = [0; Group::ALL.len()];
    for r in rows {
        n[r.group as usize] += 1;
    }
    n
}

fn group(info: &SessionInfo, brief: Option<&Brief>) -> Group {
    match info.state {
        // Put away while it waited too: its question waits for its return.
        _ if info.snoozed.is_some() => Group::Snoozed,
        // A card, or a question its turn ended with in words (#1280).
        _ if info.waits_for_user() => Group::Waiting,
        State::Working => Group::Working,
        // Its message waits for its server, or for its limit to start over: it is on its way.
        _ if brief.is_some_and(|b| b.queued) || info.resume_at.is_some() => Group::Working,
        _ if brief.is_some_and(|b| b.error.is_some()) => Group::Failed,
        _ => Group::Done,
    }
}

/// The line under the task's name: what it waits for, how far it got, or
/// what it answered.
pub fn line(info: &SessionInfo, brief: Option<&Brief>, group: Group) -> (String, Tone) {
    match group {
        Group::Waiting => match brief.and_then(|b| b.pending.first()) {
            Some(w) if is_question(&w.what) => (w.what.clone(), Tone::Warn),
            Some(w) => (w::waits_approval(&w.what), Tone::Warn),
            None => match info.asks.as_deref() {
                Some(question) => (w::asks(question), Tone::Warn),
                None => (w::waits_answer().into(), Tone::Warn),
            },
        },
        Group::Working => {
            if brief.is_some_and(|b| b.queued) {
                let on = info.profile.as_deref().unwrap_or(w::own_server());
                return (w::queued(on), Tone::Plain);
            }
            if info.resume_at.is_some() {
                return (w::after_limit().into(), Tone::Plain);
            }
            let progress = brief.and_then(|b| b.progress()).or(info.plan.filter(|p| p.total > 0));
            let step = brief.and_then(|b| b.step()).map(String::from);
            let last = brief.map(|b| b.last.clone()).filter(|l| !l.is_empty());
            let text = match (progress, step.or(last)) {
                (Some(p), Some(s)) => w::plan_at(p.done, p.total, &s),
                (Some(p), None) => w::plan(p.done, p.total),
                (None, Some(s)) => s,
                (None, None) => w::works().into(),
            };
            (text, Tone::Plain)
        }
        Group::Failed => (w::error(brief.and_then(|b| b.error.as_deref()).unwrap_or_default()), Tone::Error),
        // Stopped by the user: their call, not a failure (#841).
        Group::Done => match brief {
            Some(b) if b.stopped => match said(b) {
                s if s.is_empty() => (w::stopped().into(), Tone::Plain),
                s => (w::stopped_after(&s), Tone::Plain),
            },
            Some(b) => (said(b), Tone::Plain),
            None => (String::new(), Tone::Plain),
        },
        Group::Snoozed | Group::Archived => (String::new(), Tone::Plain),
    }
}

/// An approval that is a question with options ([`nova_agent::Tool::summary`]).
fn is_question(what: &str) -> bool {
    what.starts_with(&nova_agent::words::question(""))
}

/// The first line of what the session answered last, without Markdown's
/// marks; empty before it answers.
pub fn said(brief: &Brief) -> String {
    let line = brief.text.lines().map(|l| l.trim().trim_start_matches(['#', '>', '-', '*', ' '])).find(|l| !l.is_empty()).unwrap_or_default();
    line.replace("**", "").replace('`', "")
}

/// How long ago `then` was (both in Unix ms), short: «сейчас», «5 мин»,
/// «2 ч», «3 д».
pub fn ago(now: i64, then: i64) -> String {
    let min = (now - then).max(0) / 60_000;
    match min {
        0 => w::just_now().into(),
        1..=59 => w::minutes(min),
        60..=1439 => w::hours(min / 60),
        _ => w::days_ago(min / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Role;
    use nova_agent::{PlanItem, PlanStatus, Provider, Waiting};

    fn info(id: u64, state: State, parent: Option<u64>, updated: i64) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id,
            provider: Provider::CLAUDE,
            cwd: "/home/u".into(),
            model: None,
            autonomy: Default::default(),
            effort: None,
            profile: None,
            title: format!("задача {id}"),
            state,
            agent_session: None,
            created: 0,
            updated,
            plan: None,
            role: if parent.is_none() && id == 1 { Role::Dispatcher } else { Role::Chat },
            parent, voice_of: None,
            project: None,
            rest: false,
            repeat: None,
            resume_at: None,
            queued: Vec::new(),
            queue_held: false, judging: 0,
            snoozed: None, person_at: None,
            legs: Vec::new(),
            handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    fn brief(id: u64) -> Brief {
        let (title, text, last) = (String::new(), String::new(), String::new());
        let (error, resume_at, asks) = (None, None, None);
        let (stopped, queued, text_cut) = (false, false, false);
        let earlier = String::new();
        Brief { goal: None, id, title, state: State::Idle, plan: Vec::new(), text, text_cut, earlier, pending: Vec::new(), error, stopped, stalled: false, last, queued, resume_at, asks, shots: vec![], shot_count: 0 }
    }

    #[test]
    fn all_the_work_by_group_the_latest_first() {
        let day = 24 * 3600 * 1000;
        let now = 10 * day;
        let list = [
            info(1, State::Idle, None, now),
            info(2, State::Idle, Some(1), now - 10),
            info(3, State::Working, Some(1), now - 5),
            info(4, State::Waiting, Some(1), now - 1),
            info(5, State::Idle, Some(1), now - 20),
            info(6, State::Working, None, 0),
            info(7, State::Idle, None, now - day),
            info(8, State::Asleep, None, now - 4 * day),
            info(10, State::Idle, Some(1), 0),
        ];
        let archived = [info(9, State::Idle, Some(1), now - 2 * day), info(2, State::Idle, Some(1), now - 3 * day)];
        let rows = rows(&list, &archived, now, |_| None);
        let order: Vec<(u64, Group)> = rows.iter().map(|r| (r.info.id, r.group)).collect();
        assert_eq!(
            order,
            [(4, Group::Waiting), (3, Group::Working), (6, Group::Working), (2, Group::Done), (5, Group::Done), (7, Group::Done), (10, Group::Done), (9, Group::Archived)],
            "a chat of the user's too, at work however old; a task until archived; not the dispatcher, an old finished chat, or 2 twice"
        );
        assert_eq!(counts(&rows), [1, 2, 0, 4, 0, 1]);
        assert_eq!((Source::of(&list[1], &list).label(), Source::of(&list[6], &list).label()), ("через Диспетчера", "ваш чат"));
    }

    #[test]
    fn who_does_it() {
        let mut t = info(2, State::Idle, None, 0);
        assert_eq!(who(&t), "Claude · подписка");
        t.profile = Some("Local agent".into());
        assert_eq!(who(&t), "Local agent");
    }

    #[test]
    fn a_queued_task_is_at_work_and_says_whose_server_it_waits_for() {
        let mut t = info(2, State::Idle, Some(1), 0);
        t.profile = Some("Local agent".into());
        let b = Brief { queued: true, ..brief(2) };
        let list = [info(1, State::Idle, None, 0), t];
        let rows = rows(&list, &[], 0, |_| Some(&b));
        assert_eq!(rows[0].group, Group::Working);
        assert_eq!(rows[0].line, ("ждёт, пока освободится Local agent".into(), Tone::Plain));
    }

    #[test]
    fn the_line_says_what_waits_how_far_it_got_or_what_it_answered() {
        let t = info(2, State::Waiting, Some(1), 0);
        let ask = Brief { pending: vec![Waiting { id: "a1".into(), what: "$ sudo apt install x".into(), reason: None, asked: String::new(), tool: None }], ..brief(2) };
        assert_eq!(line(&t, Some(&ask), Group::Waiting), ("ждёт разрешения: $ sudo apt install x".into(), Tone::Warn));
        assert_eq!(line(&t, None, Group::Waiting).1, Tone::Warn, "before its brief");
        let q = Brief { pending: vec![Waiting::new("q", "Вопрос: Какой формат? (варианты: PDF / PNG)", None)], ..brief(2) };
        assert_eq!(line(&t, Some(&q), Group::Waiting).0, "Вопрос: Какой формат? (варианты: PDF / PNG)");
        // #1280: a task that ended its turn asking in words waits, with its question.
        let asked = SessionInfo { asks: Some("По #1209 жду вашего решения".into()), ..info(2, State::Asleep, Some(1), 0) };
        let list = [info(1, State::Idle, None, 0), asked];
        let rows = rows(&list, &[], 30 * 24 * 3600 * 1000, |_| None);
        assert_eq!((rows[0].info.id, rows[0].group), (2, Group::Waiting), "not «Готово», and listed however long ago");
        assert_eq!(rows[0].line, ("ждёт вашего ответа: По #1209 жду вашего решения".into(), Tone::Warn));

        let plan = vec![PlanItem { text: "собрать".into(), status: PlanStatus::Done }, PlanItem { text: "тесты".into(), status: PlanStatus::InProgress }, PlanItem { text: "PR".into(), status: PlanStatus::Pending }];
        let working = Brief { plan, last: "▸ $ cargo test".into(), ..brief(2) };
        assert_eq!(line(&t, Some(&working), Group::Working).0, "План 1/3 · тесты");
        let bare = Brief { last: "▸ $ cargo test".into(), ..brief(2) };
        assert_eq!(line(&t, Some(&bare), Group::Working).0, "▸ $ cargo test");

        let done = Brief { text: "## Итог\n\n**Свободно** 212 ГБ.\nДальше…".into(), ..brief(2) };
        assert_eq!(line(&t, Some(&done), Group::Done), ("Итог".into(), Tone::Plain));
        let failed = Brief { error: Some("нет сети".into()), ..brief(2) };
        let mut planned = info(2, State::Idle, Some(1), 0);
        planned.resume_at = Some(1_800_000_000_000);
        let limited = Brief { error: Some("You've hit your limit".into()), ..brief(2) };
        assert_eq!(group(&planned, Some(&limited)), Group::Working, "stopped by the limit, it goes on by itself: on its way, not failed");
        assert_eq!(line(&planned, Some(&limited), Group::Working).0, w::after_limit());
        assert_eq!(line(&t, Some(&failed), Group::Failed), ("Ошибка: нет сети".into(), Tone::Error));
    }

    /// #727: a chat whose last turn failed was counted among «Готово».
    #[test]
    fn a_failed_turn_is_not_done() {
        let list = [info(1, State::Idle, None, 0), info(2, State::Idle, Some(1), 0), info(3, State::Idle, Some(1), 0)];
        let failed = Brief { error: Some("Failed to authenticate".into()), ..brief(2) };
        let well = Brief { text: "Готово.".into(), ..brief(3) };
        let rows = rows(&list, &[], 0, |id| if id == 2 { Some(&failed) } else { Some(&well) });
        let order: Vec<(u64, Group)> = rows.iter().map(|r| (r.info.id, r.group)).collect();
        assert_eq!(order, [(2, Group::Failed), (3, Group::Done)]);
        assert_eq!(rows[0].line, ("Ошибка: Failed to authenticate".into(), Tone::Error));
        assert_eq!(counts(&rows), [0, 0, 1, 1, 0, 0], "«Готово · 1»: only the one that got done");
        assert!(Filter::All.shows(Group::Failed) && Filter::Only(Group::Failed).shows(Group::Failed));
        assert!(!Filter::Only(Group::Done).shows(Group::Failed));
    }

    /// #841: a task the user stopped stood among «С ошибкой» as «Ошибка: interrupted».
    #[test]
    fn a_stopped_task_is_no_failure() {
        let list = [info(1, State::Idle, None, 0), info(2, State::Idle, Some(1), 0), info(3, State::Idle, Some(1), 0)];
        let stopped = Brief { stopped: true, ..brief(2) };
        let answered = Brief { stopped: true, text: "Нашёл два места.".into(), ..brief(3) };
        let rows = rows(&list, &[], 0, |id| if id == 2 { Some(&stopped) } else { Some(&answered) });
        assert!(rows.iter().all(|r| r.group == Group::Done), "{rows:?}");
        let line = |id| rows.iter().find(|r| r.info.id == id).unwrap().line.clone();
        assert_eq!(line(2), ("Остановлена".into(), Tone::Plain));
        assert_eq!(line(3), ("Остановлена · Нашёл два места.".into(), Tone::Plain));
    }

    #[test]
    fn a_lone_permission_is_answered_in_place_a_question_is_not() {
        let list = [info(1, State::Idle, None, 0), info(2, State::Waiting, Some(1), 0)];
        let one = Brief { pending: vec![Waiting { id: "a1".into(), what: "$ rm x".into(), reason: None, asked: String::new(), tool: None }], ..brief(2) };
        assert_eq!(rows(&list, &[], 0, |_| Some(&one))[0].approval(), Some("a1"));
        let q = Brief { pending: vec![Waiting { id: "q".into(), what: "Вопрос: да?".into(), reason: None, asked: String::new(), tool: None }], ..brief(2) };
        assert_eq!(rows(&list, &[], 0, |_| Some(&q))[0].approval(), None);
        let two = Brief { pending: vec![one.pending[0].clone(), Waiting::new("a2", "$ ls", None)], ..brief(2) };
        assert_eq!(rows(&list, &[], 0, |_| Some(&two))[0].approval(), None, "two: answered in the task, one by one");
    }

    #[test]
    fn a_snoozed_task_is_apart_until_it_is_back() {
        let day = 24 * 3600 * 1000;
        let now = crate::snooze::to_ms(jiff::civil::date(2026, 11, 6).at(10, 0, 0, 0));
        let back = now + 3 * 3600 * 1000;
        let away = |id, state, updated| SessionInfo { snoozed: Some(back), ..info(id, state, None, updated) };
        let list = [away(2, State::Working, now), away(3, State::Idle, now - 30 * day), away(4, State::Waiting, now)];
        let rows = rows(&list, &[], now, |_| None);
        let order: Vec<(u64, Group)> = rows.iter().map(|r| (r.info.id, r.group)).collect();
        assert_eq!(order, [(2, Group::Snoozed), (4, Group::Snoozed), (3, Group::Snoozed)], "however old, at work or waiting with its question");
        assert_eq!(rows[0].line, ("Вернётся сегодня в 13:00".into(), Tone::Plain));
        assert!(!Filter::All.shows(Group::Snoozed) && Filter::Only(Group::Snoozed).shows(Group::Snoozed));
    }

    #[test]
    fn filters_and_how_long_ago() {
        assert!(Filter::All.shows(Group::Done));
        assert!(!Filter::All.shows(Group::Archived), "«Все · N» lists the N it counts");
        assert!(Filter::Only(Group::Archived).shows(Group::Archived));
        assert!(Filter::Only(Group::Waiting).shows(Group::Waiting));
        assert!(!Filter::Only(Group::Waiting).shows(Group::Done));
        let m = 60_000;
        assert_eq!([ago(10 * m, 10 * m), ago(10 * m, 5 * m), ago(200 * m, 0), ago(3000 * m, 0), ago(0, m)], ["сейчас", "5 мин", "3 ч", "2 д", "сейчас"]);
    }
}
