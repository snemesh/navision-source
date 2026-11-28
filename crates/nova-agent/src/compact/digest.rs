// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A digest as the model writes it and as the files keep it: the working
//! state — points with ids that last from digest to digest (`[D3]`
//! decisions, `[P2]` the user's preferences and requirements, `[Q5]` open
//! questions, `[T7]` tasks and promises; a task's also `[G1]` its goal,
//! `[W4]` what was done, `[B1]` its branch and PR, `[V2]` what was
//! checked: which kinds a conversation keeps is its [`super::shape`]) —
//! what was closed since the last one, and the chronicle of the stretch,
//! each point citing the journal's seqs (`#5312`). Any kind reads back
//! whatever the shape asked, so nothing a digest kept is lost to a reader.
//!
//! The model is not trusted to keep what it was given: [`check`] puts back
//! every open point of the state before that the new one neither keeps nor
//! closes, and counts references to seqs the journal does not have.

use std::collections::HashSet;

/// A kind of open points: its id's letter, its section's heading, and the
/// words a heading of it has (the model may write it in the user's language).
pub struct Kind {
    pub letter: char,
    pub heading: &'static str,
    words: &'static [&'static str],
}

const fn kind(letter: char, heading: &'static str, words: &'static [&'static str]) -> Kind {
    Kind { letter, heading, words }
}

/// Every kind of open points, in the order a state is written in.
pub const KINDS: [Kind; 8] = [
    kind('G', "Goal", &["goal", "цель"]),
    kind('D', "Decisions", &["decision", "решени"]),
    kind('P', "Preferences and requirements of the user", &["preference", "requirement", "предпочт", "требован"]),
    kind('W', "Done so far", &["done", "сделан"]),
    kind('Q', "Open questions", &["question", "вопрос", "open", "открыт"]),
    kind('T', "Tasks and promises", &["task", "promise", "задач", "обещан"]),
    kind('B', "Branch, PR and commits", &["branch", "ветк", "commit", "коммит"]),
    kind('V', "Verified", &["verif", "провер", "tested"]),
];

/// The kind of `letter`.
pub fn kind_of(letter: char) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.letter == letter)
}
pub const CLOSED: &str = "Closed since the last digest";
pub const CHRONICLE: &str = "Chronicle";

/// What a point the check put back says of itself.
pub const KEPT_MARK: &str = "(kept by NovaOS's check: the newer digest left it out)";

/// One point of the state: its id («D3») and its text, references included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    pub id: String,
    pub text: String,
}

impl Point {
    /// The kind's letter of its id.
    pub fn kind(&self) -> char {
        self.id.chars().next().unwrap_or('?')
    }
}

/// A digest read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Digest {
    /// The working state, in the order of [`KINDS`] as written.
    pub open: Vec<Point>,
    pub closed: Vec<Point>,
    pub chronicle: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Open(char),
    Closed,
    Chronicle,
    Other,
}

fn section(heading: &str) -> Section {
    let h = heading.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| h.contains(w));
    match () {
        _ if has(&["closed", "закрыт"]) => Section::Closed,
        _ if has(&["chronicle", "хроник"]) => Section::Chronicle,
        _ => KINDS.iter().find(|k| has(k.words)).map_or(Section::Other, |k| Section::Open(k.letter)),
    }
}

/// A point's id at the start of a bullet (`[D3] …`): its letter, its
/// number, and the text after it.
fn id_of(bullet: &str) -> Option<(char, u32, &str)> {
    let rest = bullet.strip_prefix('[')?;
    let end = rest.find(']')?;
    let id = &rest[..end];
    let letter = id.chars().next().filter(|c| kind_of(*c).is_some())?;
    let n = id[1..].parse().ok()?;
    Some((letter, n, rest[end + 1..].trim_start()))
}

