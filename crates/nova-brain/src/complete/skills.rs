// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CLI's own commands for `/` in the draft, beside the window's. What
//! a chat's Claude Code said it offers ([`crate::Event::Commands`]) is the
//! list ([`super::offered`]), kept here for the folder so a new chat there
//! has it before its CLI starts. Before any did, the skill files stand in:
//! the skills and custom commands of the chat's project
//! (`<folder>/.claude/skills/*/SKILL.md`, `<folder>/.claude/commands/*.md`)
//! and the user's (the same under `$CLAUDE_CONFIG_DIR`, else `~/.claude`),
//! and a few commands of Claude Code itself that work in its `-p` mode. The
//! files are read on a short thread of their own when `/` is first typed
//! in a folder (and again when the list is older than [`STALE`]), never on
//! the window's; a skill taken goes into the draft as `/name `, for the CLI
//! to run.

use super::offered::{self, Offer};
use crate::Waker;
use nova_agent::CliCommand;
use std::{
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

/// A list older than this is read again when `/` is typed anew: a skill
/// written since shows up without restarting the window.
const STALE: Duration = Duration::from_secs(30);
/// The most skills read from one folder: a list, not a library.
const MOST: usize = 200;
/// The most bytes of a skill's file read for its frontmatter.
const HEAD: u64 = 8 * 1024;
/// The folders whose CLI's list is kept for a new chat there: those the
/// user works in this session of the window. Past it the least recent goes
/// (a list is some 40 KB); it is told again when a chat there starts.
const FOLDERS: usize = 16;

/// Where a skill comes from: the list says it at its right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The chat's project (`.claude/` of its folder).
    Project,
    /// The user's own (`~/.claude/`).
    Mine,
    /// Claude Code's own command.
    Cli,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    /// Its name after `/`.
    pub name: String,
    /// What it does: its `description`, cut to its first sentence.
    pub about: String,
    pub source: Source,
    /// Its file (`SKILL.md`, a command's `.md`); none for the CLI's own.
    pub path: Option<PathBuf>,
}

/// A command's name and what it says it does.
pub type CliOwn = (&'static str, fn() -> &'static str);

/// Claude Code's commands that do their work in a `-p` session: what they
/// do, as the list says it.
pub const CLI: [CliOwn; 5] = [
    ("compact", crate::words::composer::skills::compact),
    // The window's own: [`crate::aside`].
    ("btw", crate::words::composer::skills::btw),
    ("code-review", crate::words::composer::skills::code_review),
    ("security-review", crate::words::composer::skills::security_review),
    ("init", crate::words::composer::skills::init),
];

/// The read list of one folder.
#[derive(Default)]
pub struct SkillIndex {
    folder: Option<String>,
    list: Arc<Vec<Skill>>,
    reading: Option<Receiver<Vec<Skill>>>,
    read: Option<Instant>,
    /// What chats' CLIs said they offer, by folder, the latest first; and
    /// the entry (session, seq) the first came from.
    told: Vec<(String, Arc<Vec<CliCommand>>)>,
    told_at: Option<(u64, u64)>,
}

