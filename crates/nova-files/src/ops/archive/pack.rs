// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Walking the chosen items into a zip: folders with all inside them,
//! links as links, each top item under its own name. What may not be read
//! is named in the report and left out, as a copy does; pipes and devices
//! are skipped.

use super::super::*;
use super::zip::{Head, ZipWriter};
use std::io::Seek;

/// Add `paths` to `zip`, each under its own name (a name met twice gets
/// " копия"). `skip` is the zip being written (device, inode), should it
/// lie inside one of the folders. Errors returned stop the whole archive
/// (cancel, a full disk); unreadable items only go to the report.
pub(super) fn pack<W: Write + Seek>(paths: &[PathBuf], zip: &mut ZipWriter<W>, skip: (u64, u64), p: &Progress, report: &mut Report) -> io::Result<()> {
    let mut used = HashSet::new();
    for path in paths {
        p.check()?;
        let Some(name) = path.file_name() else {
            report.failed.push((path.clone(), invalid("нет имени")));
            continue;
        };
        let mut n = 0;
        let top = loop {
            let cand = suffixed(name, "копия", n, NAME_MAX, true); // an archive is a file
            n += 1;
            if used.insert(cand.clone()) {
                break cand;
            }
        };
        let mut walk = Walk { zip: &mut *zip, skip, p, report: &mut *report };
        walk.add(path, top.into_vec())?;
        p.item_done();
    }
    Ok(())
}

fn head<'n>(name: &'n [u8], meta: &fs::Metadata) -> Head<'n> {
    Head { name, mode: meta.mode(), mtime: meta.modified().ok() }
}

struct Walk<'a, W: Write + Seek> {
    zip: &'a mut ZipWriter<W>,
    skip: (u64, u64),
    p: &'a Progress,
    report: &'a mut Report,
}

impl<W: Write + Seek> Walk<'_, W> {
    /// Add `path` as the entry `name` (and, for a folder, what is inside).
    fn add(&mut self, path: &Path, name: Vec<u8>) -> io::Result<()> {
        self.p.check()?;
        let meta = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) => return self.unread(path, e),
        };
        if (meta.dev(), meta.ino()) == self.skip {
            return Ok(());
        }
        let ft = meta.file_type();
        if ft.is_symlink() {
            let target = match fs::read_link(path) {
                Ok(t) => t,
                Err(e) => return self.unread(path, e),
            };
            self.zip.link(head(&name, &meta), target.as_os_str().as_bytes())
        } else if ft.is_dir() {
            let mut children: Vec<OsString> = match fs::read_dir(path) {
                Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.file_name())).collect(),
                Err(e) => return self.unread(path, e),
            };
            children.sort();
            let mut dir_name = name;
            dir_name.push(b'/');
            self.zip.dir(head(&dir_name, &meta))?;
            for child in children {
                let mut child_name = dir_name.clone();
                child_name.extend_from_slice(child.as_bytes());
                self.add(&path.join(&child), child_name)?;
            }
            Ok(())
        } else if ft.is_file() {
            // Never blocks, never through a link: a pipe or link put at this
            // name since it was looked at is refused, not opened.
            let opened = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW).open(path);
            let mut f = match opened.and_then(|f| if f.metadata()?.is_file() { Ok(f) } else { Err(invalid("не обычный файл")) }) {
                Ok(f) => f,
                Err(e) => return self.unread(path, e),
            };
            self.zip.file(head(&name, &meta), &mut f, meta.len(), self.p)
        } else {
            // Pipe, socket or device: reading one blocks or never ends.
            self.report.skipped += 1;
            Ok(())
        }
    }

    /// `path` could not be read: named in the report, left out of the zip.
    fn unread(&mut self, path: &Path, e: io::Error) -> io::Result<()> {
        self.report.failed.push((path.to_owned(), e));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn folders_links_and_files_go_in_pipes_and_twins_do_not() {
        let d = std::env::temp_dir().join(format!("nova-files-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("a/дело/пусто")).unwrap();
        fs::create_dir_all(d.join("b/дело")).unwrap();
        fs::write(d.join("a/дело/f.txt"), "f").unwrap();
        std::os::unix::fs::symlink("f.txt", d.join("a/дело/l")).unwrap();
        let c = std::ffi::CString::new(d.join("a/дело/pipe").as_os_str().as_bytes()).unwrap();
        // Safety: valid C string.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut report = Report::default();
        pack(&[d.join("a/дело"), d.join("b/дело"), d.join("missing")], &mut zip, (0, 0), &Progress::default(), &mut report).unwrap();
        // дело/, дело/f.txt, дело/l, дело/пусто/, and the second one as "дело копия/".
        assert_eq!(zip.len(), 5);
        assert_eq!(report.skipped, 1, "the pipe");
        assert_eq!(report.failed.len(), 1, "the missing item is named");
        fs::remove_dir_all(d).unwrap();
    }
}
