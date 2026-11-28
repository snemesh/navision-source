// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Блокнот вкуса»: what the user liked and disliked in the agents' work,
//! kept across sessions and agents (Claude, Codex, ACP — not one CLI's own
//! memory). A note is a file of its own (the date, the fragment, the
//! conclusion, why, how to apply it) and a line of the index; every new
//! session hears the newest lines of the index in its instructions
//! ([`instructions`]) and reads a note whole when it needs it.
//!
//! Notes are written by `nova-mcp`'s `note_taste` (the agent's tool, after
//! a reaction: [`crate::reaction`]) and read by `nova-agentd` when an
//! agent starts. The index is only appended to, one line per write
//! (`O_APPEND`): two agents noting at once both keep their line.

use jiff::civil::DateTime as NaiveDateTime;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// The index's file in the notebook's folder.
pub const INDEX: &str = "INDEX.md";

/// The most characters of the index an agent is told: the newest lines
/// that fit. About 1 500 tokens — every session pays for them; older notes
/// stay in the folder.
pub const MOST_TOLD: usize = 6_000;

/// The most of the index read when an agent starts: far more than is
/// told ([`MOST_TOLD`]), so a notebook of years costs no more to start with.
const TAIL: u64 = 64 * 1024;

/// The most characters kept of each part of a note: a note is a thought,
/// not a transcript.
const MOST_FRAGMENT: usize = 1_500;
const MOST_CONCLUSION: usize = 300;
const MOST_REASON: usize = 800;

/// `$XDG_DATA_HOME/nova/taste`.
pub fn dir() -> PathBuf {
    nova_paths::xdg::data_home().join("nova").join("taste")
}

/// Whether the user liked it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Like,
    Dislike,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        match s.trim() {
            "like" => Some(Kind::Like),
            "dislike" => Some(Kind::Dislike),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Kind::Like => "Нравится",
            Kind::Dislike => "Не нравится",
        }
    }
}

/// One note.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub kind: Kind,
    /// The emoji the user reacted with, if a reaction led to it.
    pub emoji: Option<String>,
    /// What it is about: the fragment the user reacted to.
    pub fragment: String,
    /// What the user likes or dislikes, in a sentence: the index's line.
    pub conclusion: String,
    pub why: String,
    pub apply: String,
}

/// Write `note` into the notebook at `dir`, made at local time `at`; the
/// note's file.
pub fn write_in(dir: &Path, note: &Note, at: NaiveDateTime) -> io::Result<PathBuf> {
    let conclusion = one_line(&note.conclusion, MOST_CONCLUSION);
    if conclusion.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "conclusion is empty: say in a sentence what the user likes or dislikes"));
    }
    fs::create_dir_all(dir)?;
    let mark = note.emoji.as_deref().map(|e| format!("{e} ")).unwrap_or_default();
    let (file, mut out) = new_file(dir, at)?;
    let fragment = crate::cut(note.fragment.trim(), MOST_FRAGMENT).lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n");
    let mut body = format!("# {mark}{} — {conclusion}\n\nДата: {} {:02}:{:02}\n", note.kind.word(), day(at), at.hour(), at.minute());
    if !fragment.is_empty() {
        body.push_str(&format!("\nФрагмент:\n{fragment}\n"));
    }
    for (head, text) in [("Почему", &note.why), ("Как применять", &note.apply)] {
        let text = crate::cut(text.trim(), MOST_REASON);
        if !text.is_empty() {
            body.push_str(&format!("\n{head}: {text}\n"));
        }
    }
    out.write_all(body.as_bytes())?;
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let line = format!("- {} {mark}{}: {conclusion} ({name})\n", day(at), note.kind.word());
    fs::OpenOptions::new().create(true).append(true).open(dir.join(INDEX))?.write_all(line.as_bytes())?;
    Ok(file)
}

/// A file for a note made at `at` that no other note has: `2026-11-11-1530.md`,
/// then `-2`, `-3`… for more in the same minute.
fn new_file(dir: &Path, at: NaiveDateTime) -> io::Result<(PathBuf, fs::File)> {
    let stem = format!("{}-{:02}{:02}", day(at), at.hour(), at.minute());
    for n in 1..1000 {
        let name = if n == 1 { format!("{stem}.md") } else { format!("{stem}-{n}.md") };
        let path = dir.join(name);
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "too many notes this minute"))
}

/// «2026-11-11».
fn day(at: NaiveDateTime) -> String {
    format!("{:04}-{:02}-{:02}", at.year(), at.month(), at.day())
}

/// `text` on one line, `most` characters at most.
fn one_line(text: &str, most: usize) -> String {
    crate::cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), most)
}

/// The newest lines of the index at `dir` that fit in `most` characters,
/// oldest first; `None`: no notes yet (or the index cannot be read).
pub fn index_in(dir: &Path, most: usize) -> Option<String> {
    let text = tail(&dir.join(INDEX)).ok()?;
    let mut kept: Vec<&str> = Vec::new();
    let mut size = 0;
    for line in text.lines().rev().map(str::trim).filter(|l| l.starts_with("- ")) {
        size += line.chars().count() + 1;
        if size > most {
            break;
        }
        kept.push(line);
    }
    kept.reverse();
    (!kept.is_empty()).then(|| kept.join("\n"))
}

