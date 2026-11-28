// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! ⌘Z and ⇧⌘Z, as Finder and Explorer have them: every finished change of
//! files leaves a step that says how to take it back — a rename is renamed
//! back, a move moves back, what was made (a copy, a new folder, an
//! archive) goes to the trash, what went to the trash comes back from it,
//! a permission change is changed back. Undoing is a job like any other;
//! when it finishes it leaves the step that redoes it.
//!
//! A copy or move that replaced something is two steps, joined: ⌘Z first
//! takes the new one away, and once that is done brings the old one back
//! from the trash to its name (#490 п.6); ⇧⌘Z does the two the other way.

use super::FilesApp;
use crate::{io::JobKind, ops::Report};
use std::{ffi::OsString, path::PathBuf};

/// The most steps kept.
const MAX_STEPS: usize = 50;

/// Who started a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    User,
    Undo,
    Redo,
}

/// A finished change and how to take it back.
#[derive(Debug, Clone, PartialEq)]
enum Change {
    Renamed { from: PathBuf, to: PathBuf },
    /// (where it was, where it is now).
    Moved(Vec<(PathBuf, PathBuf)>),
    /// Made by the change: undone into the trash.
    Made(Vec<PathBuf>),
    /// (where it was, where it is in the trash).
    Trashed(Vec<(PathBuf, PathBuf)>),
    /// The mode before and after.
    Modes { path: PathBuf, before: u32, after: u32 },
}

#[derive(Debug, Clone, PartialEq)]
struct Step {
    change: Change,
    /// What it was, for «Отменить …»: «переименование».
    what: &'static str,
    /// Taken back together with the step under it, which goes once this
    /// one is done.
    joined: bool,
}

#[derive(Debug, Default)]
pub(super) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// What the undo or redo on its way takes back.
    last_what: Option<&'static str>,
    /// The undo or redo on its way, while a step joined to it waits.
    chain: Option<Chain>,
}

/// An undo or redo of joined steps, one step at a time.
#[derive(Debug)]
struct Chain {
    origin: Origin,
    /// The jobs of the step running now.
    waiting: Vec<u64>,
    /// The step running now was joined to the one before it: so is the
    /// step it leaves.
    joined: bool,
    /// The step under it goes next.
    more: bool,
    /// None of its jobs failed or was cancelled.
    ok: bool,
}

impl History {
    fn push(stack: &mut Vec<Step>, step: Step) {
        stack.push(step);
        if stack.len() > MAX_STEPS {
            stack.remove(0);
        }
    }
}

/// The step a finished job leaves; None when it cannot be taken back (an
/// emptied trash, a deletion, nothing done).
fn step_of(job: &JobKind, report: &Report) -> Option<Step> {
    let pairs = || report.sources.iter().cloned().zip(report.done.iter().cloned()).collect::<Vec<_>>();
    let made = || (!report.done.is_empty()).then(|| Change::Made(report.done.clone()));
    let (change, what) = match job {
        JobKind::Rename { path, .. } => (Change::Renamed { from: path.clone(), to: report.done.first()?.clone() }, "переименование"),
        JobKind::Move { .. } | JobKind::MoveBack { .. } => (Change::Moved(pairs().into_iter().filter(|(a, b)| a != b).collect()), "перемещение"),
        JobKind::Copy { .. } => (made()?, "копирование"),
        JobKind::Trash { .. } => (Change::Trashed(pairs()), "перемещение в корзину"),
        JobKind::Restore { .. } => (made()?, "возврат из корзины"),
        JobKind::NewFolder { .. } | JobKind::MakeDirs { .. } => (made()?, "создание папки"),
        JobKind::NewFile { .. } | JobKind::Save { .. } => (made()?, "создание файла"),
        JobKind::Compress { .. } => (made()?, "сжатие"),
        JobKind::Extract { .. } => (made()?, "распаковку"),
        JobKind::Chmod { paths, set, clear, recursive: false, old: Some(before) } if paths.len() == 1 && !report.done.is_empty() => {
            (Change::Modes { path: paths[0].clone(), before: *before, after: (before & !clear) | set }, "изменение прав")
        }
        _ => return None,
    };
    let empty = matches!(&change, Change::Moved(v) | Change::Trashed(v) if v.is_empty());
    (!empty).then_some(Step { change, what, joined: false })
}

