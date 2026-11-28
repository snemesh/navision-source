// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The watcher against real folders: what agents, editors, build tools and
//! git do to the files a window shows.

use crate::{Event, Target, Watch, Watcher};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

/// How long a report may take on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(30);
/// Longer than changes are gathered for: no report in this long means
/// nothing more is coming.
const QUIET: Duration = Duration::from_millis(900);

struct Probe {
    w: Watcher,
    rx: Receiver<Event>,
    sets: u64,
}

impl Probe {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let w = Watcher::new(move |evs| {
            for e in evs {
                let _ = tx.send(e);
            }
        })
        .expect("watcher");
        Self { w, rx, sets: 0 }
    }

    /// Watch `targets` and return once the thread has taken them in.
    fn watch(&mut self, targets: Vec<Target>) {
        self.w.watch(targets);
        self.sets += 1;
        let until = Instant::now() + PATIENCE;
        while self.w.applied() < self.sets {
            assert!(Instant::now() < until, "the watcher did not take the targets in");
            std::thread::sleep(Duration::from_millis(5)); // a look between checks; PATIENCE bounds the wait
        }
    }

    /// Events until one is `want`; all of them.
    fn until(&self, want: &Event) -> Vec<Event> {
        let mut seen = Vec::new();
        let until = Instant::now() + PATIENCE;
        while Instant::now() < until {
            if let Ok(e) = self.rx.recv_timeout(Duration::from_millis(50)) {
                let done = e == *want;
                seen.push(e);
                if done {
                    return seen;
                }
            }
        }
        panic!("no {want:?}; got {seen:?}");
    }

    /// Everything until nothing comes for a while.
    fn rest(&self) -> Vec<Event> {
        let mut seen = Vec::new();
        while let Ok(e) = self.rx.recv_timeout(QUIET) {
            seen.push(e);
        }
        seen
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nova-watch-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).expect("temp folder");
    d
}

fn changed(p: &Path) -> Event {
    Event::Changed(p.to_path_buf())
}

#[test]
fn a_build_folder_made_again_is_watched_again() {
    let d = tmp("build");
    let build = d.join("build");
    fs::create_dir(&build).expect("folder");
    let mut p = Probe::new();
    p.watch(vec![Target::dir(&build)]);
    fs::write(build.join("a.o"), "").expect("write");
    p.until(&changed(&build));
    // `rm -rf build && mkdir build`: one moment, still there.
    fs::remove_dir_all(&build).expect("rm");
    fs::create_dir(&build).expect("mkdir");
    let seen = p.until(&changed(&build));
    assert!(!seen.contains(&Event::Gone(build.clone())), "{seen:?}");
    fs::write(build.join("b.o"), "").expect("write");
    p.until(&changed(&build));
    // Gone for a while, then made again.
    fs::remove_dir_all(&build).expect("rm");
    p.until(&Event::Gone(build.clone()));
    fs::create_dir(&build).expect("mkdir");
    p.until(&Event::Appeared(build.clone()));
    fs::write(build.join("c.o"), "").expect("write");
    p.until(&changed(&build));
    // Renamed away and replaced.
    fs::rename(&build, d.join("build.old")).expect("rename");
    fs::create_dir(&build).expect("mkdir");
    p.until(&changed(&build));
    fs::write(d.join("build.old/old"), "").expect("write");
    fs::write(build.join("new"), "").expect("write");
    p.until(&changed(&build));
    let _ = fs::remove_dir_all(d);
}

#[test]
fn a_folder_deep_under_missing_ones_appears_when_made() {
    let d = tmp("deep");
    let deep = d.join("a/b/c");
    let file = deep.join("f.rs");
    let mut p = Probe::new();
    p.watch(vec![Target::dir(&deep), Target::file(&file)]);
    fs::create_dir_all(&deep).expect("mkdir -p");
    p.until(&Event::Appeared(deep.clone()));
    fs::write(&file, "fn main() {}").expect("write");
    p.until(&Event::Appeared(file.clone()));
    // The folder above goes, with the file.
    fs::remove_dir_all(d.join("a")).expect("rm");
    let seen = p.until(&Event::Gone(file.clone()));
    let mut seen = [seen, p.rest()].concat();
    seen.retain(|e| *e != Event::Gone(file.clone()));
    assert!(seen.iter().all(|e| *e == Event::Gone(deep.clone()) || *e == changed(&deep)), "{seen:?}");
    let _ = fs::remove_dir_all(d);
}

