// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a job has ahead of it, counted before it starts: bytes and items
//! under its paths, and the room its copies will take, checked against
//! the free space of the target disk.
//!
//! It counts as the copy walks (`copy.rs`): links are never followed,
//! folders on other disks mounted inside are entered, every name of a hard
//! link counts its bytes (the copy adds them for each name), pipes and
//! devices count as items with no bytes. The room is a little different:
//! a file with holes takes only its blocks, and when the copy keeps hard
//! links (a move) a file with several names takes its room once.
//!
//! Nautilus (`scan_sources` / `count_file`, then `verify_destination`) and
//! KIO's `CopyJob` (its stat stage before the copy) do the same.

use super::*;

/// What [`fn@scan`] found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub total: Total,
    /// Bytes the copies will take on the target disk.
    pub need: u64,
}

/// How often the count so far goes to the window, in entries.
const SHOW_EVERY: u64 = 256;

/// Count `paths` and all inside them; `links_kept`: the copy keeps hard
/// links as links (a move), so their room counts once. What may not be
/// read counts as nothing: the job itself names it. Stops at a cancel
/// (Interrupted). The count so far shows in `p` as it goes, the whole is
/// set at the end.
pub fn scan(paths: &[PathBuf], links_kept: bool, p: &Progress) -> io::Result<Count> {
    p.begin_count();
    let mut count = Count::default();
    let mut linked = HashSet::new();
    let mut stack: Vec<PathBuf> = paths.to_vec();
    while let Some(path) = stack.pop() {
        p.check()?;
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        count.total.items += 1;
        if meta.is_dir() {
            if let Ok(rd) = fs::read_dir(&path) {
                stack.extend(rd.flatten().map(|e| e.path()));
            }
        } else if meta.is_file() {
            count.total.bytes += meta.len();
            if !links_kept || meta.nlink() < 2 || linked.insert((meta.dev(), meta.ino())) {
                // A file with holes takes only its blocks.
                count.need += meta.len().min(meta.blocks().saturating_mul(512));
            }
        }
        if count.total.items.is_multiple_of(SHOW_EVERY) {
            p.count_more(count.total);
        }
    }
    p.set_total(count.total);
    Ok(count)
}

/// A copy that would not fit on its disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSpace {
    pub need: u64,
    pub free: u64,
}

impl std::fmt::Display for NoSpace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "не хватит места: нужно {}, свободно {}", nova_words::size(self.need), nova_words::size(self.free))
    }
}

impl std::error::Error for NoSpace {}

impl From<NoSpace> for io::Error {
    fn from(n: NoSpace) -> Self {
        io::Error::new(io::ErrorKind::StorageFull, n)
    }
}

/// `need` bytes fit in `free` ones. No margin, as Nautilus has none: the
/// disk refuses a copy that still runs out (the copy then removes itself).
/// File systems whose copies can share the original's blocks (`FICLONE`):
/// btrfs, XFS, bcachefs (`statfs` magic numbers from `<linux/magic.h>`).
const SHARING: [i64; 3] = [0x9123_683e, 0x5846_5342, 0xca45_1a4e];

/// Every one of `paths` lies on the disk of `dest`, and that disk can clone:
/// the copy may take no room at all, so none is asked for up front — like
/// `cp`, which checks nothing ahead; a copy that does run out undoes itself.
pub fn may_share_blocks(paths: &[PathBuf], dest: &Path) -> bool {
    use std::ffi::CString;
    let Ok(to) = fs::metadata(dest).map(|m| m.dev()) else { return false };
    if !paths.iter().all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.dev() == to)) {
        return false;
    }
    let Ok(c) = CString::new(dest.as_os_str().as_bytes()) else { return false };
    // SAFETY: a valid C string and an out-parameter of the right size.
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0;
    ok && SHARING.contains(&(st.f_type as i64))
}

pub fn room(need: u64, free: u64) -> Result<(), NoSpace> {
    if need > free {
        Err(NoSpace { need, free })
    } else {
        Ok(())
    }
}

