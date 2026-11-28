// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a chat's answers leave to a person, read off their words, and the
//! close subtask's report in its fixed form.
//!
//! 2026-11-14, live: «Проверить и закрыть» archived three chats whose last
//! answers still said what was left (394: «Что осталось за пользователем»
//! and eight decisions, the last «Вливать ли PR 1494»; 344: «Живьём это ещё
//! не проверялось»; 368: «Не доказано», «Не проверено») and took the close
//! subtasks' «✅» while their own reports said «Не проверено: …» and «За
//! вами: …». The service read only a direct question (`SessionInfo::asks`).
//! Now:
//!
//! - [`left_open`]: lines of an answer that leave a decision, a check or a
//!   promise to a person (and the list under such a heading). Only the
//!   person can take them back, so the button never archives over them and
//!   no subtask is started for them: the note names them.
//! - [`report`]: a close subtask ends its answer with two lines, «Не
//!   проверено: …» and «За человеком: …». Its «✅» counts only when both are
//!   there and both say nothing is left.
//!
//! Words, not facts: a false «left» only keeps a chat open for the person's
//! «×»; a missed one is what this module exists to stop.

use crate::hub::asks::words::{is_item, YOURS};

/// Words that leave something to a person, in the languages Помощник speaks,
/// besides the decision left to them ([`YOURS`]).
const LEFT: &[&str] = &[
    "осталось за",
    "осталось проверить",
    "осталось сделать",
    "за вами:",
    "за человеком:",
    "за пользователем",
    "ждёт вашего",
    "ждут вашего",
    "ждёт решения",
    "не проверено",
    "не проверял",
    "не проверялось",
    "не тестировал",
    "не тестировалось",
    "не протестирован",
    "не доказано",
    "вживую не",
    "живьём не",
    "не подтвержден",
    "залишилося за",
    "вирішувати вам",
    "не перевірено",
    "за людиною:",
    "left for the user",
    "left for you",
    "left to you",
    "left to a person",
    "for a person:",
    "up to you",
    "not verified",
    "not checked",
    "not tested",
    "not proven",
    "zostáva na vás",
    "neoverené",
];

/// The most lines [`left_open`] quotes, and the longest quote.
const MOST: usize = 10;
const QUOTE: usize = 160;

/// The lines of `answer` that leave something to a person, quoted; a
/// heading among them («## Что осталось за пользователем», «За вами:»)
/// brings the list under it.
pub(in crate::hub) fn left_open(answer: &str) -> Vec<String> {
    let lines: Vec<&str> = answer.lines().map(str::trim).collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() && out.len() < MOST {
        let line = lines[i];
        i += 1;
        if !said_left(line) || is_report_none(line) {
            continue;
        }
        out.push(quote(line));
        // A heading: the items under it are what is left.
        if line.starts_with('#') || line.trim_end_matches(['*', ' ']).ends_with(':') {
            // Its list, blank lines between items or after the heading allowed.
            while i < lines.len() && (lines[i].is_empty() || is_item(lines[i])) && out.len() < MOST {
                if !lines[i].is_empty() {
                    out.push(quote(lines[i]));
                }
                i += 1;
            }
        }
    }
    out
}

fn said_left(line: &str) -> bool {
    let low = line.to_lowercase();
    LEFT.iter().chain(YOURS).any(|w| low.contains(w))
}

/// A line of the close subtask's report that says nothing is left: no
/// reason to keep the chat («За человеком: ничего»).
fn is_report_none(line: &str) -> bool {
    report_line(line).is_some_and(|(_, value)| nothing(value))
}

fn quote(line: &str) -> String {
    let line = line.replace("**", "");
    let line = line.trim_start_matches(['#', ' ', '*', '-', '•']).trim();
    let mut q: String = line.chars().take(QUOTE).collect();
    if line.chars().count() > QUOTE {
        q.push('…');
    }
    q
}

/// The two lines of a close subtask's report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::hub) enum Part {
    /// «Не проверено: …»
    Unchecked,
    /// «За человеком: …»
    ForPerson,
}

/// What a close subtask's answer says in its report, or why it is no report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::hub) enum Report {
    /// Both lines say nothing is left.
    Clean,
    /// A line of the report is missing.
    Missing(Part),
    /// What a line says is left.
    Left(Part, String),
}