#[test]
fn a_save_through_a_temporary_file_is_a_change() {
    let d = tmp("atomic");
    let f = d.join("main.rs");
    fs::write(&f, "old").expect("write");
    let mut p = Probe::new();
    p.watch(vec![Target::file(&f)]);
    // How agents and most editors save.
    let tmp = d.join(".main.rs.tmp");
    fs::write(&tmp, "new").expect("write");
    fs::rename(&tmp, &f).expect("rename");
    assert_eq!(p.until(&changed(&f)), [changed(&f)]);
    // Vim: the old file becomes the backup, a new one is written, the
    // backup goes.
    let backup = d.join("main.rs~");
    fs::rename(&f, &backup).expect("rename");
    fs::write(&f, "newer").expect("write");
    fs::remove_file(&backup).expect("rm");
    assert_eq!(p.until(&changed(&f)), [changed(&f)]);
    // Written in place.
    fs::write(&f, "in place").expect("write");
    assert_eq!(p.until(&changed(&f)), [changed(&f)]);
    // Nothing about the neighbours.
    fs::write(d.join("other.rs"), "").expect("write");
    assert_eq!(p.rest(), []);
    let _ = fs::remove_dir_all(d);
}

#[test]
fn a_renamed_file_is_followed_to_its_new_name() {
    let d = tmp("rename");
    let away = tmp("rename-away");
    let f = d.join("notes.md");
    let g = d.join("notes-old.md");
    fs::write(&f, "").expect("write");
    let mut p = Probe::new();
    p.watch(vec![Target::file(&f)]);
    fs::rename(&f, &g).expect("rename");
    assert_eq!(p.until(&Event::Renamed { from: f.clone(), to: g.clone() }).len(), 1);
    // Back, then into a folder nobody watches.
    fs::rename(&g, &f).expect("rename");
    p.until(&Event::Appeared(f.clone()));
    fs::rename(&f, away.join("notes.md")).expect("rename");
    p.until(&Event::Gone(f.clone()));
    fs::write(&f, "").expect("write");
    p.until(&Event::Appeared(f.clone()));
    let _ = fs::remove_dir_all(d);
    let _ = fs::remove_dir_all(away);
}

#[test]
fn a_branch_switch_is_seen_in_folders_and_files() {
    let d = tmp("checkout");
    let src = d.join("src");
    let only = d.join("feature");
    let main = src.join("main.rs");
    fs::create_dir(&src).expect("mkdir");
    fs::write(&main, "v1").expect("write");
    let mut p = Probe::new();
    p.watch(vec![Target::dir(&d), Target::dir(&src), Target::file(&main), Target::dir(&only)]);
    // `git checkout feature`: files are unlinked and written anew, a
    // folder of that branch appears.
    fs::remove_file(&main).expect("rm");
    fs::write(&main, "v2").expect("write");
    fs::write(src.join("lib.rs"), "").expect("write");
    fs::create_dir(&only).expect("mkdir");
    fs::write(only.join("x"), "").expect("write");
    let mut seen = p.until(&Event::Appeared(only.clone()));
    seen.extend(p.rest());
    for want in [changed(&d), changed(&src), changed(&main)] {
        assert!(seen.contains(&want), "no {want:?} in {seen:?}");
    }
    // And back.
    fs::remove_dir_all(&only).expect("rm");
    fs::remove_file(src.join("lib.rs")).expect("rm");
    p.until(&Event::Gone(only.clone()));
    let _ = fs::remove_dir_all(d);
}

#[test]
fn one_folder_through_a_link_and_directly_reports_both() {
    let d = tmp("alias");
    let real = d.join("real");
    let link = d.join("link");
    fs::create_dir(&real).expect("mkdir");
    std::os::unix::fs::symlink(&real, &link).expect("link");
    let mut p = Probe::new();
    p.watch(vec![Target::dir(&link), Target::dir(&real)]);
    fs::write(real.join("x"), "").expect("write");
    let mut seen = p.until(&changed(&real));
    seen.extend(p.rest());
    assert!(seen.contains(&changed(&link)), "{seen:?}");
    let _ = fs::remove_dir_all(d);
}

