// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How well a task in words fits a line of the map: words compared by
//! their stems (Russian endings vary: «ночной режим», «ночного режима»),
//! which way it turns (on, or off), and the number it names.

/// Words that say nothing about which task it is.
const FILLER: [&str; 21] = [
    "и", "в", "во", "на", "с", "со", "мне", "мой", "моя", "мою", "пожалуйста", "please", "the", "a", "an", "to", "my", "for", "of", "on", "а",
];

/// Stems that turn a thing off, unless the task's own words have them
/// («выключить звук» is the task of muting, not of turning it off).
const OFF: [&str; 9] = ["выключ", "отключ", "убер", "убра", "погас", "off", "disable", "deactivate", "stop"];

/// Lowercase words, `ё` as `е`, filler dropped.
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !FILLER.contains(w))
        .map(str::to_string)
        .collect()
}

/// Two words are one when they share their stem: most of the shorter one,
/// three letters at least; short words must be the same.
pub fn same(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (la, lb) = (a.chars().count(), b.chars().count());
    let shorter = la.min(lb);
    if shorter < 3 {
        return false;
    }
    let common = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    common >= 3.max(shorter.saturating_sub(2))
}

/// How well `task` fits `phrase`, higher is better; `None`: not at all.
/// Each word of the task found counts, and a phrase found whole counts more.
pub fn fit(task: &[String], phrase: &[String]) -> Option<u32> {
    let found = task.iter().filter(|t| phrase.iter().any(|p| same(t, p))).count() as u32;
    if found == 0 {
        return None;
    }
    let covered = phrase.iter().filter(|p| task.iter().any(|t| same(t, p))).count() as u32;
    // Out of 100: the phrase's share covered; plus 100 per word of the task found.
    Some(found * 100 + covered * 100 / phrase.len().max(1) as u32)
}

/// Whether the task turns something off: an off-word that is not one of
/// the phrase's own.
pub fn off(task: &[String], phrase: &[String]) -> bool {
    task.iter().any(|t| OFF.iter().any(|o| t.starts_with(o)) && !phrase.iter().any(|p| same(t, p)))
}

/// The first whole number the task names.
pub fn number(task: &[String]) -> Option<u64> {
    task.iter().find_map(|t| t.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<String> {
        words(s)
    }

    #[test]
    fn endings_do_not_matter_and_short_words_must_be_the_same() {
        assert!(same("ночной", "ночного") && same("режим", "режиме") && same("тему", "тема") && same("темную", "темная"));
        assert!(!same("кот", "кит") && !same("wi", "wo") && !same("звук", "звезда"));
        assert_eq!(w("Включи, пожалуйста, ночной режим!"), ["включи", "ночной", "режим"]);
        assert_eq!(w("тёмная тема"), ["темная", "тема"]);
    }

    #[test]
    fn the_phrase_that_fits_best_wins() {
        let task = w("включи звук");
        let unmute = fit(&task, &w("включить звук")).unwrap();
        let mute = fit(&task, &w("выключить звук")).unwrap();
        assert!(unmute > mute, "{unmute} {mute}");
        assert_eq!(fit(&w("обои"), &w("ночной режим")), None);
        let night = fit(&w("поставь ночной режим"), &w("ночной режим")).unwrap();
        let mode = fit(&w("поставь ночной режим"), &w("режим питания")).unwrap();
        assert!(night > mode);
    }

    #[test]
    fn off_and_numbers() {
        assert!(off(&w("выключи ночной режим"), &w("ночной режим")));
        assert!(!off(&w("включи ночной режим"), &w("ночной режим")));
        assert!(!off(&w("выключи звук"), &w("выключить звук")), "the phrase's own word");
        assert!(off(&w("turn off wifi"), &w("wifi")));
        assert_eq!(number(&w("громкость 30%")), Some(30));
        assert_eq!(number(&w("громче")), None);
    }
}