/// The jobs that take `change` back.
fn inverse(change: &Change) -> Vec<(JobKind, usize)> {
    match change {
        Change::Renamed { from, to } => {
            // The name as it was, byte for byte: not every name is text.
            let name = from.file_name().map(ToOwned::to_owned).unwrap_or_default();
            vec![(JobKind::Rename { path: to.clone(), name }, 1)]
        }
        Change::Moved(pairs) => {
            // One move per folder the items came from, each back under its old name.
            let mut by_dir: Vec<(PathBuf, Vec<PathBuf>, Vec<OsString>)> = Vec::new();
            for (from, to) in pairs {
                let (Some(dir), Some(name)) = (from.parent(), from.file_name()) else { continue };
                let name = name.to_owned();
                match by_dir.iter_mut().find(|(d, ..)| d == dir) {
                    Some((_, v, n)) => {
                        v.push(to.clone());
                        n.push(name);
                    }
                    None => by_dir.push((dir.to_owned(), vec![to.clone()], vec![name])),
                }
            }
            // The folder they came from may be gone (a merge emptied it): made again.
            by_dir.into_iter().map(|(dest, paths, names)| (paths.len(), JobKind::MoveBack { paths, dest, names })).map(|(n, job)| (job, n)).collect()
        }
        Change::Made(paths) => vec![(JobKind::Trash { paths: paths.clone() }, paths.len())],
        Change::Trashed(pairs) => {
            let paths: Vec<PathBuf> = pairs.iter().map(|(_, t)| t.clone()).collect();
            vec![(JobKind::Restore { paths: paths.clone() }, paths.len())]
        }
        Change::Modes { path, before, after } => vec![(JobKind::Chmod { paths: vec![path.clone()], set: *before, clear: 0o7777, recursive: false, old: Some(*after) }, 1)],
    }
}

impl FilesApp {
    /// A job finished: its step goes on the undo stack (a new change
    /// forgets what could be redone), or, for an undo, on the redo stack.
    /// `id`: the job, which may be part of a chain of joined steps.
    pub(super) fn record(&mut self, id: u64, job: &JobKind, report: &Report, origin: Origin) {
        let Some(mut step) = step_of(job, report) else { return };
        let h = &mut self.history;
        step.joined = h.chain.as_ref().is_some_and(|c| c.joined && c.waiting.contains(&id));
        match origin {
            Origin::User => {
                h.redo.clear();
                // What a «Заменить» put in the trash comes back after the new one goes.
                if !report.replaced.is_empty() {
                    History::push(&mut h.undo, Step { change: Change::Trashed(report.replaced.clone()), what: step.what, joined: false });
                    step.joined = true;
                }
                History::push(&mut h.undo, step);
            }
            Origin::Undo => {
                // Its «what» is the change it took back.
                step.what = h.last_what.unwrap_or(step.what);
                History::push(&mut h.redo, step);
            }
            Origin::Redo => {
                step.what = h.last_what.unwrap_or(step.what);
                History::push(&mut h.undo, step);
            }
        }
    }

