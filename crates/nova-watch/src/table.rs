// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which folders are watched for which targets, and what their events mean.
//!
//! Every target has a home: the folder itself, or a file's folder. While
//! the home is there it is watched for its entries; while it is not, the
//! nearest folder above it that exists (the anchor) is watched for the next
//! folder on the way to appear. Whenever something on the way may have
//! changed, the watches are worked out again from what is on disk now.

use crate::{
    sys::{Inotify, Raw},
    Error, Event, Kind, Target,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

/// A home: its entries and the folder itself going away.
const HOME: u32 = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_ATTRIB | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
/// An anchor: only a folder appearing in it, and it going away.
const ANCHOR: u32 = libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
/// The watched folder itself went away (or its disk did); the kernel adds
/// `IN_UNMOUNT` and `IN_IGNORED` without being asked.
const SELF_GONE: u32 = libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_UNMOUNT | libc::IN_IGNORED;
/// Entry events that may make a file target be there or not.
const ENTRY_MOVES: u32 = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO;
/// How many times the watches are worked out again when folders appear or
/// go while they are being added. Each round adds the watches first and
/// then looks at the disk, so a folder made after the look is reported by
/// its watch; more rounds are only for a tree that keeps changing under
/// us, and the next event starts over anyway.
const ROUNDS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Role {
    Home,
    /// Waiting for this entry to appear: the next folder on the way home.
    Anchor(OsString),
}

struct Reg {
    dir: PathBuf,
    role: Role,
    target: usize,
}

struct Entry {
    target: Target,
    present: bool,
    home_wd: Option<i32>,
    failed: Option<Error>,
}

/// What came since the last report.
#[derive(Default)]
struct Pending {
    touched: HashSet<usize>,
    /// Something on the way to a target may have appeared or gone.
    structural: bool,
    /// Renames out of a file target's name, by inotify cookie.
    moved_from: HashMap<u32, usize>,
    renamed: HashMap<usize, PathBuf>,
}

#[derive(Default)]
pub(crate) struct Table {
    entries: Vec<Entry>,
    /// Watches by descriptor; one folder through a link and directly, or
    /// home for one target and anchor for another, shares a watch.
    regs: HashMap<i32, Vec<Reg>>,
    pending: Pending,
}

impl Table {
    /// Watch exactly `targets` from now on. Returns the targets that cannot
    /// be watched.
    pub fn set(&mut self, ino: &Inotify, targets: Vec<Target>) -> Vec<Event> {
        let mut seen = HashSet::new();
        self.entries = targets
            .into_iter()
            .map(|t| Target { path: std::path::absolute(&t.path).unwrap_or(t.path), kind: t.kind })
            .filter(|t| seen.insert(t.path.clone()))
            .map(|target| Entry { target, present: false, home_wd: None, failed: None })
            .collect();
        self.pending = Pending::default();
        self.reconcile(ino).0
    }

    pub fn has_targets(&self) -> bool {
        !self.entries.is_empty()
    }

    #[cfg(test)]
    pub fn watches(&self) -> usize {
        self.regs.len()
    }

    /// Something was mounted or unmounted: a folder on the way may now be
    /// another one.
    pub fn mounts_changed(&mut self) {
        self.pending.structural = true;
    }

    /// Take in one event; true if it matters to a target.
    pub fn note(&mut self, raw: &Raw) -> bool {
        let p = &mut self.pending;
        if raw.mask & libc::IN_Q_OVERFLOW != 0 {
            // Events were lost: everything is read again.
            p.touched.extend(0..self.entries.len());
            p.structural = true;
            return true;
        }
        let Some(regs) = self.regs.get(&raw.wd) else { return false };
        let self_gone = raw.mask & SELF_GONE != 0;
        let name = raw.name.as_deref();
        let mut any = false;
        for reg in regs {
            let Some(e) = self.entries.get(reg.target) else { continue };
            match (&reg.role, e.target.kind) {
                (Role::Home, _) if self_gone => {
                    p.structural = true;
                    p.touched.insert(reg.target);
                    any = true;
                }
                (Role::Home, Kind::Dir) => {
                    if name.is_some() {
                        p.touched.insert(reg.target);
                        any = true;
                    }
                }
                (Role::Home, Kind::File) => {
                    if name.is_some() && name == e.target.path.file_name() {
                        p.touched.insert(reg.target);
                        p.structural |= raw.mask & ENTRY_MOVES != 0;
                        if raw.mask & libc::IN_MOVED_FROM != 0 {
                            p.moved_from.insert(raw.cookie, reg.target);
                        }
                        any = true;
                    }
                }
                (Role::Anchor(next), _) => {
                    if self_gone || name == Some(next.as_os_str()) {
                        p.structural = true;
                        any = true;
                    }
                }
            }
        }
        if raw.mask & libc::IN_MOVED_TO != 0 {
            if let (Some(&t), Some(name), Some(reg)) = (p.moved_from.get(&raw.cookie), name, regs.first()) {
                p.renamed.insert(t, reg.dir.join(name));
                any = true;
            }
        }
        any
    }

    /// What happened since the last report.
    pub fn flush(&mut self, ino: &Inotify) -> Vec<Event> {
        let p = std::mem::take(&mut self.pending);
        if p.touched.is_empty() && !p.structural && p.renamed.is_empty() {
            return Vec::new();
        }
        let before: Vec<bool> = self.entries.iter().map(|e| e.present).collect();
        let (mut out, replaced) = if p.structural { self.reconcile(ino) } else { (Vec::new(), HashSet::new()) };
        for (i, e) in self.entries.iter().enumerate() {
            if e.failed.is_some() {
                continue;
            }
            let path = e.target.path.clone();
            match (before.get(i).copied().unwrap_or(false), e.present) {
                (true, false) => out.push(match p.renamed.get(&i) {
                    Some(to) => Event::Renamed { from: path, to: to.clone() },
                    None => Event::Gone(path),
                }),
                (false, true) => out.push(Event::Appeared(path)),
                (true, true) if p.touched.contains(&i) || replaced.contains(&i) => out.push(Event::Changed(path)),
                _ => {}
            }
        }
        out
    }

    /// Work the watches out again from what is on disk. Returns the targets
    /// that newly cannot be watched, and those whose home is now another
    /// folder than before (made again, mounted over).
    fn reconcile(&mut self, ino: &Inotify) -> (Vec<Event>, HashSet<usize>) {
        let mut added: HashSet<i32> = HashSet::new();
        let mut regs: HashMap<i32, Vec<Reg>> = HashMap::new();
        let mut errors: Vec<Option<Error>> = Vec::new();
        for _ in 0..ROUNDS {
            regs.clear();
            errors = vec![None; self.entries.len()];
            let plan: Vec<(PathBuf, Role)> = self.entries.iter().map(|e| resolve(&home(&e.target))).collect();
            let mut by_dir: BTreeMap<&Path, (u32, Vec<usize>)> = BTreeMap::new();
            for (i, (dir, role)) in plan.iter().enumerate() {
                let d = by_dir.entry(dir).or_default();
                d.0 |= if *role == Role::Home { HOME } else { ANCHOR };
                d.1.push(i);
            }
            let mut stable = true;
            let mut wd_of: HashMap<&Path, i32> = HashMap::new();
            let mut mask_of: HashMap<i32, u32> = HashMap::new();
            for (dir, (mask, users)) in &by_dir {
                match ino.add(dir, mask | libc::IN_ONLYDIR) {
                    Ok(wd) => {
                        added.insert(wd);
                        wd_of.insert(dir, wd);
                        *mask_of.entry(wd).or_default() |= mask;
                    }
                    // It went away after it was looked at.
                    Err(e) if matches!(e.raw_os_error(), Some(libc::ENOENT | libc::ENOTDIR)) => stable = false,
                    Err(e) => {
                        let err = Error::from_io(&e, false);
                        for &i in users {
                            errors[i] = Some(err.clone());
                        }
                    }
                }
            }
            // A folder reached by two paths has one watch: it must hear
            // what both ask for.
            for (dir, wd) in &wd_of {
                let all = mask_of.get(wd).copied().unwrap_or(0);
                if by_dir.get(dir).is_some_and(|d| d.0 != all) {
                    if let Err(e) = ino.add(dir, all | libc::IN_ONLYDIR) {
                        tracing::debug!(dir = %dir.display(), %e, "watch: cannot widen a shared watch");
                    }
                }
            }
            for (i, (dir, role)) in plan.iter().enumerate() {
                if let Some(&wd) = wd_of.get(dir.as_path()) {
                    regs.entry(wd).or_default().push(Reg { dir: dir.clone(), role: role.clone(), target: i });
                }
            }
            // The watches are in place: what appears from now on is heard.
            // Anything that appeared before it is seen by looking again.
            if stable && self.entries.iter().zip(&plan).all(|(e, p)| resolve(&home(&e.target)) == *p) {
                break;
            }
        }
        for wd in self.regs.keys().copied().chain(added).collect::<HashSet<_>>() {
            if !regs.contains_key(&wd) {
                ino.remove(wd);
            }
        }
        self.regs = regs;
        let mut homes: HashMap<usize, i32> = HashMap::new();
        for (wd, regs) in &self.regs {
            for r in regs.iter().filter(|r| r.role == Role::Home) {
                homes.insert(r.target, *wd);
            }
        }
        let mut failed = Vec::new();
        let mut replaced = HashSet::new();
        for (i, (e, err)) in self.entries.iter_mut().zip(errors).enumerate() {
            if let Some(err) = &err {
                if e.failed.as_ref() != Some(err) {
                    tracing::warn!(path = %e.target.path.display(), %err, "watch: cannot watch");
                    failed.push(Event::Failed { path: e.target.path.clone(), error: err.clone() });
                }
                e.failed = Some(err.clone());
                continue;
            }
            e.failed = None;
            let wd = homes.get(&i).copied();
            if e.home_wd.is_some() && wd.is_some() && e.home_wd != wd {
                replaced.insert(i);
            }
            e.home_wd = wd;
            e.present = wd.is_some() && (e.target.kind == Kind::Dir || e.target.path.exists());
        }
        (failed, replaced)
    }
}

/// The folder whose watch reports the target.
fn home(t: &Target) -> PathBuf {
    match t.kind {
        Kind::Dir => t.path.clone(),
        Kind::File => t.path.parent().map_or_else(|| PathBuf::from("/"), Path::to_path_buf),
    }
}

/// Which folder to watch for `home`, and as what.
fn resolve(home: &Path) -> (PathBuf, Role) {
    if is_dir(home) {
        return (home.to_path_buf(), Role::Home);
    }
    for a in home.ancestors().skip(1) {
        if is_dir(a) {
            let next = home.strip_prefix(a).ok().and_then(|r| r.components().next()).map(|c| c.as_os_str().to_os_string()).unwrap_or_default();
            return (a.to_path_buf(), Role::Anchor(next));
        }
    }
    (PathBuf::from("/"), Role::Anchor(OsString::new()))
}

fn is_dir(p: &Path) -> bool {
    match std::fs::metadata(p) {
        Ok(m) => m.is_dir(),
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound && e.raw_os_error() != Some(libc::ENOTDIR) {
                tracing::debug!(path = %p.display(), %e, "watch: cannot look at a folder");
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-watch-table-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("temp folder");
        d
    }

    #[test]
    fn a_missing_folder_is_waited_for_at_the_nearest_one_that_exists() {
        let d = tmp("resolve");
        assert_eq!(resolve(&d), (d.clone(), Role::Home));
        assert_eq!(resolve(&d.join("a/b/c")), (d.clone(), Role::Anchor("a".into())));
        fs::create_dir(d.join("a")).expect("folder");
        assert_eq!(resolve(&d.join("a/b/c")), (d.join("a"), Role::Anchor("b".into())));
        // A file where a folder should be is not the way home.
        fs::write(d.join("a/b"), "").expect("file");
        assert_eq!(resolve(&d.join("a/b/c")), (d.join("a"), Role::Anchor("b".into())));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn targets_in_one_folder_share_its_watch_and_old_watches_go() {
        let d = tmp("share");
        fs::write(d.join("f"), "").expect("file");
        let ino = Inotify::new().expect("inotify");
        let mut t = Table::default();
        let failed = t.set(&ino, vec![Target::dir(&d), Target::file(d.join("f")), Target::file(d.join("none")), Target::dir(d.join("x/y"))]);
        assert!(failed.is_empty());
        assert_eq!(t.watches(), 1, "home of three, anchor of one");
        assert_eq!(t.entries.iter().map(|e| e.present).collect::<Vec<_>>(), [true, true, false, false]);
        t.set(&ino, vec![]);
        assert_eq!(t.watches(), 0);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_rename_out_of_a_file_name_is_paired_by_cookie() {
        let d = tmp("cookie");
        fs::write(d.join("f"), "").expect("file");
        let ino = Inotify::new().expect("inotify");
        let mut t = Table::default();
        t.set(&ino, vec![Target::file(d.join("f"))]);
        let wd = *t.regs.keys().next().expect("watch");
        let raw = |mask, cookie, name: &str| Raw { wd, mask, cookie, name: Some(name.into()) };
        assert!(!t.note(&raw(libc::IN_CREATE, 0, "other")));
        assert!(t.note(&raw(libc::IN_MOVED_FROM, 9, "f")));
        assert!(t.note(&raw(libc::IN_MOVED_TO, 9, "g")));
        fs::rename(d.join("f"), d.join("g")).expect("rename");
        assert_eq!(t.flush(&ino), [Event::Renamed { from: d.join("f"), to: d.join("g") }]);
        let _ = fs::remove_dir_all(d);
    }
}
