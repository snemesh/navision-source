// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Putting one item into a folder under its own name, when that name may
//! be taken: the clash is settled by the job's [`Policy`] — skip, keep
//! both («имя копия»), replace, or for a folder onto a folder merge.
//!
//! Replacing never loses the one that was there before the new one is
//! whole: it is first renamed aside in the same folder, the new one is
//! put at the name, and only then does the old one go to its own disk's
//! trash. Where that disk has none, the question says the old one will be
//! deleted for good, and only then is it; should the trash be gone by the
//! time it is needed, the old one stays aside. A failed copy puts the
//! old one back. Nautilus deletes the old one first instead; rsync's
//! temporary file and rename keep the old one until the new is complete,
//! which is what is done here, for folders too.

use super::clash::{Choice, ClashKind, Policy, Question};
use super::copy::{copy_new, put, Left};
use super::remove::remove_tree_forced;
use super::trash::{forget_trashed, has_trash, trash_here_as};
use super::*;

/// A copy or a move.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum How {
    Copy,
    Move,
}

/// What became of one item.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Placed {
    /// It is at this path now.
    At(PathBuf),
    /// Left out, as asked.
    Skipped,
    /// Merged into a folder already there; what went in is in the report.
    Merged,
}

/// One job's putting of items: how, the answers so far, the progress and
/// the report.
pub(super) struct Placer<'a, 'p> {
    pub how: How,
    pub policy: Policy<'p>,
    pub p: &'a Progress,
    pub report: &'a mut Report,
}

impl Placer<'_, '_> {
    /// Put `src` in `dir` under its own name. `more`: items follow it in the
    /// job (so «для всех» is offered). An error stops this item only; a
    /// cancel (while asking, too) shows as the error `Interrupted`.
    pub fn place(&mut self, src: &Path, dir: &Path, more: bool) -> io::Result<Placed> {
        let name = src.file_name().ok_or_else(|| invalid("нет имени"))?;
        let target = dir.join(name);
        // «копия» goes before a file's extension, at the end of a folder's name (#1761).
        let ext = has_ext(src);
        // A free name, or the item itself (a copy into its own folder):
        // nothing to ask, the copy gets «копия» as always.
        if !taken(&target) || real(src) == real(&target) {
            return at_free_name(dir, name, ext, |t| self.one(src, t)).map(Placed::At);
        }
        let is_dir = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
        let kind = if is_dir(src) && is_dir(&target) { ClashKind::Folders } else { ClashKind::Other };
        let forever = !has_trash(&target);
        let q = Question { src: src.to_owned(), dst: target.clone(), kind, moving: self.how == How::Move, more, forever };
        match self.policy.decide(q, self.p) {
            None => Err(io::Error::new(io::ErrorKind::Interrupted, "отменено")),
            Some(Choice::Skip) => Ok(Placed::Skipped),
            Some(Choice::KeepBoth) => at_free_name(dir, name, ext, |t| self.one(src, t)).map(Placed::At),
            Some(Choice::Replace) => self.replace(src, &target, forever).map(Placed::At),
            Some(Choice::Merge) => self.merge(src, &target).map(|()| Placed::Merged),
        }
    }

    /// Copy or move `src` to the free name `t`; Ok(false): `t` was taken
    /// meanwhile, nothing done.
    fn one(&mut self, src: &Path, t: &Path) -> io::Result<bool> {
        match self.how {
            How::Copy => {
                let mut left = Left::copy();
                let r = copy_new(src, t, self.p, &mut left);
                self.report.skipped += left.special;
                self.report.failed.append(&mut left.unread);
                r
            }
            How::Move => put(src, t, self.p, self.report),
        }
    }

