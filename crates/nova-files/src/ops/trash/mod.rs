// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The trash, as freedesktop.org describes it: the home trash and the
//! trashes of other disks, the record of where each item came from,
//! putting items back from it, and emptying it.

mod restore;

use super::copy::put;
use super::remove::remove_tree_forced;
use super::*;
pub use restore::restore;

/// `src` has left the `files` of a trash: its `.trashinfo` goes too, so the
/// trash keeps no record of something no longer in it.
pub(super) fn forget_trashed(src: &Path) {
    let (Some(root), Some(name)) = (trash_of(src), src.file_name()) else { return };
    let _ = fs::remove_file(record_of(&root, name));
}

/// The `.trashinfo` of the item `name` in the trash `root`.
fn record_of(root: &Path, name: &OsStr) -> PathBuf {
    let mut record = name.to_owned();
    record.push(".trashinfo");
    root.join("info").join(record)
}

/// `path` is an item directly inside the `files` of one of this user's trashes.
pub fn in_trash(path: &Path) -> bool {
    trash_of(path).or_else(|| trash_of(&real(path))).is_some()
}

/// `path` is the `files` of one of this user's trashes or lies in it, told
/// from the path alone (no disk is asked: the window's thread may call
/// it). Nothing is put there but by the trash itself: an item dropped on
/// a folder in the trash would have no record, would not show, and would
/// go with the next «Очистить корзину» (#490 п.5).
pub fn within_trash(path: &Path) -> bool {
    let uid = uid().to_string();
    let home = trash_dir();
    path.ancestors().any(|a| {
        let Some(root) = a.parent().filter(|_| a.file_name() == Some(OsStr::new("files"))) else { return false };
        let name = root.file_name();
        home.as_deref() == Some(root)
            || name == Some(OsStr::new(&format!(".Trash-{uid}")))
            || (name == Some(OsStr::new(&uid)) && root.parent().and_then(Path::file_name) == Some(OsStr::new(".Trash")))
    })
}

/// The record of the item `item` of a trash, and where it says the item
/// came from.
pub(super) fn origin_of(item: &Path) -> io::Result<(PathBuf, PathBuf)> {
    let unknown = || io::Error::new(io::ErrorKind::NotFound, "не знаю, откуда этот файл");
    let root = root_of(item)?;
    let name = item.file_name().ok_or_else(|| invalid("нет имени"))?;
    let record = record_of(&root, name);
    let text = match fs::read_to_string(&record) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(unknown()),
        Err(e) => return Err(e),
    };
    let original = original_path(&text, &root).ok_or_else(unknown)?;
    Ok((record, original))
}

/// The trash whose `files` holds the item `item`.
fn root_of(item: &Path) -> io::Result<PathBuf> {
    trash_of(item).or_else(|| trash_of(&real(item))).ok_or_else(|| invalid("этого нет в корзине"))
}

/// Where a `.trashinfo` (its text `record`) says its item came from. A
/// disk's trash may keep the path relative to the top of that disk, or
/// a full one; either must stay on that disk: a record on a stick
/// anyone could write saying `/home/…/.config/autostart/x.desktop` would
/// otherwise put a file there on «Вернуть» (#490 п.4). Only the home
/// trash, which nobody else writes, may send an item anywhere.
pub(super) fn original_path(record: &str, root: &Path) -> Option<PathBuf> {
    let mut in_group = false;
    let mut found = None;
    for line in record.lines().map(str::trim) {
        if line.starts_with('[') {
            in_group = line == "[Trash Info]";
        } else if let Some(v) = line.strip_prefix("Path=").filter(|_| in_group) {
            found = Some(v);
            break;
        }
    }
    let path = PathBuf::from(OsString::from_vec(nova_paths::uri::percent_decode(found?)?));
    let Some(top) = disk_top(root) else {
        // The home trash keeps full paths.
        return path.is_absolute().then_some(path);
    };
    let full = if path.is_absolute() { path } else { top.join(path) };
    // `..` could lead out of the disk; the top itself is no item's place.
    let stays = full.starts_with(top) && full != top && !full.components().any(|c| c == std::path::Component::ParentDir);
    stays.then_some(full)
}

