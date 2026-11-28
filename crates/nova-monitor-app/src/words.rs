// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window says about numbers: shares, temperatures, clocks,
//! watts, how long something has run and when the journal said a line.
//! Sizes and rates come from `nova_words`, as everywhere in NovaOS.

use nova_words::{count, decimal};

/// A share 0..=1 as whole percent: «37 %»; below one, «<1 %» rather than «0 %» for something that runs.
pub fn pct(share: f32) -> String {
    let p = share * 100.0;
    if p > 0.0 && p < 0.5 {
        return "<1 %".into();
    }
    format!("{} %", p.round() as i64)
}

/// A share with one decimal below 10 %: what a process takes («0,4 %», «12 %»).
pub fn fine_pct(share: f32) -> String {
    let p = share * 100.0;
    if p < 0.05 {
        "0 %".into()
    } else if p < 9.95 {
        format!("{} %", decimal(p as f64, 1))
    } else {
        format!("{} %", p.round() as i64)
    }
}

pub fn celsius(c: f32) -> String {
    format!("{} °C", c.round() as i64)
}

pub fn ghz(g: f32) -> String {
    format!("{} ГГц", decimal(g as f64, 2))
}

pub fn watts(w: f32) -> String {
    if w < 9.95 { format!("{} Вт", decimal(w as f64, 1)) } else { format!("{} Вт", w.round() as i64) }
}

/// The number of [`watts`] alone, for a big figure with the unit beside it.
pub fn watts_figure(w: f32) -> String {
    if w < 9.95 { decimal(w as f64, 1) } else { format!("{}", w.round() as i64) }
}

/// «3 д 4 ч», «5 ч 12 мин», «12 мин», «40 с».
pub fn span(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs / 3600 % 24, secs / 60 % 60);
    if d > 0 {
        format!("{d} д {h} ч")
    } else if h > 0 {
        format!("{h} ч {m} мин")
    } else if m > 0 {
        format!("{m} мин")
    } else {
        format!("{secs} с")
    }
}

/// «629 процессов».
pub fn processes(n: usize) -> String {
    count(n, ["процесс", "процесса", "процессов"])
}

pub fn threads(n: usize) -> String {
    count(n, ["поток", "потока", "потоков"])
}

/// The local time of day of a journal entry, µs since the epoch: «14:07».
pub fn clock(time_us: u64) -> String {
    let secs = (time_us / 1_000_000) as libc::time_t;
    // Safety: localtime_r fills `tm` from `secs` and touches nothing else.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&secs, &mut tm).is_null() } {
        return String::new();
    }
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

/// Rpm with a thin space every three digits: «1 065».
pub fn rpm(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_people_say_them() {
        assert_eq!(pct(0.374), "37 %");
        assert_eq!(pct(0.001), "<1 %");
        assert_eq!(pct(0.0), "0 %");
        assert_eq!(fine_pct(0.004), "0,4 %");
        assert_eq!(fine_pct(0.123), "12 %");
        assert_eq!(watts(7.26), "7,3 Вт");
        assert_eq!(watts(61.4), "61 Вт");
        assert_eq!(ghz(5.656), "5,66 ГГц");
        assert_eq!(rpm(1065), "1\u{2009}065");
        assert_eq!(rpm(411), "411");
    }

    #[test]
    fn spans_take_their_two_biggest_units() {
        assert_eq!(span(40), "40 с");
        assert_eq!(span(12 * 60 + 5), "12 мин");
        assert_eq!(span(5 * 3600 + 12 * 60), "5 ч 12 мин");
        assert_eq!(span(3 * 86_400 + 4 * 3600 + 59), "3 д 4 ч");
        assert_eq!(processes(629), "629 процессов");
        assert_eq!(threads(2), "2 потока");
    }

    #[test]
    fn journal_times_are_hours_and_minutes() {
        let t = clock(1_700_000_000_000_000);
        assert_eq!(t.len(), 5, "{t}");
        assert_eq!(&t[2..3], ":");
    }
}
