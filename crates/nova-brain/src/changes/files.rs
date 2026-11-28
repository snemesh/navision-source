// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Файлы»: the shown chat's folder as a tree, as Claude Code's file pane —
//! folders open in place, a file opens to its text in the pane, and the
//! folder or a file opens in an editor of the machine («Открыть в VS Code»).
//!
//! Nothing is read while the pane is closed. Each draw asks
//! ([`BrainApp::want_files`]) for what it shows and does not have: the
//! folder, each open folder in it, the chosen file. A read is a short
//! thread of its own; its answer comes through a channel and wakes the
//! window. What was read is read again after the agent ends a call or a
//! turn (it may have changed the files), and only what is shown. A folder
//! keeps [`MOST_ITEMS`] names, a file [`MOST_LINES`] lines of
//! [`MOST_BYTES`] at most: the pane is for looking, not for a dump.

use crate::BrainApp;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

/// The most names one folder lists.
pub const MOST_ITEMS: usize = 2000;
/// The most of a file read, in bytes and in lines.
pub const MOST_BYTES: u64 = 512 * 1024;
pub const MOST_LINES: usize = 2000;
/// What is not listed: the repository's own store.
const UNLISTED: &[&str] = &[".git"];

/// A name in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub dir: bool,
}

/// A row of the tree as the pane draws it: how deep, its path from the
/// chat's folder, and whether it is an open folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub open: bool,
}

/// A file's text as read: its lines, or why there are none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    Lines { lines: Vec<String>, cut: bool },
    /// Not text (a picture, a program).
    Binary,
    Unreadable(String),
}

/// An editor of the machine that opens a folder: its program and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ide {
    pub program: PathBuf,
    pub name: &'static str,
}

/// Editors looked for, by program, in the order they are offered.
const IDES: &[(&str, &str)] = &[
    ("code", "VS Code"),
    ("cursor", "Cursor"),
    ("zed", "Zed"),
    ("codium", "VSCodium"),
    ("rustrover", "RustRover"),
    ("idea", "IntelliJ IDEA"),
    ("pycharm", "PyCharm"),
    ("subl", "Sublime Text"),
];

/// What a read was of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Of {
    Dir(String),
    File(String),
    Ides,
}

enum Answer {
    Dir(Result<Vec<Item>, String>),
    File(Text),
    Ides(Vec<Ide>),
}

/// The pane's side of the files.
pub struct Files {
    /// The folder shown: the chat's.
    root: Option<PathBuf>,
    /// The folders open, by their path from the root ("" is the root).
    open: HashSet<String>,
    /// What each folder holds, and the ends of calls it was read after.
    listed: HashMap<String, (u64, Result<Vec<Item>, String>)>,
    /// The file shown, and its text once read.
    pub chosen: Option<String>,
    text: Option<(String, u64, Text)>,
    /// The editors found, once looked for.
    ides: Option<Vec<Ide>>,
    /// The pane's scroll from the top (the tree's or the file's).
    pub scroll: f32,
    /// Calls and turns the agent ended since: each may have changed files.
    turns: u64,
    asked: HashSet<Of>,
    tx: Sender<(Option<PathBuf>, u64, Of, Answer)>,
    rx: Receiver<(Option<PathBuf>, u64, Of, Answer)>,
}

impl Default for Files {
    fn default() -> Self {
        let (tx, rx) = channel();
        let open = [String::new()].into_iter().collect();
        Files { root: None, open, listed: HashMap::new(), chosen: None, text: None, ides: None, scroll: 0.0, turns: 0, asked: HashSet::new(), tx, rx }
    }
}

impl Files {
    /// The agent ended a call or a turn: what is shown may be old.
    pub(crate) fn stale(&mut self) {
        self.turns += 1;
    }

