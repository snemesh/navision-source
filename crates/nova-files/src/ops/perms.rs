// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Changing permissions, as `chmod` does: bits set and cleared on the
//! chosen items, and on request on everything inside their folders, where
//! execute goes only to folders and to files that were executable already
//! (`chmod -R X`). Links are never followed or changed.

use super::*;

const EXEC: u32 = 0o111;

/// For each of `paths`: mode = (old & !`clear`) | `set` (permission bits
/// only, `0o7777`). With `recursive` also everything inside a folder, where
/// the execute bits of `set` go to folders and to files that already have
/// one; `clear` applies as is. Links count as skipped. `done` (and
/// `sources`) are the items whose mode, or the mode of something inside
/// them, changed; what may not be changed (others' files) is reported item
/// by item and the rest goes on.
pub fn chmod(paths: &[PathBuf], set: u32, clear: u32, recursive: bool, p: &Progress) -> Report {
    let (set, clear) = (set & 0o7777, clear & 0o7777);
    let mut report = Report::default();
    for path in paths {
        if p.cancelled() {
            report.cancelled = true;
            break;
        }
        match fs::symlink_metadata(path) {
            Err(e) => report.failed.push((path.clone(), e)),
            Ok(m) if m.file_type().is_symlink() => report.skipped += 1,
            Ok(m) => {
                let mut job = Job { clear, recursive: recursive && m.is_dir(), p, report: &mut report, changed: false };
                let result = job.change(path, &m, set);
                if job.changed {
                    report.did(path, path.clone());
                }
                match result {
                    Ok(()) => {}
                    Err(_) if p.cancelled() => report.cancelled = true,
                    Err(e) => report.failed.push((path.clone(), e)),
                }
            }
        }
        p.item_done();
        if report.cancelled {
            break;
        }
    }
    report
}

/// One top-level item being changed.
struct Job<'a> {
    clear: u32,
    recursive: bool,
    p: &'a Progress,
    report: &'a mut Report,
    /// Something in this item got a new mode.
    changed: bool,
}

impl Job<'_> {
    /// Give `path` (not a link) the bits `set`, and, in a recursive change
    /// of a folder, everything inside. Errors inside go to the report; the
    /// one returned is about `path` itself or the cancel.
    fn change(&mut self, path: &Path, meta: &fs::Metadata, set: u32) -> io::Result<()> {
        let old = meta.mode() & 0o7777;
        let new = (old & !self.clear) | set;
        if !(self.recursive && meta.is_dir()) {
            return self.apply(path, old, new);
        }
        // A folder is listed while its owner may read and enter it: one that
        // opens up changes first, one that closes changes last.
        let opens = new & 0o500 == 0o500;
        if opens {
            self.apply(path, old, new)?;
        }
        for e in fs::read_dir(path)? {
            self.p.check()?;
            let child = match e {
                Ok(e) => e.path(),
                Err(err) => {
                    self.report.failed.push((path.to_owned(), err));
                    continue;
                }
            };
            let meta = match fs::symlink_metadata(&child) {
                Ok(m) => m,
                Err(err) => {
                    self.report.failed.push((child, err));
                    continue;
                }
            };
            if meta.file_type().is_symlink() {
                self.report.skipped += 1;
                continue;
            }
            // `X`: execute only for folders and files that had it.
            let child_set = if meta.is_dir() || meta.mode() & EXEC != 0 { set } else { set & !EXEC };
            if let Err(err) = self.change(&child, &meta, child_set) {
                if self.p.cancelled() {
                    return Err(err);
                }
                self.report.failed.push((child, err));
            }
        }
        if !opens {
            self.apply(path, old, new)?;
        }
        Ok(())
    }

    fn apply(&mut self, path: &Path, old: u32, new: u32) -> io::Result<()> {
        if old != new {
            fs::set_permissions(path, fs::Permissions::from_mode(new))?;
            self.changed = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-perms-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn mode(p: &Path) -> u32 {
        fs::symlink_metadata(p).unwrap().mode() & 0o7777
    }

    fn set_mode(p: &Path, m: u32) {
        fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
    }

    #[test]
    fn bits_are_set_and_cleared() {
        let d = tmp("flat");
        let (a, b) = (d.join("a"), d.join("b"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        set_mode(&a, 0o644);
        set_mode(&b, 0o600);
        let r = chmod(&[a.clone(), b.clone()], 0o100, 0o044, false, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!((mode(&a), mode(&b)), (0o700, 0o700));
        assert_eq!(r.done, [a.clone(), b.clone()]);
        assert_eq!(r.sources, r.done);
        let again = chmod(std::slice::from_ref(&a), 0o100, 0, false, &Progress::default());
        assert!(again.done.is_empty() && again.failed.is_empty(), "nothing changed");
        assert!(chmod(&[d.join("missing")], 0o100, 0, false, &Progress::default()).failed.len() == 1);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_recursive_change_gives_execute_like_capital_x() {
        let d = tmp("tree");
        let top = d.join("проект");
        fs::create_dir_all(top.join("src/deep")).unwrap();
        fs::write(top.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(top.join("run.sh"), "#!/bin/sh").unwrap();
        set_mode(&top.join("run.sh"), 0o744);
        set_mode(&top.join("src/main.rs"), 0o600);
        set_mode(&top.join("src/deep"), 0o700);
        set_mode(&top.join("src"), 0o755);
        set_mode(&top, 0o755);
        std::os::unix::fs::symlink(top.join("src/main.rs"), top.join("link")).unwrap();
        let r = chmod(std::slice::from_ref(&top), 0o055, 0o002, true, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.done, std::slice::from_ref(&top));
        assert_eq!(r.skipped, 1, "the link");
        assert_eq!(mode(&top.join("src/deep")), 0o755, "folders get execute");
        assert_eq!(mode(&top.join("run.sh")), 0o755, "an executable keeps being one for all");
        assert_eq!(mode(&top.join("src/main.rs")), 0o644, "a plain file gets no execute");
        assert_eq!(mode(&top.join("link")), 0o777, "the link is untouched");
        // Closing a folder: its contents change before it does.
        let r = chmod(std::slice::from_ref(&top), 0, 0o555, true, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(mode(&top), 0o200);
        set_mode(&top, 0o700);
        assert_eq!(mode(&top.join("src")), 0o200, "changed before its folder closed");
        // And opening it again: it opens before its contents are read.
        let r = chmod(std::slice::from_ref(&top), 0o700, 0, true, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(mode(&top.join("src/deep")), 0o700);
        assert_eq!(mode(&top.join("src/main.rs")), 0o600, "no execute for a file that had none");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn links_are_skipped_and_a_cancel_stops() {
        let d = tmp("links");
        fs::write(d.join("f"), "x").unwrap();
        std::os::unix::fs::symlink(d.join("f"), d.join("l")).unwrap();
        let r = chmod(&[d.join("l")], 0o777, 0, false, &Progress::default());
        assert_eq!((r.skipped, r.done.len()), (1, 0));
        assert_ne!(mode(&d.join("f")), 0o777, "never followed");
        let p = Progress::default();
        p.cancel();
        let r = chmod(&[d.join("f")], 0o777, 0, false, &p);
        assert!(r.cancelled && r.done.is_empty());
        fs::remove_dir_all(d).unwrap();
    }
}
