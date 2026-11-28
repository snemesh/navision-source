// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Отложить до…» turns the local wall clock into Unix ms and back in the
//! machine's time zone (#2114: the same before and after the move off
//! chrono). Its own process with one test: `TZ` is set before anything
//! reads the zone.

use nova_brain::snooze::{local, to_ms};

const ZONE: &str = "Europe/Bratislava";

fn wall(s: &str) -> jiff::civil::DateTime {
    jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", s).unwrap()
}

fn said(t: jiff::civil::DateTime) -> String {
    t.strftime("%Y-%m-%d %H:%M:%S").to_string()
}

#[test]
fn snooze_times_go_to_unix_ms_and_back_on_the_machines_clock() {
    if !std::path::Path::new("/usr/share/zoneinfo").join(ZONE).exists() {
        eprintln!("no tzdata here ({ZONE}): skipped");
        return;
    }
    std::env::set_var("TZ", ZONE);
    assert_eq!(to_ms(wall("2026-07-01 12:00:00")), 1_782_900_000_000, "summer: +02:00");
    assert_eq!(to_ms(wall("2027-01-01 00:59:59")), 1_798_757_999_000 + 3_600_000, "winter: +01:00");
    assert_eq!(to_ms(wall("2027-03-28 02:30:00")), 1_806_201_000_000, "skipped: read as UTC, as it always was");
    // chrono's «earliest» of the repeated hour was the second 02:30 (its
    // offsets came out of order); the first is meant, and now kept.
    assert_eq!(to_ms(wall("2026-10-25 02:30:00")), 1_792_888_200_000, "twice: the first, +02:00");
    assert_eq!(said(local(1_782_900_000_000)), "2026-07-01 12:00:00");
    assert_eq!(said(local(1_792_888_200_000)), "2026-10-25 02:30:00");
    assert_eq!(said(local(1_792_888_200_000 + 3_600_000)), "2026-10-25 02:30:00", "the second 02:30");
    assert_eq!(said(local(1_782_900_000_123)), "2026-07-01 12:00:00", "ms are kept below the second");
}
