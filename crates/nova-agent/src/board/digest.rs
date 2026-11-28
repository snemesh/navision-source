// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The digest of a project's board a session reads as it starts and by its
//! `project` tool: the project's goal, its own work, the works beside it —
//! who does each, where it stands, what it owns, on which branch — and the
//! notes that stand, those written for it first.
//!
//! It goes into the context of every session of the project, so it is cut
//! to [`DIGEST_CHARS`] and says how much it left out. Words written on one
//! model server are not told to a session on another ([`Reader::reads`]):
//! such a reader sees that the work or note is there, never its text.

use super::stand::{overlap, Facts, Stand};
use super::{Author, Board, Item, Kind, Note};
use crate::words::board as w;

/// The digest is at most this many characters.
///
/// - Why: every session of the project pays for it in its context.
/// - What it cuts: neighbours and notes that did not fit, the least
///   pressing last; the last line says how many.
/// - Who sees it: the session, which reads the whole board with its tool.
pub const DIGEST_CHARS: usize = 8000;

/// Who reads the digest.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reader<'a> {
    /// The session; `None`: the user.
    pub session: Option<u64>,
    /// The model server it runs on; `None`: a subscription.
    pub profile: Option<&'a str>,
}

impl Reader<'_> {
    /// Whether the words `author` wrote may be told to this reader: its
    /// own, the user's reading, and words written where it runs itself.
    pub fn reads(&self, author: &Author) -> bool {
        self.session.is_none() || self.session == author.session || self.profile == author.profile.as_deref()
    }
}

/// Where a work's session is, for a neighbour to look at its work.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// Its branch; empty: none of its own.
    pub branch: String,
    /// Its folder (a worktree of its own, or the project's).
    pub folder: String,
}

/// The digest of `board` (project `name`) for `me`; `facts` and `place`
/// tell of a work's session.
pub fn digest(board: &Board, name: &str, me: Reader, facts: &impl Fn(u64) -> Option<Facts>, place: &impl Fn(u64) -> Option<Place>) -> String {
    let mine = me.session.and_then(|s| board.item_of(s));
    let mut heading = vec![w::head(name)];
    if !board.goal.is_empty() && board.goal_author.as_ref().is_none_or(|a| me.reads(a)) {
        heading.push(w::goal(&board.goal));
    }
    if let Some(item) = mine {
        heading.push(w::yours(&work(board, item, me, facts, &|_| None, false)));
    }
    let rule = w::rule();
    // Reserve the footer before fitting even the heading and the reader's own work.
    let footer = rule.chars().count() + w::more(usize::MAX).chars().count() + 1;
    let mut room = DIGEST_CHARS - footer;
    let mut out = Vec::new();
    for line in heading {
        let Some(limit) = room.checked_sub(2) else { break };
        // cut can add an ellipsis, and a newline follows every heading line.
        let shown = if line.chars().count() > limit + 1 { crate::cut(&line, limit) } else { line };
        room -= shown.chars().count() + 1;
        out.push(shown);
    }
    let mut left = 0;

    let mut others: Vec<(&Item, Stand)> = board.items.iter().filter(|i| mine.is_none_or(|m| m.id != i.id)).map(|i| (i, board.stand(i, facts))).collect();
    others.sort_by_key(|(_, stand)| pressing(*stand));
    let lines: Vec<String> = others.iter().map(|(item, _)| format!("- {}", work(board, item, me, facts, place, true))).collect();
    left += take(&mut out, lines, Some(w::neighbours()), &mut room);

    let mut notes: Vec<&Note> = board.standing().collect();
    notes.sort_by_key(|n| (near(n, mine), std::cmp::Reverse(n.at), std::cmp::Reverse(n.id)));
    let lines: Vec<String> = notes.iter().map(|n| format!("- {}", note(n, me))).collect();
    left += take(&mut out, lines, Some(w::notes()), &mut room);

    if left > 0 {
        out.push(w::more(left));
    }
    out.push(rule.to_string());
    out.join("\n")
}

/// Adds `lines` under `head` while they fit `room`; how many did not.
fn take(out: &mut Vec<String>, lines: Vec<String>, mut head: Option<&str>, room: &mut usize) -> usize {
    let mut left = 0;
    for line in lines {
        let cost = line.chars().count() + 1 + head.map_or(0, |h| h.chars().count() + 1);
        // Once one did not fit, the rest are left out too: the order is by what presses most.
        if left > 0 || cost > *room {
            left += 1;
            continue;
        }
        if let Some(head) = head.take() {
            out.push(head.to_string());
        }
        *room -= cost;
        out.push(line);
    }
    left
}