    /// Job `id` of an undo or redo ended: once all of its step have, the
    /// step joined under it goes, unless something failed (it then stays
    /// for the next ⌘Z).
    pub(super) fn chain_job_done(&mut self, id: u64, report: &Report) {
        let Some(c) = &mut self.history.chain else { return };
        let Some(i) = c.waiting.iter().position(|w| *w == id) else { return };
        c.waiting.swap_remove(i);
        c.ok &= !report.cancelled && report.failed.is_empty();
        if !c.waiting.is_empty() {
            return;
        }
        let Some(c) = self.history.chain.take() else { return };
        if c.ok && c.more {
            self.step_back_as(c.origin, true);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// «Отменить переименование» for the menu, while there is one.
    pub fn undo_label(&self) -> Option<String> {
        self.history.undo.last().map(|s| format!("Отменить {}", s.what))
    }

    /// ⌘Z: take the last change back.
    pub fn undo(&mut self) {
        self.step_back(Origin::Undo);
    }

    /// ⇧⌘Z: do again what was undone.
    pub fn redo(&mut self) {
        self.step_back(Origin::Redo);
    }

    fn step_back(&mut self, origin: Origin) {
        if self.history.chain.is_some() {
            // Joined steps go one after the other; another ⌘Z now would cut in.
            self.toast(if origin == Origin::Undo { "Ещё отменяю…" } else { "Ещё повторяю…" });
            return;
        }
        self.step_back_as(origin, false);
    }

    /// Take the top step back; `joined`: it continues the one just taken back.
    fn step_back_as(&mut self, origin: Origin, joined: bool) {
        let stack = if origin == Origin::Undo { &mut self.history.undo } else { &mut self.history.redo };
        let Some(step) = stack.pop() else {
            if !joined {
                self.toast(if origin == Origin::Undo { "Нечего отменять" } else { "Нечего повторять" });
            }
            return;
        };
        if !joined {
            self.history.last_what = Some(step.what);
        }
        let ids: Vec<u64> = inverse(&step.change).into_iter().map(|(job, n)| self.start_job_as(job, n, origin)).collect();
        if (step.joined || joined) && !ids.is_empty() {
            self.history.chain = Some(Chain { origin, waiting: ids, joined, more: step.joined, ok: true });
        }
    }

    /// The toast of a finished undo or redo.
    pub(super) fn history_toast(&self, origin: Origin) -> String {
        let last = if origin == Origin::Undo { self.history.redo.last() } else { self.history.undo.last() };
        let what = last.map_or("действие", |s| s.what);
        if origin == Origin::Undo { format!("Отменено: {what}") } else { format!("Повторено: {what}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use crate::ops::tests::test_trash;
    use std::fs;

    fn names(app: &FilesApp) -> Vec<String> {
        app.pane().items().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn a_rename_is_undone_and_redone() {
        let h = home("undoname");
        let mut app = opened(&h);
        app.start_job(JobKind::Rename { path: h.join("setup.sh"), name: "run.sh".into() }, 1);
        app.wait_idle();
        assert!(h.join("run.sh").exists());
        assert_eq!(app.undo_label().as_deref(), Some("Отменить переименование"));
        app.undo();
        app.wait_idle();
        assert!(h.join("setup.sh").exists() && !h.join("run.sh").exists());
        assert_eq!(app.current_toast(), Some("Отменено: переименование"));
        assert!(app.can_redo() && !app.can_undo());
        app.redo();
        app.wait_idle();
        assert!(h.join("run.sh").exists());
        assert_eq!(app.current_toast(), Some("Повторено: переименование"));
        assert!(app.can_undo() && !app.can_redo());
        assert!(names(&app).contains(&"run.sh".to_owned()));
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn moves_go_back_and_trashed_files_come_back() {
        let h = home("undomove");
        test_trash();
        let mut app = opened(&h);
        app.transfer(&[h.join("setup.sh")], &h.join("projects"), false);
        app.wait_idle();
        assert!(h.join("projects/setup.sh").exists());
        app.undo();
        app.wait_idle();
        assert!(h.join("setup.sh").exists() && !h.join("projects/setup.sh").exists(), "moved back");
        let i = app.panes[0].position("setup.sh").unwrap();
        app.panes[0].select_only(i);
        app.trash_selection();
        app.wait_idle();
        assert!(!h.join("setup.sh").exists());
        app.undo();
        app.wait_idle();
        assert_eq!(fs::read_to_string(h.join("setup.sh")).unwrap(), "#!/bin/sh\necho hi", "back from the trash");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_copy_is_undone_into_the_trash_and_a_new_change_forgets_redo() {
        let h = home("undocopy");
        test_trash();
        let mut app = opened(&h);
        app.transfer(&[h.join("setup.sh")], &h.join("projects"), true);
        app.wait_idle();
        app.undo();
        app.wait_idle();
        assert!(!h.join("projects/setup.sh").exists() && h.join("setup.sh").exists(), "the copy went, the original stays");
        assert!(app.can_redo());
        app.transfer(&[h.join("setup.sh")], &h.join("projects"), true);
        app.wait_idle();
        assert!(!app.can_redo(), "a new change: nothing to redo");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn undoing_a_replace_brings_the_old_one_back() {
        // #490 п.6: ⌘Z took the new one away and left the name empty.
        let h = home("undoreplace");
        test_trash();
        fs::write(h.join("projects/setup.sh"), "old").unwrap();
        let mut app = opened(&h);
        app.transfer(&[h.join("setup.sh")], &h.join("projects"), true);
        app.wait_idle();
        app.answer_clash(crate::ops::Choice::Replace);
        app.wait_idle();
        assert_eq!(fs::read_to_string(h.join("projects/setup.sh")).unwrap(), "#!/bin/sh\necho hi");
        assert_eq!(app.undo_label().as_deref(), Some("Отменить копирование"));
        app.undo();
        app.wait_idle();
        assert_eq!(fs::read_to_string(h.join("projects/setup.sh")).unwrap(), "old", "the old one is back at its name");
        assert_eq!(fs::read_dir(h.join("projects")).unwrap().count(), 2, "no «копия» beside it");
        assert!(!app.can_undo());
        app.redo();
        app.wait_idle();
        assert_eq!(fs::read_to_string(h.join("projects/setup.sh")).unwrap(), "#!/bin/sh\necho hi", "replaced again");
        assert_eq!(fs::read_dir(h.join("projects")).unwrap().count(), 2);
        app.undo();
        app.wait_idle();
        assert_eq!(fs::read_to_string(h.join("projects/setup.sh")).unwrap(), "old", "and undone again");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_move_that_kept_both_goes_back_under_its_own_name() {
        let h = home("undokeep");
        fs::write(h.join("projects/setup.sh"), "other").unwrap();
        let mut app = opened(&h);
        app.transfer(&[h.join("setup.sh")], &h.join("projects"), false);
        app.wait_idle();
        app.answer_clash(crate::ops::Choice::KeepBoth);
        app.wait_idle();
        assert!(h.join("projects/setup копия.sh").exists() && !h.join("setup.sh").exists());
        app.undo();
        app.wait_idle();
        assert_eq!(fs::read_to_string(h.join("setup.sh")).unwrap(), "#!/bin/sh\necho hi", "back as setup.sh, not «setup копия.sh»");
        assert!(!h.join("setup копия.sh").exists() && !h.join("projects/setup копия.sh").exists());
        assert_eq!(fs::read_to_string(h.join("projects/setup.sh")).unwrap(), "other");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn undoing_a_merge_makes_the_emptied_folder_again() {
        // #490 п.7: the merge removed `src/photos`, and the move back went nowhere.
        let h = home("undomerge");
        fs::create_dir_all(h.join("src/photos")).unwrap();
        fs::write(h.join("src/photos/a.jpg"), "a").unwrap();
        fs::create_dir_all(h.join("projects/photos")).unwrap();
        fs::write(h.join("projects/photos/old.jpg"), "o").unwrap();
        let mut app = opened(&h);
        app.transfer(&[h.join("src/photos")], &h.join("projects"), false);
        app.wait_idle();
        app.answer_clash(crate::ops::Choice::Merge);
        app.wait_idle();
        assert!(!h.join("src/photos").exists() && h.join("projects/photos/a.jpg").exists());
        app.undo();
        app.wait_idle();
        assert_eq!(fs::read_to_string(h.join("src/photos/a.jpg")).unwrap(), "a", "back in its folder, made again");
        assert!(h.join("projects/photos/old.jpg").exists() && !h.join("projects/photos/a.jpg").exists());
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_stopped_move_is_undone_as_far_as_it_went() {
        // #928: a job stopped half way left no step, and ⌘Z did not bring
        // back what it had moved already.
        let h = home("undostop");
        fs::write(h.join("notes.txt"), "mine").unwrap();
        fs::write(h.join("projects/notes.txt"), "taken").unwrap();
        let mut app = opened(&h);
        app.transfer(&[h.join("setup.sh"), h.join("notes.txt")], &h.join("projects"), false);
        app.wait_idle();
        assert!(app.clash().is_some(), "the second name is taken: the job asks");
        app.cancel_clash();
        app.wait_idle();
        assert!(h.join("projects/setup.sh").exists() && h.join("notes.txt").exists(), "one moved, then stopped");
        assert_eq!(app.undo_label().as_deref(), Some("Отменить перемещение"));
        app.undo();
        app.wait_idle();
        assert!(h.join("setup.sh").exists() && !h.join("projects/setup.sh").exists(), "what was moved is back");
        assert_eq!(fs::read_to_string(h.join("projects/notes.txt")).unwrap(), "taken");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_name_that_is_not_text_comes_back_as_it_was() {
        // #928: the name went through lossy text and came back with U+FFFD.
        use std::os::unix::ffi::OsStrExt;
        let h = home("undobytes");
        let old = h.join(std::ffi::OsStr::from_bytes(b"caf\xe9.txt"));
        fs::write(&old, "x").unwrap();
        let mut app = opened(&h);
        app.start_job(JobKind::Rename { path: old.clone(), name: "cafe.txt".into() }, 1);
        app.wait_idle();
        assert!(h.join("cafe.txt").exists() && !old.exists());
        app.undo();
        app.wait_idle();
        assert!(old.exists() && !h.join("cafe.txt").exists(), "the same bytes again");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn nothing_to_undo_says_so() {
        let h = home("undonone");
        let mut app = opened(&h);
        app.undo();
        assert_eq!(app.current_toast(), Some("Нечего отменять"));
        assert!(step_of(&JobKind::EmptyTrash, &Report::default()).is_none());
        let modes = JobKind::Chmod { paths: vec![h.join("setup.sh")], set: 0o100, clear: 0, recursive: false, old: Some(0o644) };
        let report = Report { done: vec![h.join("setup.sh")], sources: vec![h.join("setup.sh")], ..Default::default() };
        let step = step_of(&modes, &report).unwrap();
        assert_eq!(step.change, Change::Modes { path: h.join("setup.sh"), before: 0o644, after: 0o744 });
        fs::remove_dir_all(h).unwrap();
    }
}
