// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How speed tests read in Russian: rates, access times, the day a test
//! ran, the speed tile's lines, why the write test is off and what did not
//! come back after it.

use nova_disks::bench::{BenchResult, NoWrite, Restored};

/// The number of a rate in its unit, two significant digits or more:
/// «6,9», «512», «27».
pub fn rate_num(bps: f64) -> (String, &'static str) {
    let (v, unit) = if bps >= 1e9 { (bps / 1e9, "ГБ/с") } else if bps >= 1e6 { (bps / 1e6, "МБ/с") } else { (bps / 1e3, "КБ/с") };
    (nova_words::decimal(v, if v >= 10.0 { 0 } else { 1 }), unit)
}

/// «6,9 ГБ/с», «512 МБ/с».
pub fn rate(bps: f64) -> String {
    let (n, unit) = rate_num(bps);
    format!("{n} {unit}")
}

/// «0,08 мс», «8,4 мс», «12 мс».
pub fn access(secs: f64) -> String {
    let ms = secs * 1e3;
    let d = if ms >= 10.0 { 0 } else if ms >= 1.0 { 1 } else { 2 };
    format!("{} мс", nova_words::decimal(ms, d))
}

const MONTHS: [&str; 12] = ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."];

/// The local (year, month, day) of `secs` since the epoch.
fn local_day(secs: u64) -> (i32, usize, u32) {
    // SAFETY: an all-zero `tm` is valid; both pointers point to live values
    // of the right types (left zeroed if the time cannot be converted).
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&(secs as libc::time_t), &mut tm) };
    (tm.tm_year + 1900, tm.tm_mon.clamp(0, 11) as usize, tm.tm_mday as u32)
}

/// «25 окт.», with the year when it is not this one.
pub fn day(secs: u64, now: u64) -> String {
    let (y, m, d) = local_day(secs);
    if y == local_day(now).0 { format!("{d} {}", MONTHS[m]) } else { format!("{d} {} {y}", MONTHS[m]) }
}

/// The speed tile's value and small print: «6,9 ГБ/с» and «запись 6,4
/// ГБ/с · доступ 0,08 мс · 25 окт.».
pub fn tile(r: &BenchResult, now: u64) -> (String, String) {
    let value = r.read_stats().map_or_else(|| "—".to_string(), |s| rate(s.avg));
    let mut small = Vec::new();
    if let Some(w) = r.write_stats() {
        small.push(format!("запись {}", rate(w.avg)));
    }
    if let Some(a) = r.access_time() {
        small.push(format!("доступ {}", access(a)));
    }
    if r.when > 0 {
        small.push(day(r.when, now));
    }
    (value, small.join(" · "))
}

/// Why the write test is off, as the toggle's small print.
pub fn no_write(why: &NoWrite) -> String {
    match why {
        NoWrite::System => "Для системного диска выключено.".into(),
        NoWrite::Mounted { at, .. } => format!("Выключено: том смонтирован в {at}."),
        NoWrite::Swap(_) => "Выключено: на диске работает подкачка.".into(),
        NoWrite::Held(v) => format!("Выключено: {v} занят LVM."),
        NoWrite::Unlocked(v) => format!("Выключено: зашифрованный {v} открыт."),
        NoWrite::ReadOnly => "Выключено: диск только для чтения.".into(),
    }
}

/// What did not come back after a write test, if anything: a volume not
/// mounted again, mounted elsewhere, a LUKS volume left locked.
pub fn restored(r: &Restored) -> Option<String> {
    let mut parts = Vec::new();
    for (at, e) in &r.failed {
        parts.push(format!("{at} не смонтировался обратно ({}): смонтируйте его кнопкой «Смонтировать».", crate::words::error(e)));
    }
    for (at, now) in &r.moved {
        parts.push(format!("{at} смонтирован обратно в {now}."));
    }
    for l in &r.locked {
        parts.push(format!("{l} заперт: откройте его паролем."));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::bench::{Access, Sample};

    #[test]
    fn rates_and_times() {
        assert_eq!(rate(6.9e9), "6,9 ГБ/с");
        assert_eq!(rate(12.4e9), "12 ГБ/с");
        assert_eq!(rate(512e6), "512 МБ/с");
        assert_eq!(rate(2.7e8), "270 МБ/с");
        assert_eq!(rate(5.5e6), "5,5 МБ/с");
        assert_eq!(access(80e-6), "0,08 мс");
        assert_eq!(access(8.4e-3), "8,4 мс");
        assert_eq!(access(0.012), "12 мс");
    }

    #[test]
    fn the_tile_reads_like_the_mockup() {
        // 25 October 2026, noon UTC: the 25th in any time zone near Europe.
        let when = 1_792_929_600;
        let r = BenchResult {
            when,
            read: vec![Sample { offset: 0, rate: 6.9e9 }],
            write: vec![Sample { offset: 0, rate: 6.4e9 }],
            access: vec![Access { offset: 0, secs: 80e-6 }],
            ..BenchResult::default()
        };
        let (value, small) = tile(&r, when);
        assert_eq!(value, "6,9 ГБ/с");
        assert_eq!(small, "запись 6,4 ГБ/с · доступ 0,08 мс · 25 окт.");
        assert_eq!(day(when, when + 400 * 86_400), "25 окт. 2026");
        let read_only = BenchResult { read: r.read.clone(), ..BenchResult::default() };
        assert_eq!(tile(&read_only, when).1, "");
    }

    #[test]
    fn reasons() {
        assert_eq!(no_write(&NoWrite::System), "Для системного диска выключено.");
        assert!(no_write(&NoWrite::Mounted { volume: "/dev/sda1".into(), at: "/srv/storage".into() }).contains("/srv/storage"));
    }
}
