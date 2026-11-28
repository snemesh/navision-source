// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which version of a file the editor holds: the file's device, inode,
//! size and modification time as they were when it was read or saved. A
//! file with another stamp was changed by someone else — an agent, `git
//! checkout`, another editor — or replaced (a save by rename makes a new
//! inode even when the time and size stay).

use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    dev: u64,
    ino: u64,
    size: u64,
    /// Seconds and nanoseconds.
    mtime: (i64, i64),
}

impl Stamp {
    /// Both are of the same file (whatever its version).
    pub fn same_file(self, other: Self) -> bool {
        (self.dev, self.ino) == (other.dev, other.ino)
    }

    pub fn of(m: &Metadata) -> Self {
        Self { dev: m.dev(), ino: m.ino(), size: m.size(), mtime: (m.mtime(), m.mtime_nsec()) }
    }

    /// The stamp of the file at `path` (a link followed); None when there
    /// is no file there.
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        match fs::metadata(path) {
            Ok(m) => Ok(Some(Self::of(&m))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// What a save expects to find where it writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// The version the editor read or last saved.
    Same(Stamp),
    /// No file: the document was new.
    Absent,
    /// Anything: the user chose to write over it.
    Any,
}

impl Expect {
    /// Whether what is at `path` now is what was expected.
    pub fn holds(self, now: Option<Stamp>) -> bool {
        match self {
            Expect::Same(s) => now == Some(s),
            Expect::Absent => now.is_none(),
            Expect::Any => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_a_replacement_and_a_deletion_change_the_stamp() {
        let d = std::env::temp_dir().join(format!("nova-editor-stamp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let f = d.join("a.txt");
        assert_eq!(Stamp::read(&f).unwrap(), None);
        assert!(Expect::Absent.holds(None) && Expect::Any.holds(None));
        fs::write(&f, "one").unwrap();
        let first = Stamp::read(&f).unwrap().unwrap();
        assert!(Expect::Same(first).holds(Some(first)) && !Expect::Absent.holds(Some(first)));
        assert_eq!(Stamp::read(&f).unwrap(), Some(first), "nothing changed: the same");
        fs::write(&f, "one more").unwrap();
        let grown = Stamp::read(&f).unwrap().unwrap();
        assert_ne!(grown, first, "written");
        // Replaced by rename with the same size and time: a new inode.
        let tmp = d.join("b.txt");
        fs::write(&tmp, "one more").unwrap();
        let t = fs::metadata(&f).unwrap().modified().unwrap();
        fs::File::options().write(true).open(&tmp).unwrap().set_modified(t).unwrap();
        fs::rename(&tmp, &f).unwrap();
        assert_ne!(Stamp::read(&f).unwrap().unwrap(), grown, "replaced");
        assert!(first.same_file(grown) && !grown.same_file(Stamp::read(&f).unwrap().unwrap()));
        fs::remove_file(&f).unwrap();
        assert!(!Expect::Same(grown).holds(Stamp::read(&f).unwrap()), "deleted");
        fs::remove_dir_all(d).unwrap();
    }
}
