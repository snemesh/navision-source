// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's time zone, for schedules on the wall clock: what the clock
//! reads at a moment, and at which moment it reads a time of day. A
//! schedule says «09:00» on the user's clock, but a wait is a span of real
//! time: across a change to or from summer time the two differ by an hour
//! (#1748). The zone is a trait so the service gives the machine's own
//! ([`Local`]) and tests a fixed one ([`CentralEurope`]), whatever
//! the machine's `TZ`.

use jiff::{
    civil::{self, Weekday},
    tz::{AmbiguousOffset, Offset},
    SignedDuration, Timestamp,
};
use std::{cmp::Ordering, ops};

/// A moment and the offset the user's clock had then: what it read is
/// [`Moment::naive_local`]. Moments compare as moments, whatever their
/// offsets.
#[derive(Debug, Clone, Copy)]
pub struct Moment {
    at: Timestamp,
    offset: Offset,
}

impl Moment {
    /// `at` on a clock `offset` east of UTC.
    pub fn new(at: Timestamp, offset: Offset) -> Moment {
        Moment { at, offset }
    }

    /// The moment, without the clock.
    pub fn to_utc(self) -> Timestamp {
        self.at
    }

    /// The clock's offset east of UTC then.
    pub fn offset(self) -> Offset {
        self.offset
    }

    /// What the clock read.
    pub fn naive_local(self) -> civil::DateTime {
        self.offset.to_datetime(self.at)
    }

    /// Unix ms.
    pub fn timestamp_millis(self) -> i64 {
        self.at.as_millisecond()
    }

    /// «2026-10-25T02:30:00+02:00».
    pub fn to_rfc3339(self) -> String {
        let (s, off) = (self.offset.seconds(), self.offset.seconds().unsigned_abs());
        let sign = if s < 0 { '-' } else { '+' };
        format!("{}{sign}{:02}:{:02}", self.naive_local().strftime("%Y-%m-%dT%H:%M:%S%.f"), off / 3600, off / 60 % 60)
    }
}

impl PartialEq for Moment {
    fn eq(&self, other: &Moment) -> bool {
        self.at == other.at
    }
}

impl Eq for Moment {}

impl PartialOrd for Moment {
    fn partial_cmp(&self, other: &Moment) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Moment {
    fn cmp(&self, other: &Moment) -> Ordering {
        self.at.cmp(&other.at)
    }
}

/// A span later, on the same clock.
impl ops::Add<SignedDuration> for Moment {
    type Output = Moment;
    fn add(self, d: SignedDuration) -> Moment {
        Moment { at: self.at + d, offset: self.offset }
    }
}

impl ops::AddAssign<SignedDuration> for Moment {
    fn add_assign(&mut self, d: SignedDuration) {
        self.at = self.at + d;
    }
}

/// A span earlier, on the same clock.
impl ops::Sub<SignedDuration> for Moment {
    type Output = Moment;
    fn sub(self, d: SignedDuration) -> Moment {
        Moment { at: self.at - d, offset: self.offset }
    }
}

/// The real time between two moments.
impl ops::Sub for Moment {
    type Output = SignedDuration;
    fn sub(self, other: Moment) -> SignedDuration {
        self.at.duration_since(other.at)
    }
}

/// A time zone's clock.
pub trait Zone: Send + Sync {
    /// The offset the clock has at `at`.
    fn offset(&self, at: Timestamp) -> Offset;
    /// The offsets with which the clock reads `local`: a gap in the hour
    /// skipped in spring, a fold in the hour repeated in autumn.
    fn offsets(&self, local: civil::DateTime) -> AmbiguousOffset;
}

/// `at` as the zone's clock reads it.
pub fn at(zone: &dyn Zone, at: Timestamp) -> Moment {
    Moment { at, offset: zone.offset(at) }
}

/// The moment the zone's clock reads `local`. In autumn's repeated hour,
/// the first time (a run at 02:30 runs once, in the first pass); in
/// spring's skipped hour, as long after the jump as `local` is after its
/// start (02:30 is 03:30), as `mktime(3)` does.
pub fn moment(zone: &dyn Zone, local: civil::DateTime) -> Moment {
    match zone.offsets(local) {
        AmbiguousOffset::Unambiguous { offset } => fixed(local, offset),
        AmbiguousOffset::Fold { before, after } => fixed(local, before).min(fixed(local, after)),
        AmbiguousOffset::Gap { .. } => {
            // The offset before the gap: a day earlier, as no zone moves its
            // clock twice in a day.
            let before = zone.offset(fixed(local - SignedDuration::from_hours(24), Offset::UTC).to_utc());
            at(zone, fixed(local, before).to_utc())
        }
    }
}

/// `local` on a clock `o` east of UTC.
fn fixed(local: civil::DateTime, o: Offset) -> Moment {
    // Past the years jiff counts (±9999): the first moment it does.
    Moment { at: o.to_timestamp(local).unwrap_or(Timestamp::MIN), offset: o }
}

/// What a run keeps of `t` ([`super::Run`]): the wall clock as
/// milliseconds (as if it were UTC, so a window shows it as it read) and
/// its offset east of UTC in seconds.
pub fn kept(t: Moment) -> (i64, i32) {
    (t.at.as_millisecond() + i64::from(t.offset.seconds()) * 1000, t.offset.seconds())
}

/// The moment a run kept as `wall` ms with offset `off` ([`kept`]). Runs
/// kept before #1748 have no offset: the zone tells it, the first of two
/// in autumn's repeated hour.
pub fn kept_at(zone: &dyn Zone, wall: i64, off: Option<i32>) -> Moment {
    let local = Timestamp::from_millisecond(wall).map_or(UNIX_EPOCH, |t| Offset::UTC.to_datetime(t));
    // Under a day either way, as chrono took an offset; another is none.
    match off.filter(|o| o.abs() < 86_400).and_then(|o| Offset::from_seconds(o).ok()) {
        Some(o) => fixed(local, o),
        None => moment(zone, local),
    }
}

/// 1970-01-01 00:00, what a wall time out of range reads as.
const UNIX_EPOCH: civil::DateTime = civil::date(1970, 1, 1).at(0, 0, 0, 0);

/// The machine's time zone (`TZ`, `/etc/localtime`), as [`nova_time`]
/// reads it.
pub struct Local;

impl Zone for Local {
    fn offset(&self, at: Timestamp) -> Offset {
        nova_time::zone().to_offset(at)
    }

