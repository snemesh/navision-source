// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's wall clock: the machine's time zone (`TZ`, else
//! `/etc/localtime`) and what the clock reads now. Every crate takes local
//! time here, so a zone changed in Settings, by `timedatectl set-timezone`
//! or a trip shows everywhere within [`FRESH`] — as chrono's `Local` did
//! (#2114), and unlike jiff's own system zone, which it keeps for five
//! minutes.

use jiff::{civil, tz::TimeZone, Timestamp};
use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

/// How long a zone read is trusted. chrono looked again after a second;
/// reading is a `readlink` of `/etc/localtime` and a lookup in jiff's
/// cached time zone database, so asking at most once a second costs
/// nothing a frame would notice. Nothing is read while nobody asks.
pub const FRESH: Duration = Duration::from_secs(1);

/// The zone read last and when.
struct Cache {
    read: Option<(Instant, TimeZone)>,
}

impl Cache {
    /// The zone as of `now`: the one read within [`FRESH`], else `read()`.
    fn get(&mut self, now: Instant, read: impl FnOnce() -> TimeZone) -> TimeZone {
        if let Some((at, tz)) = &self.read {
            if now.saturating_duration_since(*at) < FRESH {
                return tz.clone();
            }
        }
        let tz = read();
        self.read = Some((now, tz.clone()));
        tz
    }
}

static CACHE: Mutex<Cache> = Mutex::new(Cache { read: None });

/// The machine's time zone; UTC when none is set or it cannot be read,
/// as chrono did.
pub fn zone() -> TimeZone {
    CACHE.lock().unwrap_or_else(PoisonError::into_inner).get(Instant::now(), read)
}

/// The machine's time zone read now, past [`FRESH`]: when the zone is
/// known to have changed (`/etc/localtime` was replaced), every [`zone`]
/// after this one has the new zone.
pub fn reread() -> TimeZone {
    let tz = read();
    CACHE.lock().unwrap_or_else(PoisonError::into_inner).read = Some((Instant::now(), tz.clone()));
    tz
}

fn read() -> TimeZone {
    // jiff's own cache would hold a changed zone for minutes.
    jiff::tz::reset_system_time_zone_cache();
    TimeZone::try_system().unwrap_or(TimeZone::UTC)
}

/// What the wall clock reads now.
pub fn local_now() -> civil::DateTime {
    local(Timestamp::now())
}

/// Today on the wall clock.
pub fn today() -> civil::Date {
    local_now().date()
}

/// What the wall clock read at `t`.
pub fn local(t: Timestamp) -> civil::DateTime {
    zone().to_datetime(t)
}

/// What the wall clock read at Unix ms `ms`; `None` past the years jiff
/// counts (±9999).
pub fn local_ms(ms: i64) -> Option<civil::DateTime> {
    Timestamp::from_millisecond(ms).ok().map(local)
}

/// What the wall clock read at `t`; `None` past the years jiff counts.
pub fn local_of(t: SystemTime) -> Option<civil::DateTime> {
    Timestamp::try_from(t).ok().map(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_is_read_again_only_after_a_second() {
        let mut cache = Cache { read: None };
        let t0 = Instant::now();
        let moscow = TimeZone::fixed(jiff::tz::offset(3));
        assert_eq!(cache.get(t0, || moscow.clone()), moscow);
        let read_again = |_: &str| -> TimeZone { panic!("read again within a second") };
        assert_eq!(cache.get(t0 + Duration::from_millis(999), || read_again("")), moscow);
        assert_eq!(cache.get(t0 + FRESH, || TimeZone::UTC), TimeZone::UTC, "a second on: read again");
    }

    #[test]
    fn unix_ms_read_on_the_wall_clock_and_out_of_range_says_none() {
        assert_eq!(local_ms(i64::MAX), None);
        let t = SystemTime::UNIX_EPOCH + Duration::from_millis(1_792_888_200_000);
        assert_eq!(local_of(t), local_ms(1_792_888_200_000));
    }
}