/// The end of the index file: [`TAIL`] bytes at most, from a line's start.
fn tail(path: &Path) -> io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // Cut into the middle of a line: that line goes.
    Ok(if len > TAIL { text.split_once('\n').map_or(String::new(), |(_, rest)| rest.to_string()) } else { text })
}

/// What an agent is told of reactions and the notebook at `dir`, its
/// `index` ([`index_in`]) among it; `tool`: it has `note_taste`, else it
/// writes the files itself.
pub fn instructions(dir: &Path, index: Option<&str>, tool: bool) -> String {
    let folder = nova_paths::xdg::tilde(dir);
    let how = if tool {
        "Write a note with the `note_taste` tool (kind like or dislike, the fragment, the conclusion in a sentence, why, \
         how to apply it)."
            .to_string()
    } else {
        format!(
            "Write a note yourself: a file {folder}/YYYY-MM-DD-HHMM.md (the date, the fragment quoted, the conclusion, why, \
             how to apply it) and a line «- YYYY-MM-DD Нравится: conclusion (file)» or «Не нравится: …» appended to {folder}/{INDEX}."
        )
    };
    let mut text = format!(
        " The user can put an emoji reaction on any fragment of this chat: it comes to you as their message beginning \
         «[Реакция пользователя …]» with the fragment and what to do. On approval (👍 ❤️ 🔥) note what exactly they liked and \
         answer in a sentence or two. On disapproval (👎 😕) or doubt (🤔) think it over yourself first — look back over the \
         conversation, give 1–3 short guesses at what is wrong and how you would improve it — then ask them; once they \
         answer, note the conclusion. Note also what they plainly tell you they like or dislike in how you work. \
         These notes are the taste notebook ({folder}), kept for every session and agent of this user. {how} \
         A note is about the decision, format or approach, not the words; do not note the same thing twice."
    );
    if let Some(index) = index {
        text.push_str(&format!(
            " Follow what the notebook says in your work; a newer note wins over an older one. Its newest notes (a note's \
             file in that folder has the details):\n<taste-notebook>\n{index}\n</taste-notebook>"
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-taste-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::strptime("%Y-%m-%d %H:%M", s).unwrap()
    }

    fn note(kind: Kind, conclusion: &str) -> Note {
        Note { kind, emoji: Some("👍".into()), fragment: "| Имя | Размер |\n|---|---|".into(), conclusion: conclusion.into(), why: "Видно сразу".into(), apply: String::new() }
    }

    #[test]
    fn a_note_is_a_file_and_a_line_of_the_index() {
        let dir = scratch("note");
        let file = write_in(&dir, &note(Kind::Like, "Сравнения —\nтаблицей"), at("2026-11-11 15:30")).unwrap();
        assert_eq!(file, dir.join("2026-11-11-1530.md"));
        let body = fs::read_to_string(&file).unwrap();
        assert!(body.starts_with("# 👍 Нравится — Сравнения — таблицей\n\nДата: 2026-11-11 15:30\n"), "{body}");
        assert!(body.contains("Фрагмент:\n> | Имя | Размер |\n> |---|---|") && body.contains("Почему: Видно сразу"), "{body}");
        assert!(!body.contains("Как применять"), "an empty part is left out");
        let second = write_in(&dir, &Note { emoji: None, ..note(Kind::Dislike, "Длинные вступления") }, at("2026-11-11 15:30")).unwrap();
        assert_eq!(second, dir.join("2026-11-11-1530-2.md"), "the same minute: another file");
        assert_eq!(
            index_in(&dir, MOST_TOLD).unwrap(),
            "- 2026-11-11 👍 Нравится: Сравнения — таблицей (2026-11-11-1530.md)\n- 2026-11-11 Не нравится: Длинные вступления (2026-11-11-1530-2.md)"
        );
        assert!(write_in(&dir, &note(Kind::Like, "  "), at("2026-11-11 15:31")).is_err(), "a note says something");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_agent_is_told_the_newest_notes_that_fit() {
        let dir = scratch("index");
        assert_eq!(index_in(&dir, MOST_TOLD), None, "no notebook yet");
        for i in 0..50 {
            write_in(&dir, &note(Kind::Like, &format!("вывод номер {i}")), at("2026-11-11 10:00")).unwrap();
        }
        let told = index_in(&dir, 500).unwrap();
        assert!(told.chars().count() <= 500);
        assert!(told.ends_with("вывод номер 49 (2026-11-11-1000-50.md)"), "the newest is kept: {told}");
        assert!(!told.contains("вывод номер 0 "), "the oldest is left out");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn instructions_name_the_tool_or_the_files_and_carry_the_index() {
        let dir = Path::new("/home/u/.local/share/nova/taste");
        let with = instructions(dir, Some("- 2026-11-11 Нравится: таблицы"), true);
        assert!(with.contains("note_taste") && with.contains("<taste-notebook>\n- 2026-11-11 Нравится: таблицы\n</taste-notebook>"), "{with}");
        assert!(with.contains("[Реакция пользователя") && with.contains("1–3 short guesses"), "{with}");
        let without = instructions(dir, None, false);
        assert!(!without.contains("note_taste") && without.contains("INDEX.md") && !without.contains("<taste-notebook>"), "{without}");
    }
}
