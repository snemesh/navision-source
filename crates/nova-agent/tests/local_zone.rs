// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The machine's time zone ([`zone::Local`]) as the time zone database
//! says, checked against the EU's rule ([`CentralEurope`]) for two years
//! of moments and wall-clock times (#2114: the same before and after the
//! move off chrono). Its own process with one test: `TZ` is set before
//! anything reads the zone.

use jiff::{civil, tz::AmbiguousOffset, SignedDuration, Timestamp};
use nova_agent::repeat::zone::{self, CentralEurope, Local, Zone};

const ZONE: &str = "Europe/Bratislava";

fn local(s: &str) -> civil::DateTime {
    civil::DateTime::strptime("%Y-%m-%d %H:%M", s).unwrap()
}

/// The offsets a wall-clock time reads with, in seconds, smallest first.
fn offsets(r: AmbiguousOffset) -> Vec<i32> {
    let mut v: Vec<i32> = match r {
        AmbiguousOffset::Unambiguous { offset } => vec![offset.seconds()],
        AmbiguousOffset::Fold { before, after } => vec![before.seconds(), after.seconds()],
        AmbiguousOffset::Gap { .. } => vec![],
    };
    v.sort();
    v
}

#[test]
fn the_machines_zone_follows_the_tz_database_across_changes_of_time() {
    if !std::path::Path::new("/usr/share/zoneinfo").join(ZONE).exists() {
        eprintln!("no tzdata here ({ZONE}): skipped");
        return;
    }
    std::env::set_var("TZ", ZONE);
    let mut at: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
    while at < "2028-01-01T00:00:00Z".parse::<Timestamp>().unwrap() {
        assert_eq!(Local.offset(at), CentralEurope.offset(at), "the offset at {at}");
        let wall = jiff::tz::Offset::UTC.to_datetime(at);
        assert_eq!(offsets(Local.offsets(wall)), offsets(CentralEurope.offsets(wall)), "the offsets of {wall}");
        assert_eq!(zone::moment(&Local, wall), zone::moment(&CentralEurope, wall), "the moment {wall} reads");
        at += SignedDuration::from_mins(15);
    }
    // What a window and a run's log show, as text.
    assert_eq!(zone::moment(&Local, local("2026-10-25 02:30")).to_rfc3339(), "2026-10-25T02:30:00+02:00", "twice: the first");
    assert_eq!(zone::moment(&Local, local("2027-03-28 02:30")).to_rfc3339(), "2027-03-28T03:30:00+02:00", "skipped: an hour on");
    assert_eq!(zone::at(&Local, "2026-07-01T10:00:00Z".parse().unwrap()).to_rfc3339(), "2026-07-01T12:00:00+02:00");
    assert_eq!(zone::kept(zone::moment(&Local, local("2026-12-31 23:59"))), (1_798_761_540_000, 3600));
    // Where the clock changes, chrono read it wrong: 03:00 of an autumn day
    // as twice (a daily 03:00 ran an hour early, at 02:00 of the new time)
    // and 02:00 of a spring day as there.
    assert_eq!(offsets(Local.offsets(local("2026-10-25 03:00"))), [3600], "after the repeated hour: once");
    assert_eq!(zone::moment(&Local, local("2026-10-25 03:00")).to_rfc3339(), "2026-10-25T03:00:00+01:00");
    assert_eq!(offsets(Local.offsets(local("2026-03-29 02:00"))), Vec::<i32>::new(), "the first skipped minute");
    assert_eq!(zone::moment(&Local, local("2026-03-29 02:00")).to_rfc3339(), "2026-03-29T03:00:00+02:00");
}