/// Lines a report begins with, by part.
const UNCHECKED: [&str; 4] = ["не проверено:", "not checked:", "не перевірено:", "neoverené:"];
const FOR_PERSON: [&str; 4] = ["за человеком:", "for a person:", "за людиною:", "na človeku:"];
/// Words that say nothing is left.
const NOTHING: [&str; 16] = [
    "ничего", "нет", "—", "-", "nothing", "none", "нічого", "немає", "nič", "nie je",
    "ничего не осталось", "ничего не осталось за человеком", "nothing left", "нічого не залишилося", "nič nezostáva", "всё проверено",
];

/// The part and the value of a report line, if `line` is one.
fn report_line(line: &str) -> Option<(Part, &str)> {
    let line = line.trim().trim_start_matches(['-', '*', '•', ' ']).trim_start_matches("**");
    let low = line.to_lowercase();
    let at = |heads: &[&str]| heads.iter().find(|h| low.starts_with(*h)).map(|h| line[h.len()..].trim_start_matches(['*', ' ']).trim());
    at(&UNCHECKED).map(|v| (Part::Unchecked, v)).or_else(|| at(&FOR_PERSON).map(|v| (Part::ForPerson, v)))
}

/// Whether a report's value says nothing is left: one of [`NOTHING`] whole —
/// «— Bluetooth-гарнитура» or «ничего, кроме переподключения» say something.
fn nothing(value: &str) -> bool {
    let v = value.trim().trim_end_matches(['.', '!']).to_lowercase();
    NOTHING.contains(&v.as_str())
}

/// The report: the answer's last two lines that say something, when they are
/// «Не проверено: …» and «За человеком: …» in this order; with the rest of
/// the answer, whose earlier report lines are words like any other.
fn split(answer: &str) -> (Option<[String; 2]>, String) {
    let lines: Vec<&str> = answer.lines().collect();
    let said: Vec<usize> = (0..lines.len()).filter(|&i| !lines[i].trim().is_empty()).collect();
    let pair = match said.as_slice() {
        [.., a, b] => match (report_line(lines[*a]), report_line(lines[*b])) {
            (Some((Part::Unchecked, u)), Some((Part::ForPerson, f))) => Some((*a, *b, [u.to_string(), f.to_string()])),
            _ => None,
        },
        _ => None,
    };
    match pair {
        Some((a, b, values)) => {
            let rest: Vec<&str> = lines.iter().enumerate().filter(|(i, _)| *i != a && *i != b).map(|(_, l)| *l).collect();
            (Some(values), rest.join("\n"))
        }
        None => (None, answer.to_string()),
    }
}

/// What a close subtask's latest answer still holds, read on a later press:
/// none for a clean «✅» (or no answer yet); else what its report and words
/// leave, or, for a «❌» that names nothing, its first line.
pub(in crate::hub) fn held(answer: &str) -> Vec<String> {
    let first = answer.lines().map(str::trim).find(|l| !l.is_empty());
    let Some(first) = first else { return Vec::new() };
    let mut out = left_open(&body(answer));
    match report(answer) {
        Report::Left(part, what) => out.push(format!("{}: {what}", if part == Part::Unchecked { "Не проверено" } else { "За человеком" })),
        Report::Clean | Report::Missing(_) => {}
    }
    if out.is_empty() && !(first.starts_with('✅') && report(answer) == Report::Clean) {
        out.push(quote(first));
    }
    out
}

/// `answer` without its report: the words the report must agree with.
/// Report lines before the last pair stay (an earlier «Не проверено: X»
/// is not undone by a later «ничего»).
pub(in crate::hub) fn body(answer: &str) -> String {
    split(answer).1
}

