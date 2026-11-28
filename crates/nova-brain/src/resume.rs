// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shown chat going on by itself once the subscription's limit starts
//! over ([`SessionInfo::resume_at`], planned by `nova-agentd`): when, in
//! words («Продолжу в 15:01»), and «Отменить».
//!
//! [`SessionInfo::resume_at`]: nova_agent::wire::SessionInfo::resume_at

use crate::words::chat as w;
use crate::{io::Req, BrainApp};
use nova_agent::wire::Request;

impl BrainApp {
    /// When the shown chat goes on by itself (unix ms), if it does.
    pub fn resume_at(&self) -> Option<i64> {
        self.current_info().and_then(|s| s.resume_at)
    }

    /// «Отменить»: the shown chat waits for the user. The line goes at
    /// once; the service's listing says so too.
    pub fn cancel_resume(&mut self) {
        let Some(id) = self.current.filter(|_| self.resume_at().is_some()) else { return };
        self.ask(Req::Plain(Request::CancelResume { id }));
        if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
            s.resume_at = None;
        }
    }
}

/// «Продолжу в 15:01», «…завтра в 15:01», «…9.11 в 15:01»: going on at
/// `at` (unix ms), said at `now` (unix ms) with the local clock `offset_s`
/// seconds from UTC.
pub fn said(at: i64, now: i64, offset_s: i64) -> String {
    match when(at, now, offset_s) {
        When::Today(clock) => w::resume_today(&clock),
        When::Tomorrow(clock) => w::resume_tomorrow(&clock),
        When::On(date, clock) => w::resume_on(&date, &clock),
    }
}

/// Under a turn the limit stopped: «Ход остановил лимит подписки, сброс в
/// 15:00» when its reset `resets_at` (unix s) is known.
pub fn stopped(resets_at: Option<i64>, now: i64, offset_s: i64) -> String {
    let Some(at) = resets_at.filter(|&s| s > 0) else { return w::limit_stopped().into() };
    w::limit_stopped_until(&moment(at, now, offset_s))
}

/// A moment `at` (unix s) as «в 15:00», «завтра в 15:00» or «9.11 в 15:00»,
/// said at `now` (unix ms) with the local clock `offset_s` seconds from UTC.
pub fn moment(at: i64, now: i64, offset_s: i64) -> String {
    match when(at.saturating_mul(1000), now, offset_s) {
        When::Today(clock) => w::at_today(&clock),
        When::Tomorrow(clock) => w::at_tomorrow(&clock),
        When::On(date, clock) => w::at_on(&date, &clock),
    }
}

/// A moment by the local clock: today, tomorrow or another day, and its time.
enum When {
    Today(String),
    Tomorrow(String),
    On(String, String),
}

fn when(at: i64, now: i64, offset_s: i64) -> When {
    let local = |ms: i64| ms.div_euclid(1000) + offset_s;
    let (day, today) = (local(at).div_euclid(86_400), local(now).div_euclid(86_400));
    let clock = crate::repeat::clock((local(at).rem_euclid(86_400) / 60) as u16);
    match day - today {
        ..=0 => When::Today(clock),
        1 => When::Tomorrow(clock),
        _ => {
            let (month, day) = month_day(day);
            When::On(format!("{day}.{month:02}"), clock)
        }
    }
}

/// The month and day of `days` since 1970-01-01 (the proleptic Gregorian
/// calendar, H. Hinnant's `civil_from_days`).
fn month_day(days: i64) -> (i64, i64) {
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    (if mp < 10 { mp + 3 } else { mp - 9 }, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_moment_is_said_by_the_local_clock_today_tomorrow_or_by_date() {
        let hour = 3_600_000;
        // 2027-01-15 08:00 UTC; the local clock is three hours ahead.
        let now = 1_800_000_000_000 - 1_800_000_000_000 % (24 * hour) + 8 * hour;
        assert_eq!(said(now + 4 * hour + 60_000, now, 3 * 3600), "Продолжу в 15:01");
        assert_eq!(said(now + 14 * hour, now, 3 * 3600), "Продолжу завтра в 01:00", "after local midnight");
        assert_eq!(said(now + 3 * 24 * hour, now, 0), "Продолжу 18.01 в 08:00");
        assert_eq!(month_day(0), (1, 1));
        assert_eq!(month_day(20_819), (1, 1), "2027-01-01");
        assert_eq!(month_day(19_782), (2, 29), "2024-02-29");
        assert_eq!(said(now - hour, now, 0), "Продолжу в 07:00", "overdue: as soon as the service is up");
        let resets = (now + 6 * hour) / 1000;
        assert_eq!(stopped(Some(resets), now, 3 * 3600), "Ход остановил лимит подписки, сброс в 17:00");
        assert_eq!(stopped(None, now, 0), "Ход остановил лимит подписки", "the reset not known");
        assert_eq!(moment(resets, now, 3 * 3600), "в 17:00");
        assert_eq!(moment(resets + 2 * 24 * 3600, now, 3 * 3600), "17.01 в 17:00", "past tomorrow: the date");
    }

    #[test]
    fn cancel_drops_the_line_at_once() {
        use nova_agent::{wire::{SessionInfo, State}, Autonomy, Provider};
        let mut app = crate::tests::app();
        assert_eq!(app.resume_at(), None);
        let info = SessionInfo { goal: None, talk: false,
            remote: None,
            account: None, id: 7, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None,
            title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(),
            parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: Some(5),
            legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        };
        app.sessions.push(info);
        assert_eq!(app.resume_at(), Some(5));
        app.cancel_resume();
        assert_eq!(app.resume_at(), None);
    }
}