/// The [`NoSpace`] inside `err`, if that is what it is.
pub fn no_space(err: &io::Error) -> Option<&NoSpace> {
    err.get_ref()?.downcast_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, OnceLock, Weak};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-scan-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn hard_links_count_per_name_and_take_room_once_when_kept() {
        let d = tmp("hard");
        fs::create_dir(d.join("a")).unwrap();
        fs::write(d.join("a/f"), vec![1u8; 10_000]).unwrap();
        fs::hard_link(d.join("a/f"), d.join("a/g")).unwrap();
        let p = Progress::default();
        let copy = scan(&[d.join("a")], false, &p).unwrap();
        assert_eq!(copy.total, Total { bytes: 20_000, items: 3 }, "the folder and two names");
        assert_eq!(copy.need, 20_000, "a copy writes the file twice");
        assert!(p.counted() && p.total() == copy.total);
        let moving = scan(&[d.join("a")], true, &Progress::default()).unwrap();
        assert_eq!((moving.total.bytes, moving.need), (20_000, 10_000), "a move keeps one file with two names");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn links_are_not_followed_and_holes_take_no_room() {
        let d = tmp("links");
        fs::create_dir(d.join("big")).unwrap();
        fs::write(d.join("big/data"), vec![1u8; 50_000]).unwrap();
        std::os::unix::fs::symlink(d.join("big"), d.join("link")).unwrap();
        let c = scan(&[d.join("link")], false, &Progress::default()).unwrap();
        assert_eq!(c.total, Total { bytes: 0, items: 1 }, "the link itself, not the folder it points to");
        let f = fs::File::create(d.join("sparse")).unwrap();
        f.set_len(1 << 30).unwrap();
        let c = scan(&[d.join("sparse")], false, &Progress::default()).unwrap();
        assert_eq!(c.total.bytes, 1 << 30, "progress counts the holes, as the copy does");
        assert!(c.need < 1 << 20, "but they take no room: {}", c.need);
        assert_eq!(scan(&[d.join("missing")], false, &Progress::default()).unwrap(), Count::default());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_cancel_stops_the_count_midway() {
        let d = tmp("cancel");
        for i in 0..2000 {
            fs::write(d.join(i.to_string()), "x").unwrap();
        }
        let p = Progress::default();
        p.cancel();
        assert_eq!(scan(std::slice::from_ref(&d), false, &p).unwrap_err().kind(), io::ErrorKind::Interrupted);
        // Cancelled by the window the first time the count so far is shown.
        let me: Arc<OnceLock<Weak<Progress>>> = Arc::new(OnceLock::new());
        let cell = me.clone();
        let wake: crate::io::Waker = Arc::new(move || {
            if let Some(p) = cell.get().and_then(Weak::upgrade) {
                p.cancel();
            }
        });
        let p = Arc::new(Progress::new(Some(wake)));
        // The stage's own wake-up goes before the window is listening, and
        // the next one waits its turn.
        p.begin_count();
        std::thread::sleep(Duration::from_millis(150));
        me.set(Arc::downgrade(&p)).unwrap();
        assert_eq!(scan(std::slice::from_ref(&d), false, &p).unwrap_err().kind(), io::ErrorKind::Interrupted);
        let seen = p.total().items;
        assert!(seen > 0 && seen < 2001 && !p.counted(), "stopped after {seen}");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_copies_within_one_cloning_disk_skip_the_room_check() {
        let d = std::env::temp_dir().join(format!("nova-files-share-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("f"), "x").unwrap();
        assert!(!may_share_blocks(&[d.join("missing")], &d), "what is not there is not on that disk");
        assert!(!may_share_blocks(&[PathBuf::from("/proc/self/status")], &d), "another disk shares nothing");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn room_refuses_what_does_not_fit_and_says_how_much() {
        assert!(room(0, 0).is_ok());
        assert!(room(5 << 30, 5 << 30).is_ok(), "exactly full fits");
        let err: io::Error = room(5 << 30, 1 << 30).unwrap_err().into();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert_eq!(err.to_string(), "не хватит места: нужно 5,37 ГБ, свободно 1,07 ГБ");
        assert_eq!(no_space(&err), Some(&NoSpace { need: 5 << 30, free: 1 << 30 }));
        assert_eq!(no_space(&io::Error::other("x")), None);
    }
}