    /// `src` takes the name `target`, whose old holder goes to the trash
    /// once the new one is whole there. `forever`: the person was told it
    /// is deleted for good, there being no trash on its disk.
    fn replace(&mut self, src: &Path, target: &Path, forever: bool) -> io::Result<PathBuf> {
        // A folder holding what comes in would take it to the trash along.
        if real(src).starts_with(real(target)) {
            return Err(invalid("нельзя заменить папку, внутри которой лежит сам объект"));
        }
        let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else { return Err(invalid("нет имени")) };
        let mut hidden = OsString::from(".");
        hidden.push(name);
        hidden.push(".заменяется");
        // The tag is kept whole like an extension, the name is cut to fit NAME_MAX (#1762).
        let aside = free_name(dir, &hidden, "копия", true);
        rename_noreplace(target, &aside)?;
        match self.one(src, target) {
            Ok(true) => {
                self.dispose(&aside, target, forever);
                Ok(target.to_owned())
            }
            // Someone put something at the name in the moment it was free:
            // theirs stays, and so does the old one, aside.
            Ok(false) => Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("имя заняли снова — прежний объект оставлен как «{}»", aside.file_name().unwrap_or_default().to_string_lossy()))),
            Err(e) => {
                // The new one did not arrive whole (and left nothing): the old one comes back.
                if let Err(back) = rename_noreplace(&aside, target) {
                    self.report.failed.push((aside.clone(), io::Error::other(format!("прежний объект не вернулся на место ({back})"))));
                }
                Err(e)
            }
        }
    }

    /// The old holder of `target`, now at `aside`, goes to the trash of its
    /// disk as if deleted from `target`. Where that disk has none it is
    /// deleted only when the person was told so (`forever`); else it stays.
    fn dispose(&mut self, aside: &Path, target: &Path, forever: bool) {
        let gone = match trash_here_as(aside, target, self.p, self.report) {
            Ok(Some(trashed)) => {
                self.report.replaced.push((target.to_owned(), trashed));
                Ok(())
            }
            Ok(None) if forever => remove_tree_forced(aside),
            Ok(None) => Err(io::Error::new(io::ErrorKind::NotFound, "на этом диске нет корзины")),
            Err(e) => Err(e),
        };
        if let Err(e) = gone {
            let name = aside.file_name().unwrap_or_default().to_string_lossy().into_owned();
            self.report.failed.push((target.to_owned(), io::Error::other(format!("заменено, но прежний объект не убрался ({e}) — он рядом как «{name}»"))));
        }
    }

    /// Everything inside the folder `src` goes into the folder `target`,
    /// clashes inside settled one by one; a moved folder left empty goes.
    fn merge(&mut self, src: &Path, target: &Path) -> io::Result<()> {
        let mut inside: Vec<PathBuf> = fs::read_dir(src)?.map(|e| e.map(|e| e.path())).collect::<io::Result<_>>()?;
        inside.sort();
        for child in &inside {
            self.p.check()?;
            match self.place(child, target, true) {
                Ok(Placed::At(t)) => self.report.did(child, t),
                Ok(Placed::Skipped) => self.report.skipped += 1,
                Ok(Placed::Merged) => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted || self.p.cancelled() => return Err(e),
                Err(e) => self.report.failed.push((child.clone(), e)),
            }
        }
        if self.how == How::Move {
            // Still holding what was skipped or failed: it stays. A folder
            // of a trash that is gone takes its record along (#490 п.8).
            if fs::remove_dir(src).is_ok() {
                forget_trashed(src);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::clash::{Answer, Asker};
    use super::*;
    use crate::ops::tests::test_trash;
    use std::sync::Mutex;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-place-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Answers every question with the same choice, counting them.
    struct Always(Choice, Mutex<usize>);

    impl Asker for Always {
        fn ask(&self, _: Question, _: &Progress) -> Option<Answer> {
            *self.1.lock().unwrap() += 1;
            Some(Answer { choice: self.0, all: false })
        }
    }

    fn place(how: How, choice: Choice, src: &Path, dir: &Path) -> (io::Result<Placed>, Report, usize) {
        let asker = Always(choice, Mutex::new(0));
        let mut report = Report::default();
        let p = Progress::default();
        let r = Placer { how, policy: Policy::asking(&asker), p: &p, report: &mut report }.place(src, dir, false);
        let asked = *asker.1.lock().unwrap();
        (r, report, asked)
    }

    #[test]
    fn replace_keeps_the_old_one_in_the_trash() {
        let d = tmp("replace");
        test_trash();
        fs::create_dir_all(d.join("dest")).unwrap();
        fs::write(d.join("a.txt"), "new").unwrap();
        fs::write(d.join("dest/a.txt"), "old").unwrap();
        let (r, report, asked) = place(How::Copy, Choice::Replace, &d.join("a.txt"), &d.join("dest"));
        assert_eq!(r.unwrap(), Placed::At(d.join("dest/a.txt")));
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(asked, 1);
        assert_eq!(fs::read_to_string(d.join("dest/a.txt")).unwrap(), "new");
        assert_eq!(fs::read_dir(d.join("dest")).unwrap().count(), 1, "nothing left aside");
        fs::remove_dir_all(&d).unwrap();
    }

    /// Answers Replace, keeping the question.
    struct Look(Mutex<Option<Question>>);

    impl Asker for Look {
        fn ask(&self, q: Question, _: &Progress) -> Option<Answer> {
            *self.0.lock().unwrap() = Some(q);
            Some(Answer { choice: Choice::Replace, all: false })
        }
    }

    /// `d` is on a disk without a trash for the length of `f`.
    fn without_trash<T>(d: &Path, f: impl FnOnce() -> T) -> T {
        use super::super::trash::tests::NO_TRASH;
        NO_TRASH.with(|n| *n.borrow_mut() = Some(d.to_owned()));
        let r = f();
        NO_TRASH.with(|n| *n.borrow_mut() = None);
        r
    }

    #[test]
    fn replace_where_there_is_no_trash_says_it_deletes_for_good() {
        // #490 п.1: the old one was deleted while the question promised the trash.
        let d = tmp("replace-no-trash");
        test_trash();
        fs::create_dir_all(d.join("dest")).unwrap();
        fs::write(d.join("a.txt"), "new").unwrap();
        fs::write(d.join("dest/a.txt"), "old").unwrap();
        let look = Look(Mutex::new(None));
        let mut report = Report::default();
        let p = Progress::default();
        let r = without_trash(&d, || Placer { how: How::Copy, policy: Policy::asking(&look), p: &p, report: &mut report }.place(&d.join("a.txt"), &d.join("dest"), false));
        assert!(look.0.lock().unwrap().as_ref().is_some_and(|q| q.forever), "the question says it is for good");
        assert_eq!(r.unwrap(), Placed::At(d.join("dest/a.txt")));
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(fs::read_to_string(d.join("dest/a.txt")).unwrap(), "new");
        assert_eq!(fs::read_dir(d.join("dest")).unwrap().count(), 1, "deleted, as said");
        // Where there is a trash the question says so too.
        fs::write(d.join("dest/b.txt"), "old").unwrap();
        fs::write(d.join("b.txt"), "new").unwrap();
        let mut report = Report::default();
        Placer { how: How::Copy, policy: Policy::asking(&look), p: &p, report: &mut report }.place(&d.join("b.txt"), &d.join("dest"), false).unwrap();
        assert!(look.0.lock().unwrap().as_ref().is_some_and(|q| !q.forever));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_trash_gone_after_the_question_keeps_the_old_one_aside() {
        let d = tmp("replace-trash-gone");
        test_trash();
        fs::create_dir_all(d.join("dest")).unwrap();
        fs::write(d.join("a.txt"), "new").unwrap();
        fs::write(d.join("dest/a.txt"), "old").unwrap();
        // Asked with the trash there; by the time the old one goes, it is not.
        let mut report = Report::default();
        let p = Progress::default();
        let mut placer = Placer { how: How::Copy, policy: Policy::keep_both(), p: &p, report: &mut report };
        let r = without_trash(&d, || placer.replace(&d.join("a.txt"), &d.join("dest/a.txt"), false));
        assert_eq!(r.unwrap(), d.join("dest/a.txt"));
        assert_eq!(fs::read_to_string(d.join("dest/a.txt")).unwrap(), "new");
        assert_eq!(fs::read_to_string(d.join("dest/.a.txt.заменяется")).unwrap(), "old", "never deleted without being said");
        assert_eq!(report.failed.len(), 1, "and the person is told where it is");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_replace_that_cannot_copy_puts_the_old_one_back() {
        let d = tmp("replace-fail");
        fs::create_dir_all(d.join("dest/a")).unwrap();
        fs::write(d.join("dest/a/kept"), "old").unwrap();
        fs::create_dir_all(d.join("src/a")).unwrap();
        fs::write(d.join("src/a/f"), "new").unwrap();
        let p = Progress::default();
        p.cancel();
        let asker = Always(Choice::Replace, Mutex::new(0));
        let mut report = Report::default();
        let r = Placer { how: How::Copy, policy: Policy::asking(&asker), p: &p, report: &mut report }.place(&d.join("src/a"), &d.join("dest"), false);
        assert!(r.is_err(), "cancelled midway");
        assert_eq!(fs::read_to_string(d.join("dest/a/kept")).unwrap(), "old", "the old folder is back, whole");
        assert_eq!(fs::read_dir(d.join("dest")).unwrap().count(), 1, "no half copy, nothing aside");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn folders_merge_and_clashes_inside_are_asked_too() {
        let d = tmp("merge");
        fs::create_dir_all(d.join("src/photos/2025")).unwrap();
        fs::write(d.join("src/photos/a.jpg"), "a").unwrap();
        fs::write(d.join("src/photos/2025/b.jpg"), "b-new").unwrap();
        fs::create_dir_all(d.join("dest/photos/2025")).unwrap();
        fs::write(d.join("dest/photos/old.jpg"), "o").unwrap();
        fs::write(d.join("dest/photos/2025/b.jpg"), "b-old").unwrap();
        // Merge the folders, keep both for the file inside.
        struct Script;
        impl Asker for Script {
            fn ask(&self, q: Question, _: &Progress) -> Option<Answer> {
                let choice = if q.kind == ClashKind::Folders { Choice::Merge } else { Choice::KeepBoth };
                Some(Answer { choice, all: false })
            }
        }
        let mut report = Report::default();
        let p = Progress::default();
        let r = Placer { how: How::Move, policy: Policy::asking(&Script), p: &p, report: &mut report }.place(&d.join("src/photos"), &d.join("dest"), false);
        assert_eq!(r.unwrap(), Placed::Merged);
        let dest = d.join("dest/photos");
        assert_eq!(fs::read_to_string(dest.join("a.jpg")).unwrap(), "a");
        assert_eq!(fs::read_to_string(dest.join("old.jpg")).unwrap(), "o", "what was there stays");
        assert_eq!(fs::read_to_string(dest.join("2025/b.jpg")).unwrap(), "b-old");
        assert_eq!(fs::read_to_string(dest.join("2025/b копия.jpg")).unwrap(), "b-new");
        assert!(!d.join("src/photos").exists(), "the moved folder, emptied, is gone");
        assert!(report.done.iter().all(|p| p != &dest), "the merged folder itself is not one of the results: undo must not take what was there");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn skip_keep_both_and_a_copy_onto_itself() {
        let d = tmp("skip");
        fs::create_dir_all(d.join("dest")).unwrap();
        fs::write(d.join("a"), "new").unwrap();
        fs::write(d.join("dest/a"), "old").unwrap();
        let (r, _, _) = place(How::Copy, Choice::Skip, &d.join("a"), &d.join("dest"));
        assert_eq!(r.unwrap(), Placed::Skipped);
        assert_eq!(fs::read_to_string(d.join("dest/a")).unwrap(), "old");
        let (r, _, _) = place(How::Copy, Choice::KeepBoth, &d.join("a"), &d.join("dest"));
        assert_eq!(r.unwrap(), Placed::At(d.join("dest/a копия")));
        let (r, _, asked) = place(How::Copy, Choice::Replace, &d.join("a"), &d);
        assert_eq!((r.unwrap(), asked), (Placed::At(d.join("a копия")), 0), "a copy into its own folder asks nothing");
        // Replacing the folder that holds what comes in is refused.
        fs::create_dir_all(d.join("x/x")).unwrap();
        let (r, _, _) = place(How::Move, Choice::Replace, &d.join("x/x"), &d);
        assert!(r.is_err() && d.join("x/x").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn copies_of_folders_keep_their_dots_and_tar_archives_their_extension() {
        // #1761: a folder's name has no extension; «.tar.gz» is one.
        let d = tmp("dots");
        fs::create_dir_all(d.join("Мой.2024")).unwrap();
        fs::write(d.join("архив.tar.gz"), "x").unwrap();
        let (r, _, _) = place(How::Copy, Choice::KeepBoth, &d.join("Мой.2024"), &d);
        assert_eq!(r.unwrap(), Placed::At(d.join("Мой.2024 копия")));
        let (r, _, _) = place(How::Copy, Choice::KeepBoth, &d.join("Мой.2024"), &d);
        assert_eq!(r.unwrap(), Placed::At(d.join("Мой.2024 копия 2")));
        let (r, _, _) = place(How::Copy, Choice::KeepBoth, &d.join("архив.tar.gz"), &d);
        assert_eq!(r.unwrap(), Placed::At(d.join("архив копия.tar.gz")));
        // Keep both for a folder from elsewhere, too.
        fs::create_dir_all(d.join("src/Мой.2024")).unwrap();
        let (r, _, asked) = place(How::Move, Choice::KeepBoth, &d.join("src/Мой.2024"), &d);
        assert_eq!((r.unwrap(), asked), (Placed::At(d.join("Мой.2024 копия 3")), 1));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn replace_takes_a_name_of_255_bytes() {
        // #1762: the name aside («.имя.заменяется») must fit in NAME_MAX too.
        let d = tmp("replace-long");
        test_trash();
        let long = format!("{}.txt", "ж".repeat(125) + "a");
        assert_eq!(long.len(), NAME_MAX);
        fs::create_dir_all(d.join("dest")).unwrap();
        fs::write(d.join(&long), "new").unwrap();
        fs::write(d.join("dest").join(&long), "old").unwrap();
        let (r, report, _) = place(How::Copy, Choice::Replace, &d.join(&long), &d.join("dest"));
        assert_eq!(r.unwrap(), Placed::At(d.join("dest").join(&long)));
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(fs::read_to_string(d.join("dest").join(&long)).unwrap(), "new");
        assert_eq!(fs::read_dir(d.join("dest")).unwrap().count(), 1, "nothing left aside");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_file_onto_a_folder_offers_no_merge() {
        let d = tmp("mismatch");
        fs::create_dir_all(d.join("dest/a")).unwrap();
        fs::write(d.join("a"), "file").unwrap();
        struct Look(Mutex<Option<ClashKind>>);
        impl Asker for Look {
            fn ask(&self, q: Question, _: &Progress) -> Option<Answer> {
                *self.0.lock().unwrap() = Some(q.kind);
                Some(Answer { choice: Choice::Merge, all: false })
            }
        }
        let look = Look(Mutex::new(None));
        let mut report = Report::default();
        let p = Progress::default();
        let r = Placer { how: How::Copy, policy: Policy::asking(&look), p: &p, report: &mut report }.place(&d.join("a"), &d.join("dest"), false);
        assert_eq!(*look.0.lock().unwrap(), Some(ClashKind::Other));
        assert_eq!(r.unwrap(), Placed::At(d.join("dest/a копия")), "merge is not on offer: keep both");
        fs::remove_dir_all(&d).unwrap();
    }
}
