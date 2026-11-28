// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The words NovaOS's interface says alike, in Russian: which form of a
//! noun follows a count («1 строка», «3 строки», «5 строк»), sizes in bytes
//! and decimals with a comma, and shortcuts as the keyboard in use names
//! them ([`keys`]), a day with its month in words for speech ([`date`]). Every window and the shell say them through here. And
//! where speech cut off goes on from, by its words ([`overlap`]): the voice
//! service and the conversation's window follow the one rule.

pub mod date;
pub mod keys;
pub mod lang;
pub mod overlap;
pub mod speech;

/// The form of a noun after `n`: `[one, few, many]` as in
/// «1 строка», «3 строки», «5 строк»; 11–14 take «many».
pub fn plural(n: usize, [one, few, many]: [&str; 3]) -> &str {
    match (n % 10, n % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    }
}

/// `n` with its noun: «1 строка», «3 строки», «5 строк».
pub fn count(n: usize, forms: [&str; 3]) -> String {
    format!("{n} {}", plural(n, forms))
}

/// `x` with `digits` decimals and a decimal comma: «1,25».
pub fn decimal(x: f64, digits: usize) -> String {
    format!("{x:.digits$}").replace('.', ",")
}

/// A size in decimal units, as macOS and disk makers count: «512 Б»,
/// «2,05 КБ», «210 МБ», «1,13 ГБ», «16,0 ТБ»; three significant digits.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["КБ", "МБ", "ГБ", "ТБ", "ПБ", "ЭБ"];
    if bytes < 1000 {
        return format!("{bytes} Б");
    }
    let mut v = bytes as f64 / 1000.0;
    let mut unit = 0;
    // Rounding may carry to 1000 of a unit: «1,00 МБ», not «1000 КБ».
    while v >= 999.5 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    let digits = if v < 9.995 { 2 } else if v < 99.95 { 1 } else { 0 };
    format!("{} {}", decimal(v, digits), UNITS[unit])
}

/// Memory as programs and the kernel count it, in units of 1024: «512 Б»,
/// «640 КБ», «31,2 ГБ» for 31.2 GiB (a «64 ГБ» memory is 64 GiB);
/// three significant digits, as [`size`].
pub fn memory(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["КБ", "МБ", "ГБ", "ТБ", "ПБ", "ЭБ"];
    if bytes < 1024 {
        return format!("{bytes} Б");
    }
    let mut v = bytes as f64 / 1024.0;
    let mut unit = 0;
    while v >= 999.5 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    let digits = if v < 9.995 { 2 } else if v < 99.95 { 1 } else { 0 };
    format!("{} {}", decimal(v, digits), UNITS[unit])
}

/// Bytes a second, as [`size`] counts them: «0 Б/с», «12,3 МБ/с».
pub fn rate(bytes_per_sec: f64) -> String {
    format!("{}/с", size(bytes_per_sec.max(0.0).round() as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINES: [&str; 3] = ["строка", "строки", "строк"];

    #[test]
    fn nouns_follow_the_count() {
        for (n, word) in [(0, "строк"), (1, "строка"), (2, "строки"), (4, "строки"), (5, "строк"), (11, "строк"), (12, "строк"), (14, "строк"), (21, "строка"), (22, "строки"), (101, "строка"), (111, "строк"), (1012, "строк")] {
            assert_eq!(plural(n, LINES), word, "{n}");
        }
        assert_eq!(count(3, LINES), "3 строки");
    }

    #[test]
    fn memory_counts_in_1024s() {
        assert_eq!(memory(512), "512 Б");
        assert_eq!(memory(64 << 30), "64,0 ГБ");
        assert_eq!(memory(1536 << 20), "1,50 ГБ");
        assert_eq!(rate(12_340_000.0), "12,3 МБ/с");
        assert_eq!(rate(-1.0), "0 Б/с");
    }

    #[test]
    fn sizes_have_three_significant_digits() {
        assert_eq!(size(0), "0 Б");
        assert_eq!(size(999), "999 Б");
        assert_eq!(size(1000), "1,00 КБ");
        assert_eq!(size(2048), "2,05 КБ");
        assert_eq!(size(113_000), "113 КБ");
        assert_eq!(size(210_000_000), "210 МБ");
        assert_eq!(size(1_130_000_000), "1,13 ГБ");
        assert_eq!(size(696_000_000_000), "696 ГБ");
        assert_eq!(size(2_050_000_000_000), "2,05 ТБ");
        assert_eq!(size(16_000_000_000_000), "16,0 ТБ");
        assert_eq!(size(999_999), "1,00 МБ", "a carry goes to the next unit");
        assert_eq!(size(9_999), "10,0 КБ");
        assert_eq!(size(u64::MAX), "18,4 ЭБ");
    }

    #[test]
    fn decimals_take_a_comma() {
        assert_eq!(decimal(1.25, 2), "1,25");
        assert_eq!(decimal(3.0, 0), "3");
    }
}