    /// The tree as shown: the open folders' names under them, folders first.
    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        self.rows_of("", 0, &mut out);
        out
    }

    fn rows_of(&self, dir: &str, depth: usize, out: &mut Vec<Row>) {
        let Some((_, Ok(items))) = self.listed.get(dir) else { return };
        for item in items {
            let path = if dir.is_empty() { item.name.clone() } else { format!("{dir}/{}", item.name) };
            let open = item.dir && self.open.contains(&path);
            out.push(Row { depth, path: path.clone(), name: item.name.clone(), dir: item.dir, open });
            if open {
                self.rows_of(&path, depth + 1, out);
            }
        }
    }

    /// The root's listing, or an open folder's, failed: why (a host that
    /// did not answer reads as an empty folder otherwise).
    pub fn failed(&self) -> Option<&str> {
        self.listed.iter().filter(|(dir, _)| dir.is_empty() || self.open.contains(*dir)).find_map(|(_, (_, l))| l.as_ref().err()).map(String::as_str)
    }

    /// Read again the folders whose listing failed.
    pub(crate) fn retry(&mut self) {
        self.listed.retain(|_, (_, l)| l.is_ok());
    }

    /// Nothing of the root is read yet.
    pub fn reading(&self) -> bool {
        !self.listed.contains_key("")
    }

    /// Open folder `path`, or fold it.
    pub fn toggle(&mut self, path: &str) {
        if !self.open.remove(path) {
            self.open.insert(path.to_string());
        }
    }

    /// The chosen file's text, once read.
    pub fn text(&self) -> Option<&Text> {
        self.text.as_ref().filter(|(p, ..)| Some(p) == self.chosen.as_ref()).map(|(_, _, t)| t)
    }

    /// The chat's folder.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// The editors found; none until looked for.
    pub fn ides(&self) -> &[Ide] {
        self.ides.as_deref().unwrap_or(&[])
    }

    /// What is shown and not read for this end of the agent's calls.
    fn due(&self) -> Vec<Of> {
        let old = |d: &&String| self.listed.get(*d).is_none_or(|(t, _)| *t != self.turns);
        let mut out: Vec<Of> = self.open.iter().filter(|d| d.is_empty() || self.shown_dir(d)).filter(old).map(|d| Of::Dir(d.clone())).collect();
        if let Some(f) = &self.chosen {
            if self.text.as_ref().is_none_or(|(p, t, _)| p != f || *t != self.turns) {
                out.push(Of::File(f.clone()));
            }
        }
        if self.ides.is_none() {
            out.push(Of::Ides);
        }
        out.retain(|o| !self.asked.contains(o));
        out
    }

    /// Folder `dir` shows: every folder over it is open and listed.
    fn shown_dir(&self, dir: &str) -> bool {
        let mut at = dir;
        while let Some((up, _)) = at.rsplit_once('/') {
            if !self.open.contains(up) {
                return false;
            }
            at = up;
        }
        self.listed.contains_key("")
    }

    /// Take the answers in; true when something changed.
    pub(crate) fn take(&mut self) -> bool {
        let mut changed = false;
        while let Ok((root, turns, of, answer)) = self.rx.try_recv() {
            self.asked.remove(&of);
            changed = true;
            if root != self.root && of != Of::Ides {
                continue;
            }
            match (of, answer) {
                (Of::Dir(d), Answer::Dir(items)) => {
                    self.listed.insert(d, (turns, items));
                }
                (Of::File(f), Answer::File(text)) => self.text = Some((f, turns, text)),
                (_, Answer::Ides(found)) => self.ides = Some(found),
                _ => {}
            }
        }
        changed
    }

    /// Show `root` (a chat's folder): another one starts afresh.
    fn show(&mut self, root: PathBuf) {
        if self.root.as_ref() != Some(&root) {
            self.root = Some(root);
            self.open = [String::new()].into_iter().collect();
            self.listed.clear();
            (self.chosen, self.text, self.scroll) = (None, None, 0.0);
        }
    }
}

/// The first `most` of `items` as the tree shows them: folders first,
/// then files, by name. Sorted before it is cut: a folder too big shows
/// its first names, not whichever the disk told first (#2283).
fn first(mut items: Vec<Item>, most: usize) -> Vec<Item> {
    items.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    items.truncate(most);
    items
}

