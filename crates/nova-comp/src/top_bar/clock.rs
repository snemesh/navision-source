// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Clock and date for the top bar, in Russian short form ("сб, 24 окт.").

use jiff::civil::DateTime as NaiveDateTime;

const WEEKDAYS: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
const MONTHS: [&str; 12] = ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."];

/// Weekdays and months in full, for the lock screen («вторник, 28 октября»).
const WEEKDAYS_FULL: [&str; 7] = ["понедельник", "вторник", "среда", "четверг", "пятница", "суббота", "воскресенье"];
const MONTHS_OF: [&str; 12] = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];

/// The time and the date in full, as the lock screen shows them.
pub fn now_long() -> (String, String) {
    long_of(nova_time::local_now())
}

fn long_of(t: NaiveDateTime) -> (String, String) {
    format_long(t.hour() as u32, t.minute() as u32, t.weekday().to_monday_zero_offset() as usize, t.day() as u32, t.month() as usize - 1)
}

fn format_long(h: u32, m: u32, weekday: usize, day: u32, month0: usize) -> (String, String) {
    (format!("{h}:{m:02}"), format!("{}, {day} {}", WEEKDAYS_FULL[weekday % 7], MONTHS_OF[month0 % 12]))
}

pub fn now() -> (String, String) {
    short_of(nova_time::local_now())
}

fn short_of(t: NaiveDateTime) -> (String, String) {
    format_parts(t.hour() as u32, t.minute() as u32, t.weekday().to_monday_zero_offset() as usize, t.day() as u32, t.month() as usize - 1)
}

/// Minute of the day, to detect when the bar needs redrawing.
pub fn minute_stamp() -> u32 {
    let t = nova_time::local_now();
    t.hour() as u32 * 60 + t.minute() as u32
}

/// Time until the minute turns over, plus a little so that a wake-up then
/// already sees the new minute.
pub fn until_next_minute() -> std::time::Duration {
    until_next_minute_of(nova_time::local_now())
}

fn until_next_minute_of(t: NaiveDateTime) -> std::time::Duration {
    let into = std::time::Duration::new(t.second() as u64, t.subsec_nanosecond() as u32);
    std::time::Duration::from_secs(60).saturating_sub(into) + std::time::Duration::from_millis(5)
}

fn format_parts(h: u32, m: u32, weekday: usize, day: u32, month0: usize) -> (String, String) {
    (format!("{h:02}:{m:02}"), format!("{}, {day} {}", WEEKDAYS[weekday % 7], MONTHS[month0 % 12]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn russian_short_date() {
        assert_eq!(super::format_parts(2, 5, 5, 24, 9), ("02:05".to_owned(), "сб, 24 окт.".to_owned()));
    }

    #[test]
    fn the_lock_screens_date_in_full() {
        assert_eq!(super::format_long(9, 5, 1, 28, 9), ("9:05".to_owned(), "вторник, 28 октября".to_owned()));
    }

    fn at(s: &str) -> super::NaiveDateTime {
        super::NaiveDateTime::strptime("%Y-%m-%d %H:%M:%S%.f", s).unwrap()
    }

    #[test]
    fn the_wall_clock_reads_as_the_bar_and_the_lock_screen_show_it() {
        assert_eq!(super::short_of(at("2026-10-24 02:05:59.9")), ("02:05".to_owned(), "сб, 24 окт.".to_owned()));
        assert_eq!(super::long_of(at("2026-10-27 09:05:00")), ("9:05".to_owned(), "вторник, 27 октября".to_owned()));
        assert_eq!(super::short_of(at("2027-01-03 23:59:00")), ("23:59".to_owned(), "вс, 3 янв.".to_owned()));
        assert_eq!(super::until_next_minute_of(at("2026-10-24 02:05:30.25")), std::time::Duration::from_millis(29_755));
        assert_eq!(super::until_next_minute_of(at("2026-10-24 02:05:00")), std::time::Duration::from_millis(60_005));
    }
}
