// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Moments as the report writes them: the machine's local clock with its
//! offset from UTC (`2026-11-14 17:56:38 +0100`), so that lines of the
//! journal, NovaOS's logs and the moment the report was made line up.

/// `secs` since the epoch on the local clock (`libc::localtime_r`, which
/// reads the zone the machine is set to).
pub fn local(secs: i64) -> String {
    let t: libc::time_t = secs as libc::time_t;
    // Safety: `tm` is plain data that localtime_r fills; both pointers are valid.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return format!("@{secs}");
    }
    let off = tm.tm_gmtoff / 60;
    let sign = if off < 0 { '-' } else { '+' };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {sign}{:02}{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        off.abs() / 60,
        off.abs() % 60
    )
}

/// The local time only (`17:56:38`), for lines under a dated heading.
pub fn clock(secs: i64) -> String {
    local(secs).get(11..19).unwrap_or_default().to_string()
}

/// Seconds since the epoch now.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// «3 ч 25 мин», «2 дн 4 ч».
pub fn span(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    match (d, h) {
        (0, 0) => format!("{m} мин"),
        (0, _) => format!("{h} ч {m} мин"),
        _ => format!("{d} дн {h} ч"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_has_its_date_clock_and_offset() {
        let s = local(1_800_000_000);
        assert_eq!(s.len(), "2027-01-15 08:00:00 +0000".len(), "{s}");
        assert!(s.starts_with("2027-01-15") || s.starts_with("2027-01-14"), "{s}");
        assert_eq!(clock(1_800_000_000).len(), 8);
    }

    #[test]
    fn spans_read_as_people_say_them() {
        assert_eq!(span(59), "0 мин");
        assert_eq!(span(3 * 3600 + 25 * 60), "3 ч 25 мин");
        assert_eq!(span(2 * 86_400 + 4 * 3600), "2 дн 4 ч");
    }
}
