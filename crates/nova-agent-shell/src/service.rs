// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The System Brain service as the shell shows it: running, not answering
//! or restarting. A restart started from the shell (or the control socket)
//! lasts until its script succeeds and the service answers again, its script fails, or
//! the new service stays silent [`TIMEOUT`] after the script ended; while agents work, the popover's «Перезапустить»
//! asks once more first. Pure state: the watch's news, the script's end and
//! the clock come in as calls.

use nova_shell_ui::AgentsService;
use std::time::{Duration, Instant};

/// How long the new service may take to answer once the restart command
/// has ended: it reads its journals before it listens. The command itself
/// has no cap of ours: the old service writes its journals down before it
/// goes and systemd bounds that stop (its own stop timeout, then SIGKILL).
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// How a restart ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The service answers again.
    Back,
    Failed(String),
}

/// What «Перезапустить» does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Agents are at work: the popover asks first.
    Ask,
    /// Go ahead.
    Start,
    /// A restart is under way already.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Restart {
    since: Instant,
    /// The old service is gone (or was not there): the next answer is the new one's.
    saw_down: bool,
    back: bool,
    /// When the restart command ended well; the clock runs only from then.
    script_done: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Service {
    restart: Option<Restart>,
    /// The popover asks before the restart.
    pub confirm: bool,
    /// Why the last restart failed; empty when it did not.
    pub error: String,
    /// Control socket clients waiting for the restart to end.
    pub waiters: Vec<u64>,
}

impl Service {
    /// What the shell shows; `up` is whether the service answers, `None`
    /// before the watch has said anything (nothing to warn about yet).
    pub fn state(&self, up: Option<bool>) -> AgentsService {
        match (self.restart, up) {
            (Some(_), _) => AgentsService::Restarting,
            (None, Some(false)) => AgentsService::Down,
            (None, _) => AgentsService::Running,
        }
    }

    pub fn restarting(&self) -> bool {
        self.restart.is_some()
    }

    /// «Перезапустить» on the popover; `busy`: an agent works or waits for an answer.
    pub fn press(&mut self, busy: bool) -> Press {
        if self.restarting() {
            return Press::Nothing;
        }
        if busy && !self.confirm {
            self.confirm = true;
            return Press::Ask;
        }
        Press::Start
    }

    /// «Отмена» of the question.
    pub fn cancel(&mut self) {
        self.confirm = false;
    }

    /// A restart begins at `now`, the service answering (`up`) or not:
    /// `false` when one is under way already (its end answers this one too).
    pub fn begin(&mut self, now: Instant, up: bool) -> bool {
        self.confirm = false;
        if self.restarting() {
            return false;
        }
        self.error.clear();
        self.restart = Some(Restart { since: now, saw_down: !up, back: false, script_done: None });
        true
    }

    /// The watch's news: the service answers, or went away.
    pub fn seen(&mut self, up: bool) -> Option<Outcome> {
        let restart = self.restart.as_mut()?;
        restart.saw_down |= !up;
        restart.back = up && restart.saw_down;
        (restart.back && restart.script_done.is_some()).then(|| self.finish(Outcome::Back))
    }

    /// The restart's script ended at `now`: a failure ends the restart;
    /// success leaves it to the watch to see the new service answer, within
    /// [`TIMEOUT`] from now.
    pub fn script_ended(&mut self, result: Result<(), String>, now: Instant) -> Option<Outcome> {
        match result {
            Err(why) if self.restarting() => Some(self.finish(Outcome::Failed(why))),
            Ok(()) => {
                let restart = self.restart.as_mut()?;
                restart.script_done.get_or_insert(now);
                restart.back.then(|| self.finish(Outcome::Back))
            }
            Err(_) => None,
        }
    }

    /// The clock at `now`: a restart past [`TIMEOUT`] has failed.
    pub fn overdue(&mut self, now: Instant) -> Option<Outcome> {
        let due = self.deadline().is_some_and(|d| now >= d);
        due.then(|| self.finish(Outcome::Failed(format!("Служба не ответила за {} с после перезапуска; подробности: scripts/nova-agentd log", TIMEOUT.as_secs()))))
    }

    /// When the restart under way times out: none while its command still
    /// runs (it is alive, so the restart is still going).
    pub fn deadline(&self) -> Option<Instant> {
        self.restart.and_then(|r| r.script_done).map(|done| done + TIMEOUT)
    }