/// The top of the disk whose trash `root` is (`$top/.Trash-$uid`,
/// `$top/.Trash/$uid`); `None`: the home trash.
fn disk_top(root: &Path) -> Option<&Path> {
    let up = root.parent()?;
    if root.file_name()?.as_bytes().starts_with(b".Trash-") {
        Some(up)
    } else if up.file_name() == Some(OsStr::new(".Trash")) {
        up.parent()
    } else {
        None
    }
}

/// What a record in the trash `root` says of `original`: in a disk's
/// trash the path from the top of that disk, as the Trash specification
/// asks, so the item goes back where it was when the disk is mounted
/// somewhere else next time (a stick on another machine, `/media/u/X1`
/// for `/media/u/X`); a full path there would point off the disk then,
/// and «Вернуть» would refuse it. The home trash keeps full paths.
fn recorded<'a>(original: &'a Path, root: &Path) -> &'a Path {
    disk_top(root).and_then(|top| original.strip_prefix(top).ok()).filter(|rel| !rel.as_os_str().is_empty()).unwrap_or(original)
}

/// The trash whose `files` holds `src`, told from the path alone — no look
/// at other disks, one of which might not answer.
pub(super) fn trash_of(src: &Path) -> Option<PathBuf> {
    let root = src.parent().filter(|d| d.file_name() == Some(OsStr::new("files")))?.parent()?;
    let (uid, name) = (uid(), root.file_name()?);
    let home = trash_dir().is_some_and(|t| t == root);
    let own = name == OsStr::new(&format!(".Trash-{uid}"));
    let shared = name == OsStr::new(&uid.to_string()) && root.parent().is_some_and(|s| s.file_name() == Some(OsStr::new(".Trash")) && shared_trash_ok(s));
    (home || ((own || shared) && own_dir(root, uid))).then(|| root.to_owned())
}

pub(super) fn remove_tree(p: &Path) -> io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }
}

/// The freedesktop.org trash of the home disk (`~/.local/share/Trash`).
pub fn trash_dir() -> Option<PathBuf> {
    Some(nova_paths::xdg::data_home().join("Trash"))
}

/// Move to the trash, writing `.trashinfo` so other file managers can
/// restore. A file on another disk goes to that disk's own trash
/// (`.Trash-$uid` at its top), so nothing is copied between disks. Only
/// where that disk has no trash of its own (its top is not ours to write)
/// is the item copied to the home trash: such a job waits its turn on the
/// home disk and checks the room there first (`io/run.rs`, #490 п.2).
pub fn trash(paths: &[PathBuf], p: &Progress) -> Report {
    let home = trash_dir();
    let mut report = Report::default();
    for src in paths {
        if p.cancelled() {
            report.cancelled = true;
            break;
        }
        // Trashing a link trashes the link, never what it points to.
        match trash_one(&real(src), home.as_deref(), p, &mut report) {
            Ok(target) => report.did(src, target),
            Err(_) if p.cancelled() => {
                report.cancelled = true;
                break;
            }
            Err(e) => report.failed.push((src.clone(), e)),
        }
        p.item_done();
    }
    report
}

pub(super) fn trash_one(src: &Path, home: Option<&Path>, p: &Progress, report: &mut Report) -> io::Result<PathBuf> {
    let dev = fs::symlink_metadata(src)?.dev();
    let root = match local_trash(src, dev, home, Make::Yes).or_else(|| home.map(Path::to_owned)) {
        Some(t) => t,
        None => return Err(io::Error::new(io::ErrorKind::NotFound, "корзина не найдена")),
    };
    trash_at(src, src, &root, p, report)
}