    fn offsets(&self, local: civil::DateTime) -> AmbiguousOffset {
        nova_time::zone().to_ambiguous_timestamp(local).offset()
    }
}

/// A zone that never changes its clock (UTC, or tests on a plain clock).
impl Zone for Offset {
    fn offset(&self, _: Timestamp) -> Offset {
        *self
    }

    fn offsets(&self, _: civil::DateTime) -> AmbiguousOffset {
        AmbiguousOffset::Unambiguous { offset: *self }
    }
}

/// Central European time by the EU's rule (Europe/Bratislava, Berlin,
/// Paris since 1996): +01:00, summer +02:00 from the last Sunday of March
/// to the last Sunday of October, both at 01:00 UTC. Tests' zone: their
/// changes of time are known whatever the machine's `TZ`.
pub struct CentralEurope;

impl CentralEurope {
    const WINTER: Offset = Offset::constant(1);
    const SUMMER: Offset = Offset::constant(2);
}

/// 01:00 UTC on the last Sunday of `month` of `year`.
fn change(year: i16, month: i8) -> Timestamp {
    let last = civil::date(year, month, 1).last_of_month();
    let sunday = last - SignedDuration::from_hours(24 * i64::from(last.weekday().to_sunday_zero_offset()));
    Offset::UTC.to_timestamp(sunday.at(1, 0, 0, 0)).unwrap_or(Timestamp::UNIX_EPOCH)
}

impl Zone for CentralEurope {
    fn offset(&self, at: Timestamp) -> Offset {
        let year = Offset::UTC.to_datetime(at).year();
        if change(year, 3) <= at && at < change(year, 10) { Self::SUMMER } else { Self::WINTER }
    }

    fn offsets(&self, local: civil::DateTime) -> AmbiguousOffset {
        let fits = |o: Offset| self.offset(fixed(local, o).to_utc()) == o;
        match (fits(Self::SUMMER), fits(Self::WINTER)) {
            (true, true) => AmbiguousOffset::Fold { before: Self::SUMMER, after: Self::WINTER },
            (true, false) => AmbiguousOffset::Unambiguous { offset: Self::SUMMER },
            (false, true) => AmbiguousOffset::Unambiguous { offset: Self::WINTER },
            (false, false) => AmbiguousOffset::Gap { before: Self::WINTER, after: Self::SUMMER },
        }
    }
}

/// A weekday's number from Monday (0) to Sunday (6).
pub fn from_monday(day: Weekday) -> u8 {
    day.to_monday_zero_offset() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(s: &str) -> civil::DateTime {
        civil::DateTime::strptime("%Y-%m-%d %H:%M", s).unwrap()
    }

    #[test]
    fn central_europe_changes_its_clock_on_the_last_sundays_of_march_and_october() {
        let z = CentralEurope;
        assert_eq!(moment(&z, local("2026-10-24 09:00")).to_rfc3339(), "2026-10-24T09:00:00+02:00");
        assert_eq!(moment(&z, local("2026-10-25 09:00")).to_rfc3339(), "2026-10-25T09:00:00+01:00");
        assert_eq!(moment(&z, local("2026-10-25 02:30")).to_rfc3339(), "2026-10-25T02:30:00+02:00", "twice: the first");
        assert_eq!(moment(&z, local("2027-03-28 02:30")).to_rfc3339(), "2027-03-28T03:30:00+02:00", "skipped: an hour on");
        assert_eq!(moment(&z, local("2027-03-28 09:00")).to_rfc3339(), "2027-03-28T09:00:00+02:00");
        let second = at(&z, moment(&z, local("2026-10-25 02:30")).to_utc() + SignedDuration::from_hours(1));
        assert_eq!(second.to_rfc3339(), "2026-10-25T02:30:00+01:00", "an hour later the clock reads 02:30 again");
    }

    #[test]
    fn a_kept_time_comes_back_the_same_moment_and_old_ones_by_the_zone() {
        let z = CentralEurope;
        let second = at(&z, moment(&z, local("2026-10-25 02:30")).to_utc() + SignedDuration::from_hours(1));
        let (wall, off) = kept(second);
        assert_eq!(kept_at(&z, wall, Some(off)), second, "the second 02:30, not the first");
        assert_eq!(kept_at(&z, wall, None).to_rfc3339(), "2026-10-25T02:30:00+02:00", "no offset: the zone's first");
        assert_eq!(wall, Offset::UTC.to_timestamp(local("2026-10-25 02:30")).unwrap().as_millisecond(), "the wall clock as it read");
    }
}