/// What folder `dir` holds: folders first, then files, by name; the
/// repository's store left out.
fn list(dir: &Path) -> Result<Vec<Item>, String> {
    let names: Vec<(String, bool)> = match dir.to_str().and_then(crate::remote::of) {
        Some(_) => crate::remote::files::list(dir)?,
        None => std::fs::read_dir(dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .filter_map(|e| {
                // A link to a folder opens as one.
                let dir = e.file_type().ok()?.is_dir() || (e.file_type().ok()?.is_symlink() && e.path().is_dir());
                Some((e.file_name().to_string_lossy().into_owned(), dir))
            })
            .collect(),
    };
    let listed = names.into_iter().filter(|(name, _)| !UNLISTED.contains(&name.as_str()));
    Ok(first(listed.map(|(name, dir)| Item { name, dir }).collect(), MOST_ITEMS))
}

/// The text of the file at `path`, its first lines.
pub fn read_text(path: &Path) -> Text {
    let (bytes, size) = match first_bytes(path) {
        Ok(read) => read,
        Err(e) => return Text::Unreadable(e),
    };
    if bytes.contains(&0) {
        return Text::Binary;
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.lines().take(MOST_LINES).map(|l| l.replace('\t', "    ")).collect();
    let cut = size > MOST_BYTES || text.lines().count() > MOST_LINES;
    if cut && size > MOST_BYTES {
        lines.pop();
    }
    Text::Lines { lines, cut }
}

/// The file's first [`MOST_BYTES`] and its size: here, or on its host.
fn first_bytes(path: &Path) -> Result<(Vec<u8>, u64), String> {
    use std::io::Read;
    if path.to_str().and_then(crate::remote::of).is_some() {
        return crate::remote::files::read(path, MOST_BYTES);
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut bytes = Vec::new();
    file.take(MOST_BYTES).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok((bytes, size))
}

/// The editors of [`IDES`] found on `PATH`.
fn find_ides() -> Vec<Ide> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    IDES.iter().filter_map(|(program, name)| dirs.iter().map(|d| d.join(program)).find(|p| p.is_file()).map(|program| Ide { program, name })).collect()
}

impl BrainApp {
    /// «Файлы» is drawn: read what it shows and does not have. Never waits.
    pub fn want_files(&mut self) {
        let Some(cwd) = self.current_info().map(|s| PathBuf::from(&s.cwd)) else { return };
        self.changes.files.show(cwd.clone());
        let due = self.changes.files.due();
        self.read_files(cwd, due);
    }

    /// The editors of the machine, for the chat's menu: looked for once.
    pub fn want_ides(&mut self) {
        let due = if self.changes.files.ides.is_none() && !self.changes.files.asked.contains(&Of::Ides) { vec![Of::Ides] } else { Vec::new() };
        self.read_files(self.changes.files.root.clone().unwrap_or_default(), due);
    }

    fn read_files(&mut self, cwd: PathBuf, due: Vec<Of>) {
        let files = &mut self.changes.files;
        for of in due {
            files.asked.insert(of.clone());
            let (tx, wake, turns, root) = (files.tx.clone(), self.wake.clone(), files.turns, cwd.clone());
            let spawned = nova_jobs::spawn("nova-brain-files", wake, move || {
                let answer = match &of {
                    Of::Dir(d) => Answer::Dir(list(&root.join(d))),
                    Of::File(f) => Answer::File(read_text(&root.join(f))),
                    Of::Ides => Answer::Ides(find_ides()),
                };
                let _ = tx.send((Some(root), turns, of, answer));
            });
            if let Err(err) = spawned {
                tracing::error!(%err, "cannot read the chat's files");
                break;
            }
        }
    }

    /// A file of the tree is chosen: its text is shown in the pane.
    pub fn choose_file(&mut self, path: Option<&str>) {
        self.changes.files.chosen = path.map(str::to_string);
        self.changes.files.scroll = 0.0;
        self.want_files();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(a: &mut BrainApp) {
        nova_jobs::rest(&a.wake);
        a.changes.files.take();
        assert!(a.changes.files.asked.is_empty(), "every file asked for is read");
    }

    #[test]
    fn an_open_folder_that_could_not_be_read_says_so_and_is_read_again_on_retry() {
        let mut f = Files::default();
        f.listed.insert(String::new(), (0, Ok(vec![Item { name: "sub".into(), dir: true }])));
        f.listed.insert("sub".into(), (0, Err("Connection refused".into())));
        assert_eq!(f.failed(), None, "a folded folder's failure shows nothing");
        f.toggle("sub");
        assert_eq!(f.failed(), Some("Connection refused"), "not an empty folder");
        f.retry();
        assert!(f.failed().is_none() && f.listed.contains_key(""), "asked again, the root kept");
    }

    #[test]
    fn a_folder_too_big_shows_its_first_names() {
        // The disk tells names in its own order: here the last ones first.
        let told = (0..5).rev().map(|i| Item { name: format!("f{i}"), dir: false }).chain([Item { name: "zz".into(), dir: true }]).collect();
        let names: Vec<String> = first(told, 3).into_iter().map(|i| i.name).collect();
        assert_eq!(names, ["zz", "f0", "f1"], "the folder, then the first files by name");
    }

    #[test]
    fn the_tree_lists_folders_first_opens_in_place_and_reads_again_after_a_turn() {
        let dir = std::env::temp_dir().join(format!("nova-brain-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/ui")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join("README.md"), "# Сайт\n").unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {\n\tprintln!();\n}\n").unwrap();
        std::fs::write(dir.join("logo.png"), [0x89, b'P', b'N', b'G', 0, 1]).unwrap();
        let chat = crate::NewChat { provider: crate::Provider::CLAUDE, model: None, autonomy: crate::Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-tree.sock".into(), chat, std::sync::Arc::new(|| {}));
        use nova_agent::wire::{Role, SessionInfo, State};
        let cwd = dir.to_string_lossy().into();
        a.sessions = vec![SessionInfo { goal: None, talk: false, remote: None, account: None, id: 1, provider: crate::Provider::CLAUDE, cwd, model: None, autonomy: crate::Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }];
        a.current = Some(1);
        a.want_files();
        wait(&mut a);
        let names = |a: &BrainApp| a.changes.files.rows().iter().map(|r| format!("{}{}", "  ".repeat(r.depth), r.name)).collect::<Vec<_>>();
        assert_eq!(names(&a), ["src", "logo.png", "README.md"], "folders first, .git left out");
        a.changes.files.toggle("src");
        a.want_files();
        wait(&mut a);
        assert_eq!(names(&a), ["src", "  ui", "  main.rs", "logo.png", "README.md"]);
        a.want_files();
        assert!(a.changes.files.asked.is_empty(), "nothing read again while nothing changed");
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        a.changes.files.stale();
        a.want_files();
        wait(&mut a);
        assert!(names(&a).contains(&"  lib.rs".to_string()), "read again after the agent's call");
        a.choose_file(Some("src/main.rs"));
        wait(&mut a);
        assert_eq!(a.changes.files.text(), Some(&Text::Lines { lines: vec!["fn main() {".into(), "    println!();".into(), "}".into()], cut: false }));
        assert_eq!(read_text(&dir.join("logo.png")), Text::Binary);
        let _ = std::fs::remove_dir_all(dir);
    }
}