    fn finish(&mut self, outcome: Outcome) -> Outcome {
        self.restart = None;
        self.confirm = false;
        match &outcome {
            Outcome::Back => self.error.clear(),
            Outcome::Failed(why) => self.error = why.clone(),
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_lasts_until_the_new_service_answers() {
        let mut s = Service::default();
        let t0 = Instant::now();
        assert_eq!(s.state(None), AgentsService::Running, "nothing heard yet: nothing to warn about");
        assert_eq!(s.state(Some(true)), AgentsService::Running);
        assert!(s.begin(t0, true));
        assert_eq!(s.state(Some(true)), AgentsService::Restarting);
        assert_eq!(s.seen(true), None, "a summary of the old service ends nothing");
        assert_eq!(s.script_ended(Ok(()), t0), None, "the script is done; the service is not back yet");
        assert_eq!(s.seen(false), None, "the old one went");
        assert_eq!(s.state(Some(false)), AgentsService::Restarting, "no red while it restarts");
        assert_eq!(s.seen(true), Some(Outcome::Back));
        assert_eq!(s.state(Some(true)), AgentsService::Running);
        assert_eq!(s.deadline(), None, "no timer once over");
    }

    #[test]
    fn a_watch_answer_cannot_finish_restart_before_the_command() {
        let mut s = Service::default();
        let now = Instant::now();
        assert!(s.begin(now, true));
        assert_eq!(s.seen(false), None);
        assert_eq!(s.seen(true), None);
        assert!(!s.begin(now, true), "a new request joins the still running restart");
        assert_eq!(s.script_ended(Ok(()), now), Some(Outcome::Back));
    }

    #[test]
    fn a_service_that_was_down_comes_up_with_its_first_answer() {
        let mut s = Service::default();
        assert_eq!(s.state(Some(false)), AgentsService::Down);
        let now = Instant::now();
        s.begin(now, false);
        assert_eq!(s.script_ended(Ok(()), now), None);
        assert_eq!(s.seen(true), Some(Outcome::Back));
    }

    #[test]
    fn a_failed_script_or_the_timeout_ends_it_down_with_the_reason() {
        let mut s = Service::default();
        let t0 = Instant::now();
        s.begin(t0, true);
        assert_eq!(s.script_ended(Err("nova-agentd is not built".into()), t0), Some(Outcome::Failed("nova-agentd is not built".into())));
        assert_eq!((s.state(Some(false)), s.error.as_str()), (AgentsService::Down, "nova-agentd is not built"));
        assert_eq!(s.script_ended(Err("late".into()), t0), None, "a late end changes nothing");

        assert!(s.begin(t0, false));
        assert!(s.error.is_empty(), "a new try clears the old error");
        assert!(!s.begin(t0, false), "one restart at a time");
        assert_eq!(s.deadline(), None, "no clock while the restart command runs");
        assert_eq!(s.overdue(t0 + TIMEOUT * 10), None, "a slow stop is still a restart under way");
        let t1 = t0 + TIMEOUT * 3;
        assert_eq!(s.script_ended(Ok(()), t1), None);
        assert_eq!(s.deadline(), Some(t1 + TIMEOUT), "the clock runs from the command's end");
        assert_eq!(s.overdue(t1 + TIMEOUT / 2), None);
        let Some(Outcome::Failed(why)) = s.overdue(t1 + TIMEOUT) else { panic!("it times out") };
        assert!(why.contains("не ответила"), "{why}");
        assert_eq!(s.state(Some(false)), AgentsService::Down);
        assert_eq!(s.seen(true), None, "an answer after the timeout is no restart's");
    }

    #[test]
    fn with_agents_at_work_the_restart_asks_first() {
        let mut s = Service::default();
        assert_eq!(s.press(false), Press::Start, "nobody works: at once");
        assert_eq!(s.press(true), Press::Ask);
        assert!(s.confirm);
        s.cancel();
        assert!(!s.confirm);
        assert_eq!(s.press(true), Press::Ask);
        assert_eq!(s.press(true), Press::Start, "asked and confirmed");
        s.begin(Instant::now(), true);
        assert!(!s.confirm, "the question goes with the start");
        assert_eq!(s.press(true), Press::Nothing, "under way already");
    }
}