/// The order of the neighbours: what a session must know of first.
fn pressing(stand: Stand) -> u8 {
    match stand {
        Stand::AtWork => 0,
        Stand::Waits => 1,
        Stand::Rests | Stand::Gone | Stand::Unknown => 2,
        Stand::Ready => 3,
        Stand::Planned => 4,
        Stand::Reached => 5,
        Stand::Dropped => 6,
    }
}

/// How near a note is to the reader's work: written for it, about what it
/// owns, or neither.
fn near(note: &Note, mine: Option<&Item>) -> u8 {
    match mine {
        Some(item) if note.for_items.contains(&item.id) => 0,
        Some(item) if note.about.iter().any(|a| item.owns.iter().any(|o| overlap(a, o))) => 1,
        _ => 2,
    }
}

/// One work in a line: «w2 «клиент» — задача 14, в работе; области: …; после: w1; ветка nova/s14».
fn work(board: &Board, item: &Item, me: Reader, facts: &impl Fn(u64) -> Option<Facts>, place: &impl Fn(u64) -> Option<Place>, who: bool) -> String {
    let stand = board.stand(item, facts);
    let show = item.visible(me.session.is_none(), |a| me.reads(a));
    let mut line = match show.title {
        true => format!("{} «{}»", item.id, item.title),
        false => format!("{} ({})", item.id, w::hidden()),
    };
    let mut first = vec![];
    if let Some(session) = item.session.filter(|_| who) {
        first.push(w::task(session));
    }
    first.push(stand.word().to_string());
    line.push_str(&format!(" — {}", first.join(", ")));
    let mut more = vec![];
    if !item.done_when.is_empty() && show.done_when {
        more.push(w::done_when(&item.done_when));
    }
    if !item.owns.is_empty() && (item.writers.owns.is_none() || show.owns) {
        more.push(w::owns(&item.owns.join(", ")));
    }
    if !item.after.is_empty() {
        let before = |id: &String| board.item(id).map_or(id.clone(), |b| format!("{} ({})", b.id, board.stand(b, facts).word()));
        more.push(w::after(&item.after.iter().map(before).collect::<Vec<_>>().join(", ")));
    }
    if let Some(at) = item.session.filter(|_| stand.open()).and_then(place) {
        if !at.branch.is_empty() {
            more.push(w::branch(&at.branch));
        }
        if !at.folder.is_empty() {
            more.push(w::folder(&at.folder));
        }
    }
    for part in more {
        line.push_str(&format!("; {part}"));
    }
    line
}

