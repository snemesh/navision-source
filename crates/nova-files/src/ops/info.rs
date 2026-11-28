// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! "Свойства": what one item is — kind, size, permissions, owner and
//! group by name, times, where a link leads, the disk it lives on.

use super::trash::unescape_mount;
use super::*;
use std::ffi::CStr;

/// The properties of one item, as the "Свойства" window shows them.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// As in a listing: a link counts as what it leads to, a dangling one is Broken.
    pub kind: Kind,
    /// File length; 0 for folders and everything else.
    pub size: u64,
    /// Permission bits (`st_mode & 0o7777`) of the link's target, of the
    /// link itself when it dangles.
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    /// Owner and group names; the number as text when nobody has it.
    pub owner: String,
    pub group: String,
    /// The item is this user's (or the user is root): its permissions can be changed.
    pub mine: bool,
    pub modified: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    /// Birth time, where the file system keeps one.
    pub created: Option<SystemTime>,
    /// Where the link leads, when the item is a link.
    pub link: Option<PathBuf>,
    /// Mount point of the disk the item is on ("/", "/media/disk").
    pub device: Option<String>,
    /// An item of a trash: where it was deleted from, and when.
    pub deleted_from: Option<PathBuf>,
    pub deleted_at: Option<SystemTime>,
    /// Its tags (`crate::tags`).
    pub tags: Vec<String>,
}

/// Read the properties of `path`. Blocks (a stat, the user database, the
/// mount table): call it from a job thread.
pub fn info(path: &Path) -> io::Result<Info> {
    let link_meta = fs::symlink_metadata(path)?;
    let is_link = link_meta.file_type().is_symlink();
    let target = if is_link { fs::metadata(path).ok() } else { Some(link_meta.clone()) };
    let (kind, meta) = match target {
        Some(m) if m.is_dir() => (Kind::Dir, m),
        Some(m) if m.is_file() => (Kind::File, m),
        Some(m) => (Kind::Special, m),
        None => (Kind::Broken, link_meta),
    };
    // Safety: geteuid has no preconditions.
    let euid = unsafe { libc::geteuid() };
    let mountinfo = fs::read_to_string("/proc/self/mountinfo").ok();
    let (deleted_from, deleted_at) = super::trash::deleted_from(path).map_or((None, None), |(from, at)| (Some(from), at));
    Ok(Info {
        kind,
        size: if kind == Kind::File { meta.len() } else { 0 },
        mode: meta.mode() & 0o7777,
        uid: meta.uid(),
        gid: meta.gid(),
        owner: user_name(meta.uid()).unwrap_or_else(|| meta.uid().to_string()),
        group: group_name(meta.gid()).unwrap_or_else(|| meta.gid().to_string()),
        mine: euid == 0 || meta.uid() == euid,
        modified: meta.modified().ok(),
        accessed: meta.accessed().ok(),
        created: meta.created().ok(),
        link: if is_link { fs::read_link(path).ok() } else { None },
        device: mountinfo.and_then(|m| mount_of(&real(path), &m)).map(|p| p.to_string_lossy().into_owned()),
        deleted_from,
        deleted_at,
        tags: crate::tags::attr::read(path),
    })
}

/// "drwxr-xr-x", with s/S for setuid and setgid and t/T for the sticky
/// bit (lower case when the execute bit under it is set too).
pub fn mode_text(mode: u32, dir: bool) -> String {
    let mut s = String::with_capacity(10);
    s.push(if dir { 'd' } else { '-' });
    // (read, write, execute, special bit, its letter)
    for (shift, special, letter) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let bits = (mode >> shift) & 0o7;
        s.push(if bits & 0o4 != 0 { 'r' } else { '-' });
        s.push(if bits & 0o2 != 0 { 'w' } else { '-' });
        let x = bits & 0o1 != 0;
        s.push(match (mode & special != 0, x) {
            (true, true) => letter,
            (true, false) => letter.to_ascii_uppercase(),
            (false, true) => 'x',
            (false, false) => '-',
        });
    }
    s
}

/// The mount point in `mountinfo` (the text of /proc/self/mountinfo)
/// that holds `path`: the longest one it lies under.
pub(super) fn mount_of(path: &Path, mountinfo: &str) -> Option<PathBuf> {
    mountinfo
        .lines()
        .filter_map(|l| l.split(' ').nth(4).map(unescape_mount))
        .filter(|m| path.starts_with(m))
        .max_by_key(|m| m.components().count())
}

/// A buffer for the `get*_r` calls, grown while they answer ERANGE.
fn with_buffer<T>(mut call: impl FnMut(&mut [u8]) -> Result<Option<T>, i32>) -> Option<T> {
    let mut buf = vec![0u8; 1024];
    loop {
        match call(&mut buf) {
            Ok(v) => return v,
            Err(libc::ERANGE) if buf.len() < 1 << 20 => {
                let n = buf.len() * 2;
                buf.resize(n, 0);
            }
            Err(_) => return None,
        }
    }
}

