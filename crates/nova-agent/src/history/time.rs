// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Times as the CLIs write them (RFC 3339 in UTC, `2026-10-25T18:01:07.620Z`)
//! and as files keep them, in Unix milliseconds.

use std::time::{SystemTime, UNIX_EPOCH};

/// `t` in Unix ms; 0 before 1970.
pub fn ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `2026-10-25T18:01:07.620Z` (an offset `+03:00` too) in Unix ms; `None`
/// for anything else: a day the month does not have, an offset past a day,
/// any character but a digit where one should be. Never panics, whatever
/// the text: it comes from files anyone could write.
pub fn parse(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (y, mo, d, h, mi, sec) = (num(b, 0..4)?, num(b, 5..7)?, num(b, 8..10)?, num(b, 11..13)?, num(b, 14..16)?, num(b, 17..19)?);
    if !(1..=12).contains(&mo) || !(1..=days_in(y, mo)).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    // Bytes 0..19 are ASCII, checked above: 19 ends a character.
    let mut rest = &s[19..];
    let mut frac_ms = 0;
    if let Some(f) = rest.strip_prefix('.') {
        let digits = f.bytes().take_while(u8::is_ascii_digit).count();
        let first3: String = f[..digits].chars().chain("000".chars()).take(3).collect();
        frac_ms = first3.parse::<i64>().ok()?;
        rest = &f[digits..];
    }
    let offset_s = match rest {
        "Z" | "z" | "" => 0,
        o if o.len() == 6 => {
            let ob = o.as_bytes();
            let (oh, om) = (num(ob, 1..3)?, num(ob, 4..6)?);
            if !matches!(ob[0], b'+' | b'-') || ob[3] != b':' || oh > 23 || om > 59 {
                return None;
            }
            let v = oh * 3600 + om * 60;
            if ob[0] == b'-' { -v } else { v }
        }
        _ => return None,
    };
    let days = days_from_civil(y, mo, d);
    Some(((days * 86_400 + h * 3600 + mi * 60 + sec - offset_s) * 1000) + frac_ms)
}

/// The ASCII digits `b[r]` as a number; `None` for anything else there (a
/// sign, a space, a piece of a wider character).
fn num(b: &[u8], r: std::ops::Range<usize>) -> Option<i64> {
    let digits = b.get(r)?;
    digits.iter().all(u8::is_ascii_digit).then(|| digits.iter().fold(0, |n, d| n * 10 + i64::from(d - b'0')))
}

/// How many days month `m` of year `y` has: from its first day to the next
/// month's.
fn days_in(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days_from_civil(ny, nm, 1) - days_from_civil(y, m, 1)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`, <https://howardhinnant.github.io/date_algorithms.html>).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_as_the_clis_write_it() {
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse("2026-10-25T18:01:07.620Z"), Some(1_792_951_267_620));
        assert_eq!(parse("2026-10-24T02:51:56.593216304Z"), Some(1_792_810_316_593), "nanoseconds, as Codex writes");
        assert_eq!(parse("2026-10-25T21:01:07.620+03:00"), parse("2026-10-25T18:01:07.620Z"));
        assert_eq!(parse("2000-02-29T00:00:00Z"), Some(951_782_400_000), "a leap day");
        for bad in ["", "yesterday", "2026-13-01T00:00:00Z", "2026-10-25 18:01", "2026-10-25T18:01:07+0300"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn what_is_not_a_time_is_none_never_a_panic() {
        // #493: a wide character where the offset's bytes are cut.
        for bad in ["2026-10-25T18:01:07ж:000", "2026-10-25T18:01:07+0ж00", "2026-10-25T18:01:07+ж:00", "2026-10-25T18:01:07.5жжж", "2026-10-25T18:01:0ж"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse("2026-02-31T00:00:00Z"), None, "no 31 February");
        assert_eq!(parse("2025-02-29T00:00:00Z"), None, "2025 is no leap year");
        assert_eq!(parse("2026-10-25T18:01:07+99:99"), None, "an offset past a day");
        assert_eq!(parse("2026-+1-25T18:01:07Z"), None, "a sign is no digit");
        assert_eq!(parse("2026-10-25T18:01:07-03:00"), parse("2026-10-25T21:01:07Z"));
    }
}
