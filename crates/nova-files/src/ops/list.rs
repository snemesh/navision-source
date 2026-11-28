// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading folders: listings in natural order, folder sizes, free space,
//! the head of a text file, recent files, the user's folders.

use super::*;
use crate::listing::Listing;

/// Folder contents, folders first, then names in natural order ("file2" < "file10").
pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    listing(dir).map(Listing::into_entries)
}

/// [`fn@list`] for a pane: the items keep their folded names.
pub fn listing(dir: &Path) -> io::Result<Listing> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir)? {
        match e.ok().and_then(|e| Entry::from_dir_entry(&e)) {
            Some(entry) => out.push(entry),
            None => tracing::debug!(dir = %dir.display(), "unreadable item skipped"),
        }
    }
    Ok(Listing::sorted(out))
}

pub use crate::name::natural_cmp;

/// The lengths of the files under a folder, on its own disk, hard links once ([`nova_paths::size::dir_size`]).
pub use nova_paths::size::dir_size;

/// How big the file system holding a folder is, and how much of it is
/// free to its user, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

impl Space {
    /// The share in use, 0 to 1.
    pub fn used(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (1.0 - self.free as f64 / self.total as f64).clamp(0.0, 1.0) as f32
    }
}

/// Free and total bytes of the file system holding `path`.
pub fn disk_space(path: &Path) -> Option<Space> {
    use std::ffi::CString;
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // Safety: `c` is a valid C string and `st` a properly sized out-parameter.
    (unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0).then(|| Space { free: st.f_bavail as u64 * st.f_frsize as u64, total: st.f_blocks as u64 * st.f_frsize as u64 })
}

/// Free bytes on the file system holding `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    disk_space(path).map(|s| s.free)
}

/// First lines of a small text file (None for binary files, folders, pipes
/// and devices). Opened non-blocking: a pipe would otherwise wait forever
/// for a writer.
pub fn text_head(path: &Path, lines: usize) -> Option<Vec<String>> {
    use std::io::Read;
    let mut f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut buf = vec![0u8; 16 * 1024];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    if buf.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(&buf);
    if text.chars().filter(|c| *c == '\u{FFFD}').count() > 4 {
        return None;
    }
    Some(text.lines().take(lines).map(|l| l.replace('\t', "    ")).collect())
}

/// Files under `home` changed since `since` (no hidden ones, no build
/// folders), newest first. At most `budget` items are looked at.
pub fn recent(home: &Path, since: SystemTime, budget: usize, alive: &dyn Fn() -> bool) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut stack = vec![(home.to_owned(), 0u32)];
    let mut budget = budget;
    'walk: while let Some((dir, depth)) = stack.pop() {
        if !alive() {
            break;
        }
        let Ok(items) = list(&dir) else { continue };
        for e in items {
            if budget == 0 {
                break 'walk;
            }
            budget -= 1;
            if e.hidden || e.name == "target" || e.name == "node_modules" {
                continue;
            }
            if e.is_dir() {
                if depth < 4 && !e.symlink {
                    stack.push((e.path.clone(), depth + 1));
                }
            } else if e.kind == Kind::File && e.modified.is_some_and(|m| m >= since) {
                out.push(e);
            }
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.modified));
    out.truncate(200);
    out
}