impl SkillIndex {
    /// The skills of `folder` are wanted: read them unless the list is
    /// fresh or being read. `wake` wakes the window when it is done.
    pub fn want(&mut self, folder: &str, wake: &Waker) {
        let same = self.folder.as_deref() == Some(folder);
        let fresh = self.read.is_some_and(|at| at.elapsed() < STALE);
        if same && (self.reading.is_some() || fresh) {
            return;
        }
        if !same {
            self.list = Arc::default();
        }
        self.folder = Some(folder.to_string());
        let (tx, rx) = channel();
        let (root, wake) = (PathBuf::from(folder), wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-skills", wake, move || {
            let _ = tx.send(read_all(&root, user_home().as_deref()));
        });
        self.reading = spawned.is_ok().then_some(rx);
    }

    /// Take in a finished read. True when the list changed.
    pub fn pump(&mut self) -> bool {
        let Some(rx) = &self.reading else { return false };
        match rx.try_recv() {
            Ok(list) => {
                self.list = Arc::new(list);
                self.reading = None;
                self.read = Some(Instant::now());
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.reading = None;
                false
            }
        }
    }

    pub fn list(&self) -> &[Skill] {
        &self.list
    }

    /// The `/` list's offers for `folder`: what the shown chat's CLI told
    /// (`told`, with the entry it came in), else what a chat's CLI there
    /// told before, else the skill files.
    pub fn offers(&mut self, folder: &str, told: Option<((u64, u64), &[CliCommand])>) -> Vec<Offer> {
        if let Some((at, commands)) = told {
            if self.told_at != Some(at) || self.told.first().is_none_or(|(f, _)| f != folder) {
                self.told.retain(|(f, _)| f != folder);
                self.told.insert(0, (folder.to_string(), Arc::new(commands.to_vec())));
                self.told.truncate(FOLDERS);
                self.told_at = Some(at);
            }
        }
        match self.told.iter().find(|(f, _)| f == folder) {
            Some((_, commands)) => offered::from_cli(commands, &self.list),
            None => offered::from_files(&self.list),
        }
    }
}

/// The user's folder of Claude Code: `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
pub(crate) fn user_home() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(dir.into());
    }
    std::env::var_os("HOME").map(|h| Path::new(&h).join(".claude"))
}

/// The project's skills, then the user's not shadowed by them, then the CLI's.
fn read_all(folder: &Path, user: Option<&Path>) -> Vec<Skill> {
    let mut out = read_dir(&folder.join(".claude"), Source::Project);
    if let Some(user) = user.filter(|u| *u != folder.join(".claude")) {
        for s in read_dir(user, Source::Mine) {
            if !out.iter().any(|o| o.name == s.name) {
                out.push(s);
            }
        }
    }
    for (name, about) in CLI {
        if !out.iter().any(|o| o.name == name) {
            out.push(Skill { name: name.into(), about: about().into(), source: Source::Cli, path: None });
        }
    }
    out
}