#[test]
fn nothing_wakes_the_thread_while_nothing_changes() {
    let d = tmp("idle");
    let gone = d.join("deleted");
    fs::create_dir(&gone).expect("mkdir");
    let mut p = Probe::new();
    p.watch(vec![Target::dir(&d), Target::dir(&gone), Target::file(d.join("missing/file"))]);
    // The case that once looked again twice a second forever.
    fs::remove_dir(&gone).expect("rm");
    p.until(&Event::Gone(gone.clone()));
    p.rest();
    let (before, mounts) = (p.w.wakeups(), p.w.mount_wakeups());
    std::thread::sleep(Duration::from_secs(3));
    // A mount or unmount anywhere on the machine is a change the watcher
    // must see (a disk mounted again), and a busy runner has them: each
    // wakes it, with one more to gather what it changed. Nothing else may.
    let by_mounts = p.w.mount_wakeups() - mounts;
    let woke = p.w.wakeups() - before;
    assert!(woke <= 2 * by_mounts, "the thread woke with nothing to do: {woke} times, {by_mounts} of them by the mount table");
    let _ = fs::remove_dir_all(d);
}

#[test]
fn a_new_set_of_targets_replaces_the_old_one() {
    let d = tmp("replace");
    let (a, b) = (d.join("a"), d.join("b"));
    fs::create_dir(&a).expect("mkdir");
    fs::create_dir(&b).expect("mkdir");
    let mut p = Probe::new();
    p.watch(vec![Target::dir(&a)]);
    p.watch(vec![Target::dir(&b)]);
    fs::write(a.join("x"), "").expect("write");
    fs::write(b.join("x"), "").expect("write");
    assert_eq!(p.until(&changed(&b)), [changed(&b)]);
    assert_eq!(p.rest(), []);
    let _ = fs::remove_dir_all(d);
}

fn mount_tmpfs(at: &Path) -> bool {
    let (src, dst, ty) = (c"none", std::ffi::CString::new(at.as_os_str().as_encoded_bytes()).expect("path"), c"tmpfs");
    // Safety: valid C strings; no data.
    unsafe { libc::mount(src.as_ptr(), dst.as_ptr(), ty.as_ptr(), 0, std::ptr::null()) == 0 }
}

fn unmount(at: &Path) {
    let dst = std::ffi::CString::new(at.as_os_str().as_encoded_bytes()).expect("path");
    // Safety: a valid C string.
    assert_eq!(unsafe { libc::umount2(dst.as_ptr(), libc::MNT_DETACH) }, 0, "umount");
}

/// Needs the right to mount: as root in a mount namespace of its own,
/// `sudo unshare -m <test binary> --ignored a_disk`.
#[test]
#[ignore = "mounts a tmpfs: run as root under unshare -m"]
fn a_disk_unmounted_and_mounted_again_is_followed() {
    let d = tmp("mount");
    let disk = d.join("disk");
    let photos = disk.join("photos");
    fs::create_dir(&disk).expect("mkdir");
    assert!(mount_tmpfs(&disk), "cannot mount: {}", std::io::Error::last_os_error());
    fs::create_dir(&photos).expect("mkdir");
    let mut p = Probe::new();
    p.watch(vec![Target::dir(&photos)]);
    fs::write(photos.join("a.jpg"), "").expect("write");
    p.until(&changed(&photos));
    unmount(&disk);
    p.until(&Event::Gone(photos.clone()));
    // Mounted again over the same (empty) folder: no inotify event says so.
    assert!(mount_tmpfs(&disk), "cannot mount again");
    fs::create_dir(&photos).expect("mkdir");
    p.until(&Event::Appeared(photos.clone()));
    fs::write(photos.join("b.jpg"), "").expect("write");
    p.until(&changed(&photos));
    unmount(&disk);
    let _ = fs::remove_dir_all(d);
}