/// Read a digest: the model's answer or a digest's file (its head lines
/// before the first section are left out). `None`: no section of a digest
/// in it at all, so it is not one.
pub fn parse(text: &str) -> Option<Digest> {
    let mut digest = Digest::default();
    let mut at = None;
    let mut chronicle = Vec::new();
    // Bullets with no id get the next number of their kind.
    let mut unnamed: Vec<(usize, char, bool)> = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.trim_start().strip_prefix("## ") {
            at = Some(section(heading));
            continue;
        }
        let Some(now) = at else { continue };
        match now {
            Section::Chronicle => chronicle.push(line),
            Section::Other => {}
            Section::Open(_) | Section::Closed => {
                let kind = if let Section::Open(k) = now { k } else { '?' };
                let points = if now == Section::Closed { &mut digest.closed } else { &mut digest.open };
                let trimmed = line.trim();
                if let Some(bullet) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
                    match id_of(bullet) {
                        Some((letter, n, text)) => points.push(Point { id: format!("{letter}{n}"), text: text.to_string() }),
                        None if bullet.trim().is_empty() || is_none(bullet) => {}
                        None => {
                            unnamed.push((points.len(), kind, now == Section::Closed));
                            points.push(Point { id: String::new(), text: bullet.trim().to_string() });
                        }
                    }
                } else if !trimmed.is_empty() {
                    if let Some(last) = points.last_mut() {
                        last.text.push(' ');
                        last.text.push_str(trimmed);
                    }
                }
            }
        }
    }
    at?;
    let letters: Vec<char> = KINDS.iter().map(|k| k.letter).collect();
    let mut next = next_ids(&digest.open.iter().chain(&digest.closed).cloned().collect::<Vec<_>>(), &letters);
    // A closed one with no id closes nothing the check knows: it stays as said.
    for (at, letter, _) in unnamed.into_iter().filter(|(_, _, closed)| !closed) {
        let Some(n) = next.iter_mut().find(|(k, _)| *k == letter).map(|(_, n)| n) else { continue };
        digest.open[at].id = format!("{letter}{n}");
        *n += 1;
    }
    digest.chronicle = chronicle.join("\n").trim().to_string();
    Some(digest)
}

/// «- none», «- нет»: an empty section said in words.
fn is_none(bullet: &str) -> bool {
    matches!(bullet.trim().trim_end_matches('.').to_lowercase().as_str(), "none" | "нет" | "—" | "-" | "n/a")
}

/// The number each kind of `letters` gets for its next new point: past the highest so far.
pub fn next_ids(points: &[Point], letters: &[char]) -> Vec<(char, u32)> {
    letters
        .iter()
        .map(|k| {
            let most = points.iter().filter(|p| p.kind() == *k).filter_map(|p| p.id[1..].parse::<u32>().ok()).max().unwrap_or(0);
            (*k, most + 1)
        })
        .collect()
}

/// The `#seq` references in `text`.
pub fn cites(text: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('#') {
        rest = &rest[at + 1..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse() {
            out.push(n);
        }
    }
    out
}

/// What the check found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    /// The ids of open points of the state before, put back.
    pub restored: Vec<String>,
    /// References to seqs the journal does not have (past `last_seq`, or 0).
    pub doubtful: u32,
}

/// Check `new` against the open points `before` of the state before it:
/// what it neither keeps open nor closes goes back in, marked
/// ([`KEPT_MARK`]). The journal ends at `last_seq`.
pub fn check(before: &[Point], new: &mut Digest, last_seq: u64) -> Check {
    let known: HashSet<String> = new.open.iter().chain(&new.closed).map(|p| p.id.clone()).collect();
    let mut restored = Vec::new();
    for point in before.iter().filter(|p| !known.contains(&p.id)) {
        let text = match point.text.contains(KEPT_MARK) {
            true => point.text.clone(),
            false => format!("{} {KEPT_MARK}", point.text),
        };
        new.open.push(Point { id: point.id.clone(), text });
        restored.push(point.id.clone());
    }
    // Back in its kind's order, the points of a kind as they were.
    new.open.sort_by_key(|p| KINDS.iter().position(|k| k.letter == p.kind()).unwrap_or(KINDS.len()));
    let all = new.open.iter().chain(&new.closed).map(|p| p.text.as_str()).chain([new.chronicle.as_str()]);
    let doubtful = all.flat_map(cites).filter(|&s| s == 0 || s > last_seq).count();
    Check { restored, doubtful: u32::try_from(doubtful).unwrap_or(u32::MAX) }
}