/// The skills (`skills/NAME/SKILL.md`) and commands (`commands/NAME.md`)
/// of one `.claude` folder (or a plugin's own folder), by name.
pub(crate) fn read_dir(dot: &Path, source: Source) -> Vec<Skill> {
    let mut out = skills_in(&dot.join("skills"), source);
    if let Ok(read) = std::fs::read_dir(dot.join("commands")) {
        for e in read.flatten().take(MOST) {
            let path = e.path();
            if path.extension().is_some_and(|x| x == "md") {
                if let (Some(stem), Some(head)) = (path.file_stem(), head_of(&path)) {
                    out.push(Skill { name: stem.to_string_lossy().into_owned(), about: front(&head).1, source, path: Some(path.clone()) });
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// The skills in `dir`: its folders with a `SKILL.md`, unsorted.
pub(crate) fn skills_in(dir: &Path, source: Source) -> Vec<Skill> {
    let mut out = Vec::new();
    if let Ok(read) = std::fs::read_dir(dir) {
        for e in read.flatten().take(MOST) {
            let file = e.path().join("SKILL.md");
            if let Some(head) = head_of(&file) {
                let dir = e.file_name().to_string_lossy().into_owned();
                let (name, about) = front(&head);
                out.push(Skill { name: name.unwrap_or(dir), about, source, path: Some(file) });
            }
        }
    }
    out
}

/// The first [`HEAD`] bytes of `path` as text; a letter the cut splits is
/// left out (#2508), a file that is not UTF-8 is none.
fn head_of(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(HEAD).read_to_end(&mut bytes).ok()?;
    match String::from_utf8(bytes) {
        Ok(text) => Some(text),
        // Only the last letter is cut short: the rest is the text.
        Err(e) if e.utf8_error().error_len().is_none() => {
            let whole = e.utf8_error().valid_up_to();
            let mut bytes = e.into_bytes();
            bytes.truncate(whole);
            String::from_utf8(bytes).ok()
        }
        Err(_) => None,
    }
}

/// The `name` and `description` of a file's YAML frontmatter; without
/// one, its first line of words is what it does.
fn front(text: &str) -> (Option<String>, String) {
    let mut lines = text.lines();
    let (mut name, mut about) = (None, String::new());
    if lines.next().map(str::trim) == Some("---") {
        for line in lines.by_ref() {
            if line.trim() == "---" {
                break;
            }
            if let Some(v) = line.strip_prefix("name:") {
                name = Some(unquote(v)).filter(|v| !v.is_empty());
            } else if let Some(v) = line.strip_prefix("description:") {
                about = unquote(v);
            }
        }
    } else {
        lines = text.lines();
    }
    if about.is_empty() {
        about = lines.map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or_default().to_string();
    }
    (name, first_sentence(&about))
}

fn unquote(v: &str) -> String {
    v.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string()
}

/// What it does up to its first «. » or «: », as a list line says it.
fn first_sentence(text: &str) -> String {
    let cut = [". ", " — ", ": "].iter().filter_map(|p| text.find(p)).min().unwrap_or(text.len());
    text[..cut].trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-brain-skills-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn frontmatter_names_a_skill_and_says_what_it_does() {
        let (name, about) = front("---\nname: check-live\ndescription: \"Проверить своё изменение глазами. Потом отчёт.\"\n---\n# Body\n");
        assert_eq!((name.as_deref(), about.as_str()), (Some("check-live"), "Проверить своё изменение глазами"));
        let (name, about) = front("# Release notes\n\nWrite them.\n");
        assert_eq!((name, about.as_str()), (None, "Release notes"), "no frontmatter: its first line");
    }

    #[test]
    fn the_project_s_come_first_and_shadow_the_user_s() {
        let p = folder("project");
        let u = folder("user");
        for (root, name, about) in [(&p.join(".claude"), "novaos-dev", "Как дорабатывать NovaOS"), (&u, "novaos-dev", "old"), (&u, "pdf", "PDF files")] {
            std::fs::create_dir_all(root.join("skills").join(name)).unwrap();
            std::fs::write(root.join("skills").join(name).join("SKILL.md"), format!("---\ndescription: {about}\n---\n")).unwrap();
        }
        std::fs::create_dir_all(u.join("commands")).unwrap();
        std::fs::write(u.join("commands").join("ship.md"), "Ship the branch\n").unwrap();
        let all = read_all(&p, Some(&u));
        let names: Vec<_> = all.iter().map(|s| (s.name.as_str(), s.source)).collect();
        assert_eq!(&names[..3], [("novaos-dev", Source::Project), ("pdf", Source::Mine), ("ship", Source::Mine)]);
        assert_eq!(all[0].about, "Как дорабатывать NovaOS", "the project's, not the user's");
        assert!(names.contains(&("compact", Source::Cli)), "Claude Code's own after them");
        let _ = (std::fs::remove_dir_all(&p), std::fs::remove_dir_all(&u));
    }

    /// #2508: a SKILL.md over the head read whose cut falls inside a
    /// Cyrillic letter is still listed (its frontmatter is in the first
    /// lines), not dropped because the cut head is not valid UTF-8.
    #[test]
    fn a_long_russian_skill_is_listed() {
        let d = folder("long-russian");
        std::fs::create_dir_all(d.join("skills/ru")).unwrap();
        // The frontmatter, then «ж» (2 bytes each) placed so byte 8192 splits one.
        let mut body = String::from("---\nname: ru\ndescription: Русский навык\n---\n");
        if body.len() % 2 == 0 {
            body.push('x');
        }
        while body.len() < 9000 {
            body.push('ж');
        }
        assert!(!body.is_char_boundary(HEAD as usize), "the cut lands inside a letter");
        std::fs::write(d.join("skills/ru/SKILL.md"), &body).unwrap();
        let found = skills_in(&d.join("skills"), Source::Mine);
        let _ = std::fs::remove_dir_all(&d);
        let listed: Vec<_> = found.iter().map(|s| (s.name.as_str(), s.about.as_str())).collect();
        assert_eq!(listed, [("ru", "Русский навык")], "a long Russian SKILL.md is dropped from the list");
    }
}
