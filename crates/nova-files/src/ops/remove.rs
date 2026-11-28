// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Removing a whole tree by descriptor ([`fd`]), with a stack of open
//! folders rather than recursion — as GNU `rm` over `fts` and Rust's
//! `remove_dir_all` do: links are removed and never followed, a folder
//! swapped for a link midway leads nowhere, and no depth runs out of
//! stack or descriptors. Read-only folders inside are opened up just
//! enough to be emptied (a Go module cache, a copied CD); one that still
//! cannot go gets its old mode back. The walk stays on its own file
//! system: a folder something is mounted at (a disk, sshfs, a bind mount
//! that went into the trash with the folder around it) is not entered,
//! and the tree stays with an error that says so — emptying the trash
//! must not empty a disk.

use super::fd::{Dir, Stat};
use super::*;
use std::ffi::{CStr, CString};

/// Which read-only folders may be opened up to be emptied.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenUp {
    /// Any: the tree is ours to delete (the trash, a half-made copy).
    Any,
    /// Only this user's own (deleting for good): another's stays as it is.
    Mine,
}

/// A folder being emptied.
struct Frame {
    dir: Dir,
    name: CString,
    names: std::vec::IntoIter<CString>,
    /// Its mode before it was opened up, to put back should it stay.
    opened: Option<u32>,
}

impl Frame {
    fn restore(&self) {
        if let Some(mode) = self.opened {
            let _ = self.dir.chmod(mode);
        }
    }
}

/// Remove a tree that is ours to delete (the trash, a half-made copy)
/// even where folders inside are read-only.
pub(super) fn remove_tree_forced(p: &Path) -> io::Result<()> {
    let (dir, name) = Dir::parent_of(p)?;
    remove_at(&dir, &name, OpenUp::Any, None)
}

/// [`remove_tree_forced`] for `name` in the open `dir`.
pub(super) fn remove_at_forced(dir: &Dir, name: &CStr) -> io::Result<()> {
    remove_at(dir, name, OpenUp::Any, None)
}

/// Remove `name` in `dir` and, for a folder, all inside it; a cancel of
/// `p` stops between entries.
pub(super) fn remove_at(dir: &Dir, name: &CStr, open: OpenUp, p: Option<&Progress>) -> io::Result<()> {
    let st = dir.stat_at(name)?;
    if !st.is_dir() {
        dir.unlink_at(name, false)?;
        if let Some(p) = p {
            p.entry_done();
        }
        return Ok(());
    }
    if dir.mount_at(name, &st)? {
        return Err(mounted());
    }
    let mut stack = vec![frame(dir, name, &st, open)?];
    let result = empty(dir, &mut stack, open, p);
    if result.is_err() {
        for f in &stack {
            f.restore();
        }
    }
    result
}

fn empty(top: &Dir, stack: &mut Vec<Frame>, open: OpenUp, p: Option<&Progress>) -> io::Result<()> {
    while let Some(f) = stack.last_mut() {
        if let Some(p) = p {
            p.check()?;
        }
        match f.names.next() {
            Some(name) => {
                let st = f.dir.stat_at(&name)?;
                if st.is_dir() {
                    if f.dir.mount_at(&name, &st)? {
                        return Err(mounted());
                    }
                    let inner = frame(&f.dir, &name, &st, open)?;
                    stack.push(inner);
                } else {
                    f.dir.unlink_at(&name, false)?;
                    if let Some(p) = p {
                        p.entry_done();
                    }
                }
            }
            None => {
                let done = stack.pop().expect("a frame was there");
                let parent = stack.last().map_or(top, |f| &f.dir);
                if let Err(e) = parent.unlink_at(&done.name, true) {
                    done.restore();
                    return Err(e);
                }
                if let Some(p) = p {
                    p.entry_done();
                }
            }
        }
    }
    Ok(())
}

/// Something is mounted inside the tree: it is not removed.
fn mounted() -> io::Error {
    io::Error::new(io::ErrorKind::ResourceBusy, "внутри подключён диск или сетевая папка: сначала отключите")
}