/// The login name of `uid` (the user database may be on the network: blocks).
pub(super) fn user_name(uid: u32) -> Option<String> {
    with_buffer(|buf| {
        // Safety: an all-zero passwd is a valid out-parameter.
        let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
        let mut out: *mut libc::passwd = std::ptr::null_mut();
        // Safety: every pointer is valid for the call, `buf` for its length.
        let r = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr().cast(), buf.len(), &mut out) };
        if r != 0 {
            return Err(r);
        }
        // Safety: on success `pw_name` points into `buf`, NUL-terminated.
        Ok((!out.is_null() && !pw.pw_name.is_null()).then(|| unsafe { CStr::from_ptr(pw.pw_name) }.to_string_lossy().into_owned()))
    })
}

/// The name of the group `gid`.
fn group_name(gid: u32) -> Option<String> {
    with_buffer(|buf| {
        // Safety: an all-zero group is a valid out-parameter.
        let mut gr: libc::group = unsafe { std::mem::zeroed() };
        let mut out: *mut libc::group = std::ptr::null_mut();
        // Safety: every pointer is valid for the call, `buf` for its length.
        let r = unsafe { libc::getgrgid_r(gid, &mut gr, buf.as_mut_ptr().cast(), buf.len(), &mut out) };
        if r != 0 {
            return Err(r);
        }
        // Safety: on success `gr_name` points into `buf`, NUL-terminated.
        Ok((!out.is_null() && !gr.gr_name.is_null()).then(|| unsafe { CStr::from_ptr(gr.gr_name) }.to_string_lossy().into_owned()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-info-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn an_item_of_the_trash_says_where_it_came_from_and_when() {
        let trash = crate::ops::tests::test_trash();
        let d = tmp("trashed");
        let f = d.join("старый отчёт.txt");
        fs::write(&f, "x").unwrap();
        assert_eq!(info(&f).unwrap().deleted_from, None, "not in a trash");
        let r = crate::ops::trash(std::slice::from_ref(&f), &Progress::default());
        let item = r.done[0].clone();
        assert!(item.starts_with(&trash), "{item:?}");
        let i = info(&item).unwrap();
        assert_eq!(i.deleted_from.as_deref(), Some(f.as_path()));
        let ago = SystemTime::now().duration_since(i.deleted_at.expect("the record's date")).unwrap_or_default();
        assert!(ago.as_secs() < 120, "deleted just now: {ago:?} ago");
        fs::remove_file(&item).unwrap();
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn files_folders_and_links() {
        let d = tmp("kinds");
        let f = d.join("отчёт.txt");
        fs::write(&f, "hello").unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o640)).unwrap();
        let i = info(&f).unwrap();
        assert_eq!((i.kind, i.size, i.mode, i.link.clone()), (Kind::File, 5, 0o640, None));
        assert!(i.mine && i.modified.is_some() && i.accessed.is_some());
        assert!(!i.owner.is_empty() && !i.group.is_empty());
        assert_eq!(i.uid, fs::metadata(&f).unwrap().uid());
        assert!(i.device.as_deref().is_some_and(|m| m.starts_with('/')), "{:?}", i.device);

        let dir = info(&d).unwrap();
        assert_eq!((dir.kind, dir.size), (Kind::Dir, 0));

        std::os::unix::fs::symlink(&f, d.join("link")).unwrap();
        let l = info(&d.join("link")).unwrap();
        assert_eq!((l.kind, l.size, l.mode), (Kind::File, 5, 0o640), "a link shows its target");
        assert_eq!(l.link.as_deref(), Some(f.as_path()));

        std::os::unix::fs::symlink(d.join("nowhere"), d.join("broken")).unwrap();
        let b = info(&d.join("broken")).unwrap();
        assert_eq!((b.kind, b.mode), (Kind::Broken, 0o777), "a dangling link shows itself");
        assert_eq!(b.link.as_deref(), Some(d.join("nowhere").as_path()));
        assert!(info(&d.join("missing")).is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn unknown_owners_show_their_number() {
        assert_eq!(user_name(0).as_deref(), Some("root"));
        assert_eq!(user_name(3_999_999_999), None);
        assert_eq!(group_name(3_999_999_999), None);
    }

    #[test]
    fn mode_text_like_ls() {
        assert_eq!(mode_text(0o755, true), "drwxr-xr-x");
        assert_eq!(mode_text(0o644, false), "-rw-r--r--");
        assert_eq!(mode_text(0o4755, false), "-rwsr-xr-x");
        assert_eq!(mode_text(0o2644, false), "-rw-r-Sr--");
        assert_eq!(mode_text(0o1777, true), "drwxrwxrwt");
        assert_eq!(mode_text(0o1770, true), "drwxrwx--T");
        assert_eq!(mode_text(0o4000, false), "---S------");
    }

    #[test]
    fn the_longest_mount_point_wins() {
        let mi = "22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
                  30 22 8:17 / /media/disk rw - ext4 /dev/sdb1 rw\n\
                  31 22 8:33 / /media/disk\\040two rw - vfat /dev/sdc1 rw\n\
                  32 22 8:49 / /media/di rw - vfat /dev/sdd1 rw\n";
        assert_eq!(mount_of(Path::new("/media/disk/a/b"), mi), Some(PathBuf::from("/media/disk")));
        assert_eq!(mount_of(Path::new("/media/disk two/x"), mi), Some(PathBuf::from("/media/disk two")));
        assert_eq!(mount_of(Path::new("/media/dish"), mi), Some(PathBuf::from("/")), "whole parts only");
        assert_eq!(mount_of(Path::new("/home"), ""), None);
    }
}