/// Whether looking for a disk's trash may make it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Make {
    /// Something is going in now: a missing trash is made.
    Yes,
    /// Only a question: nothing is made, the answer is whether one is
    /// there or could be. A question that made `.Trash-$uid` left an
    /// empty trash on a stick nobody deleted anything from, and «Корзина»
    /// listed it from then on.
    No,
}

/// The trash on the disk `dev` of `src`: the home one when it is on that
/// disk, else the disk's own. None when that disk has none (a trash there
/// could not be made).
fn local_trash(src: &Path, dev: u64, home: Option<&Path>, make: Make) -> Option<PathBuf> {
    #[cfg(test)]
    if tests::NO_TRASH.with(|n| n.borrow().as_ref().is_some_and(|n| src.starts_with(n))) {
        return None;
    }
    match home {
        Some(h) if same_disk(h, dev) => Some(h.to_owned()),
        _ => disk_trash(src, dev, make),
    }
}

/// The disk holding `path` has a trash, or one can be made there: what is
/// there can go to it rather than be deleted for good. Only asks: nothing
/// is made until something goes in.
pub(super) fn has_trash(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| local_trash(path, m.dev(), trash_dir().as_deref(), Make::No).is_some())
}

/// Put `src` in the trash of its own disk, recorded as deleted from
/// `original` (the name it had before it was moved aside to make room):
/// where it is in the trash now. Ok(None) when its disk has no trash:
/// nothing was done, and nothing is copied to another disk's trash.
pub(super) fn trash_here_as(src: &Path, original: &Path, p: &Progress, report: &mut Report) -> io::Result<Option<PathBuf>> {
    let dev = fs::symlink_metadata(src)?.dev();
    let Some(root) = local_trash(src, dev, trash_dir().as_deref(), Make::Yes) else { return Ok(None) };
    trash_at(src, original, &root, p, report).map(Some)
}

/// The trash `src` would go to when it has none on its own disk: the home
/// one, on another disk (see [`fn@trash`]). None when its disk has one.
pub(super) fn foreign_trash(src: &Path) -> Option<PathBuf> {
    let home = trash_dir()?;
    let dev = fs::symlink_metadata(src).ok()?.dev();
    local_trash(src, dev, Some(&home), Make::No).is_none().then_some(home)
}

/// Items on their way into a trash, by their name there. Their record is
/// written first (so two jobs never take one name), the item comes after
/// — over a copy from another disk, a long time after. «Очистить корзину»
/// in the meantime leaves both alone: it would otherwise take the record
/// as an orphan and the item would stay in the trash with no way back
/// (#490 п.9), or remove a copy still being written.
static ARRIVING: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

fn arriving(item: &Path) -> bool {
    ARRIVING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|a| a == item)
}

/// `target` is arriving while this lives.
struct Arriving(PathBuf);

impl Arriving {
    fn new(target: &Path) -> Self {
        ARRIVING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(target.to_owned());
        Self(target.to_owned())
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        let mut a = ARRIVING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = a.iter().position(|t| *t == self.0) {
            a.swap_remove(i);
        }
    }
}

