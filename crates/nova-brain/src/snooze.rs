// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Отложить до…» a chat or a task, as T3 Code's «Snooze until later»: it
//! leaves the sidebar and the «Задачи» page's groups for «Отложено» until
//! the time chosen, then comes back by itself — sooner when it asks for a
//! permission or a question, fails, or the user writes to it. The service
//! keeps the time and brings it back ([`Request::Snooze`]); the window
//! only asks and shows.
//!
//! The menu's choices are worked out from the local wall clock
//! ([`choices`]): «На 3 часа», «Сегодня в 18:00» while it is ahead,
//! «Завтра в 9:00», «В понедельник в 9:00», and «Своё время…» — a field
//! that takes «14:30», «завтра 10:00», «2 ч», «45 мин», «3 д»
//! ([`parse`]), saying as it is typed when the chat would come back.

use crate::{io::Req, words::snooze as w, BrainApp, Draft, Effect, Key, Mods};
use jiff::{
    civil::{self, DateTime as NaiveDateTime, Weekday},
    tz::{AmbiguousOffset, Offset},
    SignedDuration,
};
use nova_agent::wire::{Request, Role};

/// The local wall clock now.
pub fn local_now() -> NaiveDateTime {
    nova_time::local_now()
}

/// Unix ms of local time `t`: in autumn's repeated hour the first of the
/// two; in spring's skipped hour, `t` read as UTC (as it always was).
pub fn to_ms(t: NaiveDateTime) -> i64 {
    let offset = match nova_time::zone().to_ambiguous_timestamp(t).offset() {
        AmbiguousOffset::Unambiguous { offset } => offset,
        AmbiguousOffset::Fold { before, .. } => before,
        AmbiguousOffset::Gap { .. } => Offset::UTC,
    };
    offset.to_timestamp(t).map_or(0, |at| at.as_millisecond())
}

/// Local time of Unix ms `ms`; 1970-01-01 00:00 past the years counted.
pub fn local(ms: i64) -> NaiveDateTime {
    nova_time::local_ms(ms).unwrap_or(civil::date(1970, 1, 1).at(0, 0, 0, 0))
}

fn at(t: NaiveDateTime, h: i8) -> NaiveDateTime {
    t.date().at(h, 0, 0, 0)
}

/// `n` hours.
fn hours(n: i64) -> SignedDuration {
    SignedDuration::from_hours(n)
}

/// The menu's choices as of `now`, soonest first: their words and when.
pub fn choices(now: NaiveDateTime) -> Vec<(String, NaiveDateTime)> {
    let mut out = vec![(w::hours(3), now + hours(3))];
    let evening = at(now, 18);
    // «Сегодня в 18:00» only while it is more than an hour ahead.
    if evening.duration_since(now) > hours(1) && evening > now + hours(3) {
        out.push((w::today_at("18:00"), evening));
    }
    let tomorrow = at(now + hours(24), 9);
    out.push((w::tomorrow_at("9:00"), tomorrow));
    // The next Monday after today; tomorrow's is «Завтра».
    let ahead = i64::from(7 - now.weekday().to_monday_zero_offset());
    if now.weekday() != Weekday::Sunday {
        out.push((w::monday_at("9:00"), at(now + hours(24 * ahead), 9)));
    }
    out
}

/// When the chat comes back, as said: «сегодня в 14:30», «завтра в 9:00»,
/// «в пн в 9:00» within the week, else «12.11 в 9:00».
pub fn when(t: NaiveDateTime, now: NaiveDateTime) -> String {
    let time = format!("{}:{:02}", t.hour(), t.minute());
    let days = t.date().duration_since(now.date()).as_secs() / 86_400;
    match days {
        ..=0 => w::today_at(&time).to_lowercase(),
        1 => w::tomorrow_at(&time).to_lowercase(),
        2..=6 => w::weekday_at(t.weekday().to_monday_zero_offset() as usize, &time),
        _ if t.year() != now.year() => w::date_at(&format!("{:02}.{:02}.{}", t.day(), t.month(), t.year()), &time),
        _ => w::date_at(&format!("{:02}.{:02}", t.day(), t.month()), &time),
    }
}

/// What the custom field says as of `now`: a time of day («14:30», «9»;
/// tomorrow when it has gone by today), with «завтра» before it, a date
/// «12.11 9:00», or a span from now («2 ч», «45 мин», «3 д», «1.5ч»).
/// `None`: none of those, or not ahead.
pub fn parse(text: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    read(text, now).filter(|t| *t > now)
}

