// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A limit's window by its name, for every place that shows one (the
//! limit chip and its menu in Помощник, Settings → Ассистент): how long it
//! is, what people call it («Неделя · Fable») and in which order windows go.
//!
//! The names are the providers': Claude's `seven_day`, `seven_day_opus`,
//! `seven_day:Fable` (a model's week from `limits[]`, [`super::claude`])
//! and `five_hour`; Codex's length in minutes, `300m`, `10080m:Spark`.
//!
//! Since November 2026 Claude's subscriptions are limited by the week
//! only: the week of all models and the week of one model (Fable). Its
//! `five_hour` comes `null` and is not waited for; should a server send it
//! again, it is named and shown like any other window. Codex still has a
//! five-hour window of its own.

use crate::words::usage as w;

/// How long a window is, in minutes, by its name; 0: not known.
pub fn minutes(name: &str) -> i64 {
    let base = name.split(':').next().unwrap_or(name);
    match base {
        "five_hour" => 300,
        b if b.starts_with("seven_day") => 10_080,
        b => b.strip_suffix('m').and_then(|n| n.parse().ok()).unwrap_or(0),
    }
}

/// The model a window counts alone («seven_day_opus» → «Opus»,
/// «seven_day:Fable» → «Fable»); `None`: every model's.
pub fn model(name: &str) -> Option<String> {
    match name.split_once(':') {
        Some((_, model)) => Some(model.to_string()),
        None => name.strip_prefix("seven_day_").map(capital),
    }
}

/// A window as people call it: «seven_day» → «Неделя», «seven_day:Fable»
/// → «Неделя · Fable», «seven_day_opus» → «Неделя · Opus», «five_hour» and
/// Codex's «300m» → «5 часов», «2880m» → «2 дн.»; an unknown name as it is.
pub fn name(window: &str) -> String {
    let base = match minutes(window) {
        0 => return window.replace('_', " "),
        300 => w::five_hours().into(),
        10_080 => w::week().into(),
        m if m % 1440 == 0 => w::days(m / 1440),
        m if m % 60 == 0 => w::hours(m / 60),
        m => w::minutes(m),
    };
    match model(window) {
        Some(model) => format!("{base} · {model}"),
        None => base,
    }
}

/// Where a window goes among an account's: the week of all models first —
/// the limit of a Claude subscription now — then any other window of all
/// models, longest first (Codex's five hours), then the models' own weeks.
pub fn order(window: &str) -> (bool, std::cmp::Reverse<i64>) {
    (model(window).is_some(), std::cmp::Reverse(minutes(window)))
}

fn capital(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_read_by_their_length_and_model() {
        let names = ["seven_day", "seven_day:Fable", "seven_day_opus", "five_hour", "300m", "10080m:Spark", "2880m", "120m", "90m", "odd_thing"];
        let read: Vec<String> = names.iter().map(|n| name(n)).collect();
        assert_eq!(read, ["Неделя", "Неделя · Fable", "Неделя · Opus", "5 часов", "5 часов", "Неделя · Spark", "2 дн.", "2 ч", "90 мин", "odd thing"]);
        assert_eq!((minutes("seven_day:Fable"), minutes("300m"), minutes("odd")), (10_080, 300, 0));
    }

    /// Claude's answer of November 2026 has the week and Fable's week; the
    /// week of all models is the first a menu shows, whatever comes first.
    #[test]
    fn the_week_of_all_models_goes_first() {
        let mut claude = ["seven_day:Fable", "seven_day"];
        claude.sort_by_key(|n| order(n));
        assert_eq!(claude, ["seven_day", "seven_day:Fable"]);
        let mut codex = ["10080m:Spark", "300m", "10080m"];
        codex.sort_by_key(|n| order(n));
        assert_eq!(codex, ["10080m", "300m", "10080m:Spark"]);
    }
}