/// Move `src` into the trash `root`, its record saying it came from `original`.
fn trash_at(src: &Path, original: &Path, root: &Path, p: &Progress, report: &mut Report) -> io::Result<PathBuf> {
    let name = original.file_name().ok_or_else(|| invalid("нет имени"))?;
    let (files, info) = (root.join("files"), root.join("info"));
    for d in [&files, &info] {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(d)?;
    }
    let said = recorded(original, root).as_os_str().as_bytes();
    let record = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", nova_paths::uri::percent_encode(said), local_time());
    // «копия» before a file's extension, at the end of a folder's name (#1764).
    let ext = has_ext(src);
    let mut n = 0;
    loop {
        // Room for ".trashinfo" in the record's name; the record keeps the full original path.
        let cand = suffixed(name, "копия", n, NAME_MAX - ".trashinfo".len(), ext);
        n += 1;
        let target = files.join(&cand);
        if taken(&target) {
            continue;
        }
        let mut info_name = cand;
        info_name.push(".trashinfo");
        let info_path = info.join(info_name);
        let _arriving = Arriving::new(&target);
        // Exclusive create: two jobs never share one record.
        let mut f = match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info_path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = f.write_all(record.as_bytes()) {
            let _ = fs::remove_file(&info_path);
            return Err(e);
        }
        drop(f);
        // No orphan record when the move failed; a name taken meanwhile
        // (never overwritten) gets the next one.
        match put(src, &target, p, report) {
            Ok(true) => return Ok(target),
            Ok(false) => {
                let _ = fs::remove_file(&info_path);
            }
            Err(e) => {
                let _ = fs::remove_file(&info_path);
                return Err(e);
            }
        }
    }
}

/// `trash` (which may not exist yet) is on the disk `dev`.
pub(super) fn same_disk(trash: &Path, dev: u64) -> bool {
    trash.ancestors().find_map(|a| fs::symlink_metadata(a).ok()).is_some_and(|m| m.dev() == dev)
}

/// The trash at the top of the disk `dev` holding `src` (see [`top_trash`]).
fn disk_trash(src: &Path, dev: u64, make: Make) -> Option<PathBuf> {
    let mut top = src.parent()?;
    while let Some(up) = top.parent() {
        if fs::symlink_metadata(up).map_or(true, |m| m.dev() != dev) {
            break;
        }
        top = up;
    }
    top_trash(top, make)
}

/// The trash at the disk's top `top`: `$top/.Trash/$uid` when the
/// administrator made a shared `.Trash` (a sticky folder, not a link),
/// else `$top/.Trash-$uid`. None when neither is there or can be made;
/// with [`Make::No`] a missing one is only looked at, not made.
fn top_trash(top: &Path, make: Make) -> Option<PathBuf> {
    let uid = uid();
    // One that already exists must pass the same checks as one we just made.
    let usable = |d: &Path| match make {
        Make::Yes => {
            let _ = fs::DirBuilder::new().mode(0o700).create(d);
            own_dir(d, uid)
        }
        Make::No => own_dir(d, uid) || (!taken(d) && d.parent().is_some_and(may_make_in)),
    };
    let shared = top.join(".Trash");
    if shared_trash_ok(&shared) {
        let d = shared.join(uid.to_string());
        if usable(&d) {
            return Some(d);
        }
    }
    let d = top.join(format!(".Trash-{uid}"));
    usable(&d).then_some(d)
}

/// This user may make a folder in `dir` (writes and enters it, and its
/// disk is not read-only), as `mkdir` would find.
fn may_make_in(dir: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // Safety: a valid C string; faccessat only reads it.
    unsafe { libc::faccessat(libc::AT_FDCWD, c.as_ptr(), libc::W_OK | libc::X_OK, libc::AT_EACCESS) == 0 }
}

pub(super) fn uid() -> u32 {
    // Safety: getuid has no preconditions.
    unsafe { libc::getuid() }
}

/// A trash folder at the top of a disk is used only when it is this user's
/// own real folder (not a link) that nobody else can write to. On a disk
/// everyone writes to (/tmp, a shared stick) another user could otherwise
/// lay a `.Trash-$uid` whose `files` leads into the home folder, and
/// emptying the trash would delete it.
pub(super) fn own_dir(d: &Path, uid: u32) -> bool {
    fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o022 == 0)
}

/// `$top/.Trash` shared by all users must be a sticky folder the
/// administrator made, not a link.
pub(super) fn shared_trash_ok(shared: &Path) -> bool {
    fs::symlink_metadata(shared).is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0)
}