/// The field says a time, but one gone by («сегодня 9:00» at 10:00).
pub fn gone_by(text: &str, now: NaiveDateTime) -> bool {
    read(text, now).is_some_and(|t| t <= now)
}

/// What the field says, ahead or not.
fn read(text: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let text = text.trim().to_lowercase();
    let text = text.strip_prefix(w::through_word()).map(str::trim).unwrap_or(&text).to_string();
    span(&text, now).or_else(|| day_time(&text, now))
}

/// «2 ч», «45 мин», «3 д», «90m», and spans one after another: «2ч 30мин»,
/// «1 д 2 ч». Each number needs its unit; anything else says no span.
fn span(text: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let mut minutes = 0.0;
    let mut rest = text.trim();
    while !rest.is_empty() {
        let split = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(rest.len());
        let (n, after) = rest.split_at(split);
        let n: f64 = n.replace(',', ".").parse().ok()?;
        let after = after.trim_start();
        let end = after.find(|c: char| !c.is_alphabetic()).unwrap_or(after.len());
        let (unit, after) = after.split_at(end);
        minutes += n * match unit.chars().next()? {
            'м' | 'm' => 1.0,
            'ч' | 'h' | 'г' => 60.0,
            'д' | 'd' => 24.0 * 60.0,
            _ => return None,
        };
        rest = after.trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == '+');
    }
    (1.0..=366.0 * 24.0 * 60.0).contains(&minutes).then(|| now + SignedDuration::from_mins(minutes.round() as i64))
}

/// «14:30», «сегодня 18:00», «завтра 10», «завтра» (at 9:00), «12.11 9:00».
fn day_time(text: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let mut day = None;
    if let [first] = words.as_slice() {
        if w::tomorrow_words().contains(first) {
            return Some(at(now + hours(24), 9));
        }
    }
    if let Some(first) = words.first() {
        if w::today_words().contains(first) {
            day = Some(now.date());
            words.remove(0);
        } else if w::tomorrow_words().contains(first) {
            day = Some(now.date().tomorrow().ok()?);
            words.remove(0);
        } else if let Some((d, m)) = first.split_once('.').filter(|_| words.len() > 1) {
            let (d, m) = (d.parse().ok()?, m.trim_end_matches('.').parse().ok()?);
            let date = civil::Date::new(now.year(), m, d).ok()?;
            day = Some(if date < now.date() { civil::Date::new(now.year() + 1, m, d).ok()? } else { date });
            words.remove(0);
        }
    }
    let [clock] = words.as_slice() else { return None };
    let (h, m) = match clock.split_once([':', '.']) {
        Some((h, m)) => (h.parse().ok()?, m.parse().ok()?),
        None => (clock.parse().ok()?, 0),
    };
    let time = civil::Time::new(h, m, 0, 0).ok()?;
    match day {
        Some(d) => Some(d.to_datetime(time)),
        None => {
            let today = now.date().to_datetime(time);
            Some(if today > now { today } else { today + hours(24) })
        }
    }
}

/// «Своё время…» being typed for chat `id`.
#[derive(Debug)]
pub struct Custom {
    pub id: u64,
    pub draft: Draft,
    /// Where the menu was: the field opens there.
    pub at: (f32, f32),
}