/// The working state as a new session and the next digest read it.
pub fn state(open: &[Point]) -> String {
    let mut out = String::new();
    for kind in &KINDS {
        let points: Vec<&Point> = open.iter().filter(|p| p.kind() == kind.letter).collect();
        if points.is_empty() {
            continue;
        }
        out.push_str(&format!("## {}\n", kind.heading));
        for p in points {
            out.push_str(&format!("- [{}] {}\n", p.id, p.text));
        }
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// A digest's sections as its file keeps them, after its head lines.
pub fn body(digest: &Digest) -> String {
    let mut out = state(&digest.open);
    if !digest.closed.is_empty() {
        out.push_str(&format!("\n\n## {CLOSED}\n"));
        for p in &digest.closed {
            match p.id.is_empty() {
                true => out.push_str(&format!("- {}\n", p.text)),
                false => out.push_str(&format!("- [{}] {}\n", p.id, p.text)),
            }
        }
    }
    if !digest.chronicle.is_empty() {
        out.push_str(&format!("\n\n## {CHRONICLE}\n{}\n", digest.chronicle));
    }
    out.trim_start().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "Here is the digest.\n\n## Decisions\n- [D1] Dispatcher on Codex until Claude's limit resets (#5245)\n\
- Voice stays on Soniox (#5301)\n\n## Предпочтения пользователя\n- [P1] Отвечать по-русски, коротко (#12)\n  и без воды\n\n\
## Open questions\n- none\n\n## Tasks and promises\n- [T4] Merge PR 1448 by train (#5400)\n\n## Closed\n- [Q2] answered: restart after 22:00 (#5390)\n\n\
## Chronicle\n- 03:10 user asked about context (#5246–#5260)\n- 04:00 task 348 reported (#5300)";

    #[test]
    fn a_digest_reads_its_points_with_ids_and_bullets_without_one_get_the_next_number() {
        let d = parse(ANSWER).unwrap();
        let ids: Vec<&str> = d.open.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["D1", "D2", "P1", "T4"]);
        assert_eq!(d.open[2].text, "Отвечать по-русски, коротко (#12) и без воды", "a continued line joins its point");
        assert_eq!(d.closed, [Point { id: "Q2".into(), text: "answered: restart after 22:00 (#5390)".into() }]);
        assert!(d.chronicle.starts_with("- 03:10") && d.chronicle.ends_with("(#5300)"));
        assert_eq!(cites(&d.chronicle), [5246, 5260, 5300]);
        assert_eq!(parse("Sorry, I cannot help with that."), None, "no section: not a digest");
        assert_eq!(next_ids(&d.open, &['D', 'P', 'Q', 'T']), [('D', 3), ('P', 2), ('Q', 1), ('T', 5)]);
    }

    #[test]
    fn the_check_puts_back_what_the_new_digest_neither_keeps_nor_closes() {
        let before = parse("## Decisions\n- [D1] on Codex\n## Open questions\n- [Q2] when to restart\n- [Q3] which voice\n## Tasks\n- [T4] PR 1448").unwrap().open;
        let mut new = parse(ANSWER).unwrap();
        let found = check(&before, &mut new, 6000);
        assert_eq!(found.restored, ["Q3"], "Q2 was closed, D1 and T4 kept");
        let q3 = new.open.iter().find(|p| p.id == "Q3").unwrap();
        assert!(q3.text.starts_with("which voice") && q3.text.contains(KEPT_MARK));
        let kinds: String = new.open.iter().map(Point::kind).collect();
        assert_eq!(kinds, "DDPQT", "back in its section");
        assert_eq!(found.doubtful, 0);
        let mut again = parse("## Decisions\n- [D1] on Codex (#7000)").unwrap();
        let found = check(&new.open, &mut again, 6000);
        assert_eq!(found.doubtful, 1, "a seq past the journal's end");
        assert_eq!(again.open.iter().filter(|p| p.text.contains(KEPT_MARK)).count(), 4);
        assert_eq!(again.open.iter().filter(|p| p.text.matches(KEPT_MARK).count() > 1).count(), 0, "marked once however often kept");
    }

    #[test]
    fn a_tasks_kinds_read_in_either_language_and_keep_their_order() {
        let d = parse("## Цель\n- [G1] починить сжатие (#3)\n## Сделано\n- [W1] policy.rs (#9)\n## Ветка и PR\n- [B1] nova/s466, PR 1620 (#20)\n\
            ## Что проверено\n- [V1] cargo test (#21)\n## Открытые вопросы и что осталось\n- [Q1] Настройки (#22)").unwrap();
        assert_eq!(d.open.iter().map(Point::kind).collect::<String>(), "GWBVQ", "as written");
        let mut kept = d.clone();
        check(&d.open, &mut kept, 30);
        assert_eq!(kept.open.iter().map(Point::kind).collect::<String>(), "GWQBV", "the state's order");
        assert!(state(&kept.open).starts_with("## Goal\n- [G1]"));
    }

    #[test]
    fn a_file_reads_back_as_the_digest_it_keeps() {
        let d = parse(ANSWER).unwrap();
        let file = format!("# Digest 7 · level 0\nJournal #5246–#5980.\n\n{}", body(&d));
        assert_eq!(parse(&file).unwrap(), d);
        assert!(state(&d.open).starts_with("## Decisions\n- [D1]"));
        assert!(!state(&d.open).contains("Open questions"), "an empty section is left out");
    }
}