/// File systems whose trash is not listed: those that hold none; automount
/// points (`autofs`), which looking into would mount; and network disks,
/// where a server that went away would hang the look for good (trashing on
/// them still works).
pub(super) const NO_TRASH_FS: [&str; 31] = [
    "autofs", "proc", "sysfs", "devtmpfs", "devpts", "cgroup", "cgroup2", "securityfs", "debugfs", "tracefs", "pstore", "bpf", "configfs", "fusectl", "mqueue", "hugetlbfs",
    "binfmt_misc", "efivarfs", "nsfs", "squashfs", "nfs", "nfs4", "cifs", "smb3", "smbfs", "9p", "ceph", "afs", "fuse.sshfs", "fuse.rclone", "fuse.glusterfs",
];

/// Every trash of this user: the home one, then those at the top of other
/// mounted disks (`.Trash/$uid`, `.Trash-$uid`) that exist and are safe
/// to use (see [`own_dir`]).
pub fn trash_roots() -> Vec<PathBuf> {
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    trash_roots_in(trash_dir(), &mounts, uid())
}

pub(super) fn trash_roots_in(home: Option<PathBuf>, mounts: &str, uid: u32) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = home.into_iter().collect();
    for line in mounts.lines() {
        let mut fields = line.split(' ');
        let (Some(top), Some(kind)) = (fields.nth(1), fields.next()) else { continue };
        if NO_TRASH_FS.contains(&kind) {
            continue;
        }
        let top = unescape_mount(top);
        let shared = top.join(".Trash");
        let shared = shared_trash_ok(&shared).then(|| shared.join(uid.to_string()));
        for d in [shared, Some(top.join(format!(".Trash-{uid}")))].into_iter().flatten() {
            if own_dir(&d, uid) && !roots.contains(&d) {
                roots.push(d);
            }
        }
    }
    roots
}