/// The close subtask's report in `answer`: its last two lines.
pub(in crate::hub) fn report(answer: &str) -> Report {
    let Some([unchecked, person]) = split(answer).0 else {
        let has = |p: Part| answer.lines().any(|l| report_line(l).is_some_and(|(q, _)| q == p));
        return Report::Missing(if has(Part::Unchecked) { Part::ForPerson } else { Part::Unchecked });
    };
    if !nothing(&unchecked) {
        return Report::Left(Part::Unchecked, quote(&unchecked));
    }
    if !nothing(&person) {
        return Report::Left(Part::ForPerson, quote(&person));
    }
    Report::Clean
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_394_left_to_the_user_is_found_with_its_list() {
        let answer = "**Этапы.** Нулевой — четыре опыта.\n\n## Что осталось за пользователем\n\n1. Срок удалённого доступа.\n2. Ретрансляторы.\n\
            8. Вливать ли PR 1494 в main.\n\nДокументы: docs/PHONE.md";
        let left = left_open(answer);
        assert_eq!(left[0], "Что осталось за пользователем");
        assert!(left.iter().any(|l| l.starts_with("8. Вливать ли PR 1494")), "{left:?}");
        assert!(!left.iter().any(|l| l.contains("Документы")));
    }

    #[test]
    fn checks_left_undone_are_found_too() {
        assert_eq!(left_open("Микрофон вернётся сам.\nЖивьём это ещё не проверялось: настоящего обрыва не было.").len(), 1, "344");
        assert_eq!(left_open("- **Не доказано:** причина в самом PipeWire.\n- **Не проверено:** правило WirePlumber.").len(), 2, "368");
        assert!(left_open("Готово: PR влит, установлено, проверено тест-сеансом.").is_empty());
        assert!(left_open("Не проверено: ничего\nЗа человеком: ничего").is_empty(), "a clean report leaves nothing");
    }

    #[test]
    fn nothing_in_the_report_does_not_undo_what_the_answer_says_is_left() {
        let said = "✅ Пройдена.\n- Главное — переподключение — вживую не проверял: Wi‑Fi не отключить.\n\
            Не проверено: ничего\nЗа человеком: ничего";
        assert_eq!(report(said), Report::Clean, "the two lines alone look clean");
        assert_eq!(left_open(&body(said)), ["Главное — переподключение — вживую не проверял: Wi‑Fi не отключить."]);
        assert!(left_open(&body("✅ Проверил вход и выход.\nНе проверено: ничего\nЗа человеком: ничего")).is_empty());
    }

    #[test]
    fn a_subtasks_yes_counts_only_with_a_clean_report() {
        assert_eq!(report("✅ Проверил вживую.\n- Не проверено: ничего\n- За человеком: ничего."), Report::Clean);
        assert_eq!(report("✅ Живая проверка пройдена"), Report::Missing(Part::Unchecked), "no report: no proof");
        let r422 = "✅ Пройдена.\nНе проверено: переподключение после обрыва сети — Wi‑Fi не отключить\nЗа человеком: ничего";
        assert!(matches!(report(r422), Report::Left(Part::Unchecked, v) if v.starts_with("переподключение")));
        assert!(matches!(report("✅\n**Не проверено:** —\n**За человеком:** решить, вливать ли PR"), Report::Left(Part::ForPerson, _)));
    }

    #[test]
    fn only_the_last_pair_is_the_report_and_earlier_lines_count() {
        let twice = "✅\nНе проверено: Bluetooth-гарнитура\nЗа человеком: подключить гарнитуру\nНе проверено: ничего\nЗа человеком: ничего";
        assert_eq!(report(twice), Report::Clean);
        assert_eq!(left_open(&body(twice)).len(), 2, "the earlier pair is left: {:?}", left_open(&body(twice)));
        assert!(matches!(report("✅\nЗа человеком: ничего\nНе проверено: ничего"), Report::Missing(_)), "out of order");
        assert!(matches!(report("✅\nНе проверено: ничего\nЗа человеком: ничего\nСпасибо!"), Report::Missing(_)), "not last");
    }

    #[test]
    fn more_ways_to_leave_something_and_nothing_left_is_nothing() {
        for said in ["За человеком: проверить Bluetooth-гарнитуру", "Осталось проверить переподключение", "Требуется ваше решение", "Гарнитура не тестировалась"] {
            assert_eq!(left_open(said).len(), 1, "{said}");
        }
        assert_eq!(report("✅\nНе проверено: ничего не осталось\nЗа человеком: ничего"), Report::Clean);
        let dash = "✅\nНе проверено: — Bluetooth-гарнитура\nЗа человеком: — подключить гарнитуру и проверить звук";
        assert!(matches!(report(dash), Report::Left(Part::Unchecked, _)), "a dash before something is something");
        assert!(matches!(report("✅\nНе проверено: ничего, кроме переподключения\nЗа человеком: ничего"), Report::Left(Part::Unchecked, _)));
        assert!(!held(dash).is_empty());
        assert!(left_open("Не проверено: ничего не осталось").is_empty());
    }

    #[test]
    fn a_close_subtasks_no_holds_on_the_next_press() {
        assert!(held("").is_empty(), "no answer yet");
        assert!(held("✅ Проверил.\nНе проверено: ничего\nЗа человеком: ничего").is_empty());
        assert_eq!(held("❌ Нужна гарнитура.\nНе проверено: ничего\nЗа человеком: ничего"), ["❌ Нужна гарнитура."]);
        assert_eq!(held("❌\nНе проверено: Bluetooth\nЗа человеком: ничего"), ["Не проверено: Bluetooth"]);
    }
}