/// One note in a line: «#7 договорённость, задача 14, для w3: «…»».
fn note(note: &Note, me: Reader) -> String {
    let kind = match note.kind {
        Kind::Decision => w::decision(),
        Kind::Contract => w::contract(),
        Kind::Finding => w::finding(),
        Kind::Unknown => w::note(),
    };
    let mut head = vec![format!("#{} {kind}", note.id), note.author.session.map_or(w::the_user().to_string(), w::task)];
    if !note.for_items.is_empty() {
        head.push(w::for_works(&note.for_items.join(", ")));
    }
    if !note.about.is_empty() {
        head.push(note.about.join(", "));
    }
    match me.reads(&note.author) {
        true => format!("{}: «{}»", head.join(", "), note.text),
        false => format!("{}: {}", head.join(", "), w::hidden()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Plan;
    use super::*;
    use crate::ledger::Status;

    fn board() -> Board {
        let mut b = Board::of("p");
        b.set_goal("Телефон управляет компьютером").unwrap();
        let plan = |title: &str, owns: &[&str], after: &[&str]| Plan {
            title: Some(title.into()),
            done_when: Some("тест зелёный".into()),
            owns: Some(owns.iter().map(|s| s.to_string()).collect()),
            after: Some(after.iter().map(|s| s.to_string()).collect()),
            ..Plan::default()
        };
        b.plan(plan("контракт", &["crates/nova-phone"], &[]), Author::default(), 1).unwrap();
        b.plan(plan("клиент", &["ios"], &["w1"]), Author::default(), 2).unwrap();
        b.plan(plan("проверка", &[], &["w2"]), Author::default(), 3).unwrap();
        b.start("w1", 12).unwrap();
        b.start("w2", 14).unwrap();
        b
    }

    fn facts(s: u64) -> Option<Facts> {
        match s {
            12 => Some(Facts { goal: Some(Status::Reached), ..Facts::default() }),
            14 => Some(Facts { at_work: true, ..Facts::default() }),
            _ => None,
        }
    }

    fn place(s: u64) -> Option<Place> {
        Some(Place { branch: format!("nova/s{s}"), folder: format!("/p/.nova/worktrees/s{s}") })
    }

    #[test]
    fn a_task_reads_its_work_its_neighbours_and_the_notes_for_it_first() {
        let mut b = board();
        b.note(Kind::Decision, "общее решение", &[], &[], Author { session: Some(12), profile: None }, 5).unwrap();
        b.note(Kind::Contract, "формат снимка — WebP", &[], &["w2".into()], Author { session: Some(12), profile: None }, 4).unwrap();
        let text = digest(&b, "Телефон", Reader { session: Some(14), profile: None }, &facts, &place);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], w::head("Телефон"));
        assert_eq!(lines[1], w::goal("Телефон управляет компьютером"));
        assert!(lines[2].starts_with(&w::yours("w2 «клиент»")) && lines[2].contains(&w::after(&format!("w1 ({})", w::reached()))), "{}", lines[2]);
        assert!(!lines[2].contains(&w::task(14)) && !lines[2].contains("nova/s14"), "its own work needs no place: {}", lines[2]);
        let at = |what: &str| lines.iter().position(|l| l.contains(what)).unwrap_or_else(|| panic!("{what}: {text}"));
        assert!(at("w3 «проверка»") < at("w1 «контракт»"), "what is still owed goes before what is reached");
        assert!(lines[at("w1 «контракт»")].contains(&w::task(12)) && !lines[at("w1 «контракт»")].contains("nova/s12"), "a reached work's branch is past");
        assert!(at("формат снимка") < at("общее решение"), "the note for its work first, though older");
        assert!(lines[at("формат снимка")].contains(&w::for_works("w2")));
        assert_eq!(*lines.last().unwrap(), w::rule());
    }

    #[test]
    fn a_neighbour_at_work_tells_its_branch_and_folder() {
        let b = board();
        let text = digest(&b, "Телефон", Reader { session: Some(12), profile: None }, &facts, &place);
        let line = text.lines().find(|l| l.contains("w2 «клиент»")).unwrap();
        for what in [w::task(14), w::at_work().to_string(), w::owns("ios"), w::branch("nova/s14"), w::folder("/p/.nova/worktrees/s14")] {
            assert!(line.contains(&what), "{what}: {line}");
        }
    }

    #[test]
    fn words_of_another_model_server_are_not_told() {
        let mut b = Board::of("p");
        let local = Author { session: Some(5), profile: Some("Local".into()) };
        b.plan(Plan { title: Some("секрет".into()), owns: Some(vec!["docs".into()]), ..Plan::default() }, local.clone(), 1).unwrap();
        b.note(Kind::Finding, "тайные слова", &["docs".into()], &[], local, 2).unwrap();
        let none = |_: u64| None;
        let no_place = |_: u64| None;
        let cloud = digest(&b, "П", Reader { session: Some(9), profile: None }, &none, &no_place);
        assert!(!cloud.contains("секрет") && !cloud.contains("тайные слова"), "{cloud}");
        assert!(cloud.contains(w::hidden()) && cloud.contains(&w::owns("docs")), "it is there, and what it owns is no word of its author: {cloud}");
        for reader in [Reader { session: Some(9), profile: Some("Local") }, Reader { session: Some(5), profile: None }, Reader::default()] {
            let text = digest(&b, "П", reader, &none, &no_place);
            assert!(text.contains("секрет") && text.contains("тайные слова"), "the same server, its author and the user read it: {text}");
        }
    }

    #[test]
    fn a_long_board_is_cut_and_says_how_much_it_left_out() {
        let mut b = board();
        for n in 0..40 {
            b.note(Kind::Decision, &format!("{n} {}", "слово ".repeat(90)), &[], &[], Author::default(), n).unwrap();
        }
        let text = digest(&b, "Телефон", Reader { session: Some(14), profile: None }, &facts, &place);
        assert!(text.chars().count() <= DIGEST_CHARS, "{}", text.chars().count());
        let lines: Vec<&str> = text.lines().collect();
        let shown = lines.iter().filter(|l| l.starts_with("- #")).count();
        assert!(shown > 5 && shown < 40, "{shown}");
        assert_eq!(lines[lines.len() - 2], w::more(40 - shown));
        assert!(lines.iter().any(|l| l.starts_with("- #40 ")) && !lines.iter().any(|l| l.starts_with("- #1 ")), "the newest are kept: {text}");
        assert_eq!(*lines.last().unwrap(), w::rule());
    }

    #[test]
    fn review_own_work_cannot_exceed_digest_limit() {
        let mut b = Board::of("p");
        let paths = (0..100).map(|n| format!("crates/component-{n}/src/{}", "nested/".repeat(16))).collect();
        let plan = Plan { title: Some("Подсистемы".into()), owns: Some(paths), ..Plan::default() };
        let id = b.plan(plan, Default::default(), 1).unwrap();
        b.start(&id, 7).unwrap();
        let me = Reader { session: Some(7), profile: None };
        let digest = digest(&b, "Проект", me, &|_| Some(Facts::default()), &|_| None);
        let length = digest.chars().count();
        assert!(length <= DIGEST_CHARS, "digest is {length} characters, limit is {DIGEST_CHARS}");
    }

}
