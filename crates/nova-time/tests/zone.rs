// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The machine's zone follows `TZ` and a change of it (as chrono's
//! `Local` did, #2114). Its own process with one test: it sets `TZ`.

#[test]
fn the_zone_is_tz_and_a_new_one_is_read_again() {
    let zoneinfo = std::path::Path::new("/usr/share/zoneinfo");
    if !zoneinfo.join("Europe/Moscow").exists() {
        eprintln!("no tzdata here: skipped");
        return;
    }
    let at = jiff::Timestamp::from_second(1_782_900_000).unwrap(); // 2026-07-01 10:00 UTC
    std::env::set_var("TZ", "Europe/Moscow");
    assert_eq!(nova_time::local(at).to_string(), "2026-07-01T13:00:00");
    std::env::set_var("TZ", "America/New_York");
    assert_eq!(nova_time::reread().to_offset(at).seconds(), -4 * 3600);
    assert_eq!(nova_time::local(at).to_string(), "2026-07-01T06:00:00", "the new zone, from the cache");
    std::env::set_var("TZ", "UTC");
    assert_eq!(nova_time::reread().to_offset(at).seconds(), 0);
}