/// Open the folder `name` (`st`) in `parent` to empty it, giving it its
/// owner's read, write and search permission first when it lacks them and
/// `open` allows.
fn frame(parent: &Dir, name: &CStr, st: &Stat, open: OpenUp) -> io::Result<Frame> {
    // Safety: geteuid has no preconditions.
    let mine = st.uid == unsafe { libc::geteuid() };
    let mode = st.perms();
    let opened = if mode & 0o700 != 0o700 && (open == OpenUp::Any || mine) {
        parent.chmod_at(name, mode | 0o700)?;
        Some(mode)
    } else {
        None
    };
    let undo = |e: io::Error| {
        if let Some(m) = opened {
            let _ = parent.chmod_at(name, m);
        }
        e
    };
    let dir = parent.open_at(name).map_err(undo)?;
    let names = dir.names().map_err(undo)?;
    Ok(Frame { dir, name: name.to_owned(), names: names.into_iter(), opened })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-remove-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn mode(p: &Path, m: u32) {
        fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
    }

    #[test]
    fn a_read_only_tree_goes_and_a_link_inside_keeps_its_target() {
        let d = tmp("forced");
        let top = d.join("cache");
        fs::create_dir_all(top.join("ro/inner")).unwrap();
        fs::write(top.join("ro/inner/a"), "a").unwrap();
        let kept = d.join("kept");
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("k"), "k").unwrap();
        std::os::unix::fs::symlink(&kept, top.join("ro/link")).unwrap();
        mode(&top.join("ro/inner"), 0o555);
        mode(&top.join("ro"), 0o000);
        remove_tree_forced(&top).unwrap();
        assert!(!taken(&top));
        assert!(kept.join("k").exists(), "the link went, not what it led to");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_cancel_leaves_the_tree_and_its_modes() {
        let d = tmp("restore");
        let top = d.join("top");
        fs::create_dir_all(top.join("ro")).unwrap();
        fs::write(top.join("ro/f"), "f").unwrap();
        mode(&top.join("ro"), 0o555);
        let p = Progress::default();
        p.cancel();
        let dir = Dir::open(&d).unwrap();
        let name = CString::new("top").unwrap();
        assert!(remove_at(&dir, &name, OpenUp::Mine, Some(&p)).is_err());
        assert_eq!(fs::symlink_metadata(top.join("ro")).unwrap().permissions().mode() & 0o777, 0o555, "no mode left changed");
        assert!(top.join("ro/f").exists());
        mode(&top.join("ro"), 0o755);
        // Every entry counts toward a delete's progress: the folder, its folder and its file.
        let p = Progress::default();
        remove_at(&dir, &name, OpenUp::Mine, Some(&p)).unwrap();
        assert_eq!(p.entries(), 3);
        fs::remove_dir_all(&d).unwrap();
    }

    /// Where [`what_is_mounted_inside_stays`] runs its other half: a tree
    /// with a mount in it, made by bubblewrap.
    const MOUNT_IN: &str = "NOVA_FILES_TEST_MOUNT_IN";

    #[test]
    fn what_is_mounted_inside_stays() {
        // A folder with a disk mounted in it went into the trash, and
        // «Очистить корзину» emptied the disk.
        if let Some(top) = std::env::var_os(MOUNT_IN).map(PathBuf::from) {
            // Inside bubblewrap: `top/disk` is a mount with a file on it.
            assert!(top.join("disk/on-the-disk").exists(), "the mount is there");
            let err = remove_tree_forced(&top).expect_err("a tree with a mount in it is not removed");
            assert_eq!(err.kind(), io::ErrorKind::ResourceBusy, "{err}");
            assert!(top.join("disk/on-the-disk").exists(), "nothing on the disk is touched");
            let err = remove_tree_forced(&top.join("disk")).expect_err("nor the mount itself");
            assert_eq!(err.kind(), io::ErrorKind::ResourceBusy, "{err}");
            return;
        }
        let d = tmp("mount");
        let top = d.join("top");
        fs::create_dir_all(top.join("disk")).unwrap();
        fs::write(top.join("beside"), "b").unwrap();
        let me = std::env::current_exe().unwrap();
        let script = format!("touch {0}/disk/on-the-disk && exec {1} --exact ops::remove::tests::what_is_mounted_inside_stays --nocapture", top.display(), me.display());
        let out = std::process::Command::new("bwrap")
            .args(["--bind", "/", "/", "--dev", "/dev", "--tmpfs"])
            .arg(top.join("disk"))
            .args(["sh", "-c", &script])
            .env(MOUNT_IN, &top)
            .output();
        match out {
            Ok(out) if out.status.success() => {}
            Ok(out) if String::from_utf8_lossy(&out.stdout).contains("running 1 test") => panic!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)),
            // No bubblewrap, or no namespace for it here (a container): nothing to mount with.
            Ok(out) => eprintln!("skipped: bubblewrap cannot mount here: {}", String::from_utf8_lossy(&out.stderr).trim()),
            Err(e) => eprintln!("skipped: no bwrap: {e}"),
        }
        // Without a mount in it the same tree goes whole.
        remove_tree_forced(&top).unwrap();
        assert!(!taken(&top));
        fs::remove_dir_all(&d).unwrap();
    }
}
