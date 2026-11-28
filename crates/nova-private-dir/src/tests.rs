// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The directory: private and ours, one owner at a time, no symlink anywhere on the way, and a write that fails at
//! any step either changed nothing or leaves the marker the next open refuses.
use super::*;
use std::{os::unix::fs::{symlink, PermissionsExt}, path::PathBuf, sync::atomic::{AtomicU32, Ordering}};

/// A scratch directory 0700 under the temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("nova-private-dir-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&path).unwrap();
        // Not group-writable whatever the umask: the walk refuses ancestors others may change.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
    fn path_of(&self, name: &str) -> PathBuf { self.0.join(name) }
}

impl Drop for Scratch {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn mode(path: &Path) -> u32 { std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777 }

#[test]
fn a_maximum_read_budget_does_not_wrap() {
    let scratch = Scratch::new();
    // Exercise read using a known private directory independent of the test container's root owner.
    let mut dir = PrivateDir { fd: File::open(&scratch.0).unwrap().into(), fault: None };
    dir.create("data", b"record").unwrap();
    assert_eq!(dir.read("data", u64::MAX).unwrap().as_deref(), Some(b"record".as_slice()));
}

#[test]
fn init_makes_a_private_directory_and_one_owner_holds_it() {
    let scratch = Scratch::new();
    let path = scratch.0.join("state");
    let first = PrivateDir::open(&path, true).unwrap();
    assert_eq!(mode(&path), 0o700);
    assert!(PrivateDir::open(&path, true).is_err(), "init of an existing directory");
    let second = PrivateDir::open(&path, false).unwrap_err();
    assert_eq!(second.kind(), io::ErrorKind::PermissionDenied, "{second}");
    drop(first);
    PrivateDir::open(&path, false).unwrap();
    assert!(PrivateDir::open(&scratch.0.join("missing"), false).is_err());
    assert!(PrivateDir::open(Path::new("relative/state"), true).is_err());
    assert!(PrivateDir::open(&scratch.0.join("a/../state"), false).is_err());
}

#[test]
fn a_wide_foreign_or_symlinked_directory_is_refused() {
    let scratch = Scratch::new();
    let path = scratch.0.join("state");
    drop(PrivateDir::open(&path, true).unwrap());
    for wide in [0o750, 0o701, 0o777] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(wide)).unwrap();
        assert!(PrivateDir::open(&path, false).is_err(), "{wide:o}");
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    // Root's directory is a trusted ancestor but never ours to hold.
    assert!(PrivateDir::open(Path::new("/usr"), false).is_err());
    // The directory or any ancestor behind a symlink.
    symlink(&path, scratch.0.join("alias")).unwrap();
    assert!(PrivateDir::open(&scratch.0.join("alias"), false).is_err());
    std::fs::create_dir(scratch.0.join("real")).unwrap();
    symlink(scratch.0.join("real"), scratch.0.join("hop")).unwrap();
    assert!(PrivateDir::open(&scratch.0.join("hop/state"), true).is_err());
    assert!(!scratch.0.join("real/state").exists(), "nothing made behind the symlink");
    // An ancestor others may write (not sticky) lets them swap the next component.
    std::fs::set_permissions(&scratch.0, std::fs::Permissions::from_mode(0o772)).unwrap();
    assert!(PrivateDir::open(&path, false).is_err());
    std::fs::set_permissions(&scratch.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    PrivateDir::open(&path, false).unwrap();
}

#[test]
fn files_are_read_only_when_ours_regular_private_and_small() {
    let scratch = Scratch::new();
    let path = scratch.0.join("state");
    let mut dir = PrivateDir::open(&path, true).unwrap();
    assert_eq!(dir.read("file", 16).unwrap(), None);
    dir.create("file", b"secret").unwrap();
    assert_eq!(mode(&path.join("file")), 0o600);
    assert!(dir.create("file", b"again").is_err(), "create never overwrites");
    assert_eq!(dir.read("file", 16).unwrap().unwrap(), b"secret");
    assert!(dir.read("file", 5).is_err(), "over the budget");
    std::fs::set_permissions(path.join("file"), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(dir.read("file", 16).is_err(), "readable by others");
    std::fs::write(scratch.0.join("outside"), b"x").unwrap();
    std::fs::set_permissions(scratch.0.join("outside"), std::fs::Permissions::from_mode(0o600)).unwrap();
    symlink(scratch.0.join("outside"), path.join("link")).unwrap();
    assert!(dir.read("link", 16).is_err(), "a symlink is never followed");
    assert!(dir.has("link").unwrap());
    std::fs::create_dir(path.join("sub")).unwrap();
    assert!(dir.read("sub", 16).is_err(), "not a regular file");
}

#[test]
fn a_write_that_fails_at_any_step_changed_nothing_or_is_refused_next_time() {
    // (step, the next open refuses, what the file holds once a person removed the marker)
    let cases = [
        (Step::Marker, false, "old"),
        (Step::Write, true, "old"),
        (Step::Rename, true, "old"),
        (Step::Unmark, true, "new"),
        (Step::AfterAll, false, "new"),
    ];
    for (step, refused, holds) in cases {
        let scratch = Scratch::new();
        let path = scratch.0.join("state");
        let mut dir = PrivateDir::open(&path, true).unwrap();
        dir.replace("file", b"old").unwrap();
        dir.fail_at(Some(step));
        assert!(dir.replace("file", b"new").is_err(), "{step:?}");
        drop(dir);
        assert_eq!(PrivateDir::open(&path, false).is_err(), refused, "{step:?}");
        if refused { std::fs::remove_file(path.join(PENDING)).unwrap(); }
        let mut dir = PrivateDir::open(&path, false).unwrap();
        assert_eq!(dir.read("file", 16).unwrap().unwrap(), holds.as_bytes(), "{step:?}");
        // A leftover `file.new` from the broken write does not block the next one.
        dir.replace("file", b"next").unwrap();
        assert_eq!(dir.read("file", 16).unwrap().unwrap(), b"next");
        assert!(!dir.has("file.new").unwrap() && !dir.has(PENDING).unwrap());
    }
}

#[test]
fn the_pinned_descriptor_ignores_a_renamed_path() {
    let scratch = Scratch::new();
    let path = scratch.0.join("state");
    let mut dir = PrivateDir::open(&path, true).unwrap();
    std::fs::rename(&path, scratch.0.join("moved")).unwrap();
    std::fs::create_dir(&path).unwrap();
    dir.replace("file", b"kept").unwrap();
    assert!(scratch.0.join("moved/file").exists() && !path.join("file").exists());
}

#[test]
fn a_lock_a_forked_child_holds_for_a_moment_is_waited_for_and_a_real_owner_is_refused() {
    let scratch = Scratch::new();
    let path = scratch.path_of("state");
    let first = PrivateDir::open(&path, true).unwrap();
    // A child forked while the first owner is open keeps a copy of its locked description, as a child of another
    // thread does between fork and exec.
    // SAFETY: the child calls only async-signal-safe functions (usleep, _exit).
    let child = unsafe { libc::fork() };
    assert!(child >= 0);
    if child == 0 {
        // SAFETY: async-signal-safe; the child ends without running anything of the test harness.
        unsafe { libc::usleep(100_000); libc::_exit(0) };
    }
    drop(first);
    // Still locked by the child's copy for ~100 ms: waited for, not refused.
    let again = PrivateDir::open(&path, false);
    let mut status = 0;
    // SAFETY: our own child.
    unsafe { libc::waitpid(child, &mut status, 0) };
    let again = again.unwrap();
    // A real second owner holds it for good: refused after the patience.
    let refused = PrivateDir::open(&path, false).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied, "{refused}");
    drop(again);
}