/// Mount points in /proc/self/mounts write spaces and the like as `\040`.
pub(super) fn unescape_mount(s: &str) -> PathBuf {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let oct = b.get(i + 1..i + 4).filter(|d| b[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
        match oct {
            Some(d) => {
                out.push((d[0] - b'0') * 64 + (d[1] - b'0') * 8 + (d[2] - b'0'));
                i += 4;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    PathBuf::from(OsString::from_vec(out))
}

/// Empty every trash of this user (see [`trash_roots`]).
pub fn empty_trash(p: &Progress) -> Report {
    let roots = trash_roots();
    if roots.is_empty() {
        return Report::fail(Path::new("Trash"), io::Error::new(io::ErrorKind::NotFound, "корзина не найдена"));
    }
    let mut report = Report::default();
    for root in roots {
        empty_trash_at(&root, p, &mut report);
        if report.cancelled {
            break;
        }
    }
    report
}

/// Empty one trash. A `.trashinfo` record goes only once its item is gone,
/// so nothing that stays behind (no access) loses the record of where it
/// came from; records of items already gone are removed too.
pub(super) fn empty_trash_at(root: &Path, p: &Progress, report: &mut Report) {
    let (files, info) = (root.join("files"), root.join("info"));
    // Never through a link: it would empty whatever folder it leads to.
    let no_link = |d: &Path| fs::symlink_metadata(d).map_or(true, |m| m.is_dir());
    if !no_link(&files) || !no_link(&info) {
        return;
    }
    if let Ok(rd) = fs::read_dir(&files) {
        for e in rd.flatten() {
            if p.cancelled() {
                report.cancelled = true;
                return;
            }
            let path = e.path();
            if arriving(&path) {
                continue;
            }
            match remove_tree_forced(&path) {
                Ok(()) => {
                    let mut record = e.file_name();
                    record.push(".trashinfo");
                    let _ = fs::remove_file(info.join(record));
                    report.did(&path, path.clone());
                }
                Err(err) => report.failed.push((path, err)),
            }
            p.item_done();
        }
    }
    let Ok(rd) = fs::read_dir(&info) else { return };
    for e in rd.flatten() {
        let name = e.file_name();
        let item = name.as_bytes().strip_suffix(b".trashinfo").map(|s| files.join(OsStr::from_bytes(s)));
        if !item.is_some_and(|i| taken(&i) || arriving(&i)) {
            let _ = fs::remove_file(e.path());
        }
    }
}

pub(super) fn local_time() -> String {
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as libc::time_t).unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // Safety: valid pointers to a time_t and an out tm struct.
    unsafe { libc::localtime_r(&secs, &mut tm) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// Where an item of a trash was deleted from and when, as its record
/// says, for «Свойства». None outside a trash or without a record.
pub(super) fn deleted_from(item: &Path) -> Option<(PathBuf, Option<SystemTime>)> {
    let root = trash_of(item)?;
    let text = fs::read_to_string(record_of(&root, item.file_name()?)).ok()?;
    let from = original_path(&text, &root)?;
    let at = text.lines().find_map(|l| l.trim().strip_prefix("DeletionDate=")).and_then(local_moment);
    Some((from, at))
}

/// A `DeletionDate` ("2026-10-25T10:00:00", local time, as `local_time`
/// writes it) as a moment.
fn local_moment(text: &str) -> Option<SystemTime> {
    let (day, time) = text.split_once('T')?;
    let num = |s: &str| s.parse::<i32>().ok();
    let d: Vec<i32> = day.split('-').map(num).collect::<Option<_>>()?;
    // Seconds may carry a fraction or a zone some writers add: the whole seconds count.
    let t: Vec<i32> = time.split(':').take(3).map(|s| num(s.get(..2).unwrap_or(s))).collect::<Option<_>>()?;
    let ([y, mo, dd], [h, mi, sec]) = (<[i32; 3]>::try_from(d).ok()?, <[i32; 3]>::try_from(t).ok()?);
    // Safety: an all-zero `tm` is valid; mktime reads and normalises it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    (tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (y - 1900, mo - 1, dd, h, mi, sec, -1);
    // Safety: a valid pointer to the tm filled above.
    let secs = unsafe { libc::mktime(&mut tm) };
    u64::try_from(secs).ok().map(|s| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::ops::tests::test_trash;
    use std::cell::RefCell;

    thread_local! {
        /// Paths under this one are on a disk without a trash, as a disk
        /// whose top the user cannot write to.
        pub(in crate::ops) static NO_TRASH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-trash-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn trashed(path: &Path) -> PathBuf {
        let r = trash(&[path.to_owned()], &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.sources, [path.to_owned()]);
        r.done[0].clone()
    }

    #[test]
    fn restored_items_go_back_where_they_were() {
        let d = tmp("restore");
        let root = test_trash();
        let file = d.join("сад/план полива.txt");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "по вторникам").unwrap();
        let item = trashed(&file);
        assert!(in_trash(&item) && !in_trash(&file));
        let record = record_of(&root, item.file_name().unwrap());
        assert!(record.exists());
        // The folder it was in is gone meanwhile.
        fs::remove_dir(d.join("сад")).unwrap();
        let r = restore(std::slice::from_ref(&item), &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!((r.done.clone(), r.sources.clone()), (vec![file.clone()], vec![item.clone()]));
        assert_eq!(fs::read_to_string(&file).unwrap(), "по вторникам");
        assert!(!record.exists() && !taken(&item));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_name_taken_since_is_never_overwritten() {
        let d = tmp("restore-taken");
        test_trash();
        let file = d.join("notes.md");
        fs::write(&file, "old").unwrap();
        let item = trashed(&file);
        fs::write(&file, "new").unwrap();
        let r = restore(&[item], &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.done, [d.join("notes копия.md")]);
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(fs::read_to_string(&r.done[0]).unwrap(), "old");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_folder_with_a_dot_keeps_its_name_whole_in_the_trash_and_back() {
        // #1764: a folder's name has no extension — «Отпуск.2024 копия», not «Отпуск копия.2024».
        let d = tmp("restore-dotted");
        test_trash();
        let folder = d.join("Отпуск.2024");
        let make = || {
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("море.jpg"), "x").unwrap();
        };
        make();
        let first = trashed(&folder);
        make();
        let second = trashed(&folder);
        assert_eq!(second.file_name().unwrap(), "Отпуск.2024 копия", "a name taken in the trash");
        make();
        let r = restore(&[first], &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.done, [d.join("Отпуск.2024 копия")], "a name taken since");
        let _ = restore(&[second], &Progress::default());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn an_item_without_a_record_stays() {
        let d = tmp("restore-norecord");
        let root = test_trash();
        let file = d.join("orphan-restore.txt");
        fs::write(&file, "x").unwrap();
        let item = trashed(&file);
        fs::remove_file(record_of(&root, item.file_name().unwrap())).unwrap();
        let r = restore(std::slice::from_ref(&item), &Progress::default());
        assert!(r.done.is_empty() && item.exists());
        assert_eq!(r.failed[0].1.to_string(), "не знаю, откуда этот файл");
        assert_eq!(restore(std::slice::from_ref(&file), &Progress::default()).failed.len(), 1, "not in a trash");
        fs::remove_file(item).unwrap();
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn records_are_read_like_other_file_managers_write_them() {
        let home = Path::new("/home/u/.local/share/Trash");
        let rec = "[Trash Info]\nPath=/home/u/%D0%BF%D0%BB%D0%B0%D0%BD%20A.txt\nDeletionDate=2026-10-25T10:00:00\n";
        assert_eq!(original_path(rec, home), Some(PathBuf::from("/home/u/план A.txt")));
        let disk = Path::new("/media/disk/.Trash-1000");
        assert_eq!(original_path("[Trash Info]\nPath=photos/a.jpg\n", disk), Some(PathBuf::from("/media/disk/photos/a.jpg")));
        let shared = Path::new("/media/disk/.Trash/1000");
        assert_eq!(original_path("[Trash Info]\nPath=a.jpg\n", shared), Some(PathBuf::from("/media/disk/a.jpg")));
        assert_eq!(original_path("[Trash Info]\nPath=a.jpg\n", home), None, "the home trash keeps full paths");
        assert_eq!(original_path("[Other]\nPath=/x\n", home), None);
        assert_eq!(original_path("[Trash Info]\nPath=/x%2\n", home), Some(PathBuf::from("/x%2")), "a stray % is kept");
        assert_eq!(original_path("[Trash Info]\nPath=/x%00y\n", home), None);
    }

    #[test]
    fn a_disks_trash_records_the_path_from_the_top_of_the_disk() {
        let original = Path::new("/media/u/STICK/photos/a b.jpg");
        for root in ["/media/u/STICK/.Trash-1000", "/media/u/STICK/.Trash/1000"] {
            assert_eq!(recorded(original, Path::new(root)), Path::new("photos/a b.jpg"), "{root}");
        }
        assert_eq!(recorded(original, Path::new("/home/u/.local/share/Trash")), original, "the home trash keeps full paths");
        assert_eq!(recorded(Path::new("/elsewhere/x"), Path::new("/media/u/STICK/.Trash-1000")), Path::new("/elsewhere/x"), "not on that disk: as it is");
        // The stick comes back under another name: the item still has a place to return to.
        let rec = format!("[Trash Info]\nPath={}\n", nova_paths::uri::percent_encode(recorded(original, Path::new("/media/u/STICK/.Trash-1000")).as_os_str().as_bytes()));
        assert_eq!(original_path(&rec, Path::new("/media/u/STICK1/.Trash-1000")), Some(PathBuf::from("/media/u/STICK1/photos/a b.jpg")));
    }

    #[test]
    fn a_disk_trash_never_sends_an_item_off_its_disk() {
        // #490 п.4: a stick's record sent «Вернуть» into ~/.config/autostart.
        let disk = Path::new("/media/disk/.Trash-1000");
        let rec = |p: &str| format!("[Trash Info]\nPath={p}\n");
        assert_eq!(original_path(&rec("/home/u/.config/autostart/x.desktop"), disk), None);
        assert_eq!(original_path(&rec("../../home/u/x"), disk), None);
        assert_eq!(original_path(&rec("photos/../../etc/x"), disk), None);
        assert_eq!(original_path(&rec("/media/disk/../other/x"), disk), None);
        assert_eq!(original_path(&rec("/media/diskette/x"), disk), None, "a path that only begins like the disk");
        assert_eq!(original_path(&rec("/media/disk/photos/a.jpg"), disk), Some(PathBuf::from("/media/disk/photos/a.jpg")), "a full path on the disk is fine");
        let shared = Path::new("/media/disk/.Trash/1000");
        assert_eq!(original_path(&rec("/etc/x"), shared), None);
        let home = Path::new("/home/u/.local/share/Trash");
        assert_eq!(original_path(&rec("/home/u/.config/a"), home), Some(PathBuf::from("/home/u/.config/a")), "the home trash is our own");
    }

    #[test]
    fn asking_for_a_disks_trash_makes_none() {
        // The «name taken» question asked has_trash, and a stick got an empty
        // `.Trash-$uid` even on «Пропустить»; «Корзина» listed it from then on.
        let top = tmp("ask");
        let own = top.join(format!(".Trash-{}", uid()));
        assert_eq!(top_trash(&top, Make::No), Some(own.clone()), "one could be made");
        assert!(!taken(&own), "a question makes nothing");
        assert_eq!(top_trash(&top, Make::Yes), Some(own.clone()));
        assert!(own_dir(&own, uid()), "trashing makes it");
        fs::remove_dir(&own).unwrap();
        if uid() != 0 {
            fs::set_permissions(&top, fs::Permissions::from_mode(0o555)).unwrap();
            assert_eq!(top_trash(&top, Make::No), None, "a top nobody may write to has none");
            fs::set_permissions(&top, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn emptying_leaves_what_is_still_arriving() {
        // #490 п.9: the record of an item still being moved in was taken for an orphan.
        let d = tmp("arriving");
        let root = d.join("Trash");
        for s in ["files", "info"] {
            fs::create_dir_all(root.join(s)).unwrap();
        }
        let item = root.join("files/big");
        fs::write(root.join("info/big.trashinfo"), "[Trash Info]\nPath=/x/big\n").unwrap();
        fs::write(root.join("info/gone.trashinfo"), "[Trash Info]\nPath=/x/gone\n").unwrap();
        let guard = Arriving::new(&item);
        let mut r = Report::default();
        empty_trash_at(&root, &Progress::default(), &mut r);
        assert!(root.join("info/big.trashinfo").exists(), "its item is on its way");
        assert!(!root.join("info/gone.trashinfo").exists(), "a real orphan goes");
        drop(guard);
        assert!(!arriving(&item));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn nothing_is_put_in_the_folders_of_a_trash() {
        let home = trash_dir().unwrap();
        assert!(within_trash(&home.join("files/папка")) && within_trash(&home.join("files/папка/вложенная")) && within_trash(&home.join("files")));
        assert!(!within_trash(&home) && !within_trash(Path::new("/home/u/files/x")));
        let uid = uid();
        assert!(within_trash(&Path::new("/media/disk").join(format!(".Trash-{uid}/files/a"))));
        assert!(within_trash(&Path::new("/media/disk/.Trash").join(uid.to_string()).join("files/a")));
        assert!(!within_trash(&Path::new("/media/disk").join(format!(".Trash-{}/files/a", uid + 1))), "another user's");
    }
}