impl BrainApp {
    /// «Отложить» chat `id` until `until` (Unix ms), or bring it back now
    /// (`None`). The list shows it at once, before the service's next.
    pub fn snooze(&mut self, id: u64, until: Option<i64>) {
        self.projects.popup = None;
        self.sidebar.snoozing = None;
        let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) else { return };
        if s.role == Role::Dispatcher || s.snoozed == until {
            return;
        }
        s.snoozed = until;
        self.ask(Req::Plain(Request::Snooze { id, until }));
    }

    /// «Своё время…»: the field for chat `id`, at the menu's place.
    pub fn snooze_custom(&mut self, id: u64, at: (f32, f32)) {
        self.projects.popup = None;
        self.sidebar.snoozing = Some(Custom { id, draft: Draft::default(), at });
    }

    /// The custom time being typed, if any.
    pub fn snoozing(&self) -> Option<&Custom> {
        self.sidebar.snoozing.as_ref()
    }

    /// When the time typed would bring the chat back; `None` while it
    /// says no time.
    pub fn snooze_typed(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        parse(self.snoozing()?.draft.text(), now)
    }

    /// Enter: away until the time typed; nothing while it says none.
    pub fn snooze_save(&mut self) {
        let Some(id) = self.snoozing().map(|c| c.id) else { return };
        if let Some(t) = self.snooze_typed(local_now()) {
            self.snooze(id, Some(to_ms(t)));
        }
    }

    /// Esc, or a press elsewhere: nothing is put away.
    pub fn snooze_cancel(&mut self) {
        self.sidebar.snoozing = None;
    }

    /// A key in the field: letters go in, the edit keys edit.
    pub fn snooze_key(&mut self, key: Key, mods: Mods) -> Option<Effect> {
        let draft = &mut self.sidebar.snoozing.as_mut()?.draft;
        match key {
            Key::Char(c) if !mods.cmd => {
                draft.type_text(c.encode_utf8(&mut [0; 4]));
                None
            }
            _ => crate::rename::edit(draft, key, mods),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::strptime("%Y-%m-%d %H:%M", s).unwrap()
    }

    #[test]
    fn the_menu_offers_what_is_ahead_soonest_first() {
        // Friday 2026-11-06, 10:00.
        let now = t("2026-11-06 10:00");
        let c = choices(now);
        let shown: Vec<(&str, NaiveDateTime)> = c.iter().map(|(l, at)| (l.as_str(), *at)).collect();
        assert_eq!(
            shown,
            [("На 3 часа", t("2026-11-06 13:00")), ("Сегодня в 18:00", t("2026-11-06 18:00")), ("Завтра в 9:00", t("2026-11-07 09:00")), ("В понедельник в 9:00", t("2026-11-09 09:00"))]
        );
        let late = choices(t("2026-11-06 16:30"));
        assert!(!late.iter().any(|(l, _)| l.contains("18:00")), "the evening is no further than three hours: not offered");
        let sunday = choices(t("2026-11-08 20:00"));
        assert!(!sunday.iter().any(|(l, _)| l.contains("онедельник")), "on Sunday Monday is «Завтра»");
        let monday = choices(t("2026-11-09 08:00"));
        assert_eq!(monday.last().unwrap().1, t("2026-11-16 09:00"), "on Monday, the next one");
    }

    #[test]
    fn the_custom_field_takes_a_time_a_day_and_time_or_a_span() {
        let now = t("2026-11-06 10:00");
        assert_eq!(parse("14:30", now), Some(t("2026-11-06 14:30")));
        assert_eq!(parse("9", now), Some(t("2026-11-07 09:00")), "gone by today: tomorrow");
        assert_eq!(parse("завтра 10:00", now), Some(t("2026-11-07 10:00")));
        assert_eq!(parse("Завтра 7.15", now), Some(t("2026-11-07 07:15")));
        assert_eq!(parse("12.11 9:00", now), Some(t("2026-11-12 09:00")));
        assert_eq!(parse("2 ч", now), Some(t("2026-11-06 12:00")));
        assert_eq!(parse("через 45 мин", now), Some(t("2026-11-06 10:45")));
        assert_eq!(parse("1,5ч", now), Some(t("2026-11-06 11:30")));
        assert_eq!(parse("3 д", now), Some(t("2026-11-09 10:00")));
        assert_eq!(parse("90m", now), Some(t("2026-11-06 11:30")));
        assert_eq!(parse("2ч 30мин", now), Some(t("2026-11-06 12:30")), "spans add up");
        assert_eq!(parse("1 д 2 ч", now), Some(t("2026-11-07 12:00")));
        assert_eq!(parse("сегодня 18:00", now), Some(t("2026-11-06 18:00")));
        assert_eq!(parse("завтра", now), Some(t("2026-11-07 09:00")), "tomorrow morning");
        assert_eq!(parse("сегодня 9:00", now), None, "gone by today");
        assert!(gone_by("сегодня 9:00", now) && !gone_by("потом", now) && !gone_by("14:30", now), "said so");
        for nothing in ["", "потом", "25:00", "0 мин", "2 лет", "2ч 30", "2ч потом"] {
            assert_eq!(parse(nothing, now), None, "{nothing:?}");
        }
    }

    #[test]
    fn when_it_comes_back_is_said_shortly() {
        let now = t("2026-11-06 10:00");
        assert_eq!(when(t("2026-11-06 14:30"), now), "сегодня в 14:30");
        assert_eq!(when(t("2026-11-07 09:00"), now), "завтра в 9:00");
        assert_eq!(when(t("2026-11-09 09:00"), now), "в пн в 9:00");
        assert_eq!(when(t("2026-11-20 09:05"), now), "20.11 в 9:05");
        assert_eq!(when(t("2027-11-05 09:00"), now), "05.11.2027 в 9:00", "next year says so");
        assert_eq!(local(to_ms(t("2026-11-07 09:00"))), t("2026-11-07 09:00"), "local time there and back");
    }
}
