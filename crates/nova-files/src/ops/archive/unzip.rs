// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The zip format, reading side: the central directory (ZIP64 too) and
//! its entries written out under one folder and never outside it. A name
//! that is absolute or has ".." refuses the whole archive before anything
//! is written; links are made last, only when they lead inside and never
//! through a link made before them; setuid and setgid never come along; a checksum that does not match
//! fails the archive.

use super::super::*;
use super::zip::{CENTRAL_SIG, DEFLATED, END64_SIG, END_SIG, FLAG_UTF8, LOCAL_SIG, LOCATOR64_SIG, STORED, TIME_EXTRA, ZIP64_EXTRA};
use flate2::{read::DeflateDecoder, Crc};
use std::io::{BufReader, Read, Seek, SeekFrom};

/// Largest central directory read into memory.
const MAX_DIRECTORY: u64 = 256 << 20;
/// Longest link target taken.
const MAX_LINK: u64 = 4096;
/// Info-ZIP's extra field with the UTF-8 name of an entry.
const UNICODE_PATH_EXTRA: u16 = 0x7075;
const U32_MAX: u64 = 0xFFFF_FFFF;

/// One entry of the central directory.
#[derive(Debug)]
pub(super) struct ZipEntry {
    /// The name as bytes for the file system (UTF-8 when it could be told).
    pub(super) name: Vec<u8>,
    made_by: u16,
    flags: u16,
    method: u16,
    dos: (u16, u16),
    mtime: Option<i32>,
    crc: u32,
    csize: u64,
    size: u64,
    offset: u64,
    ext: u32,
}

#[derive(Debug, PartialEq)]
enum What {
    Dir,
    File,
    Link,
}

impl ZipEntry {
    /// The Unix mode, when the archive was made on Unix and keeps one.
    fn unix_mode(&self) -> Option<u32> {
        let host = self.made_by >> 8;
        let mode = self.ext >> 16;
        (matches!(host, 3 | 19) && mode != 0).then_some(mode)
    }

    fn what(&self) -> What {
        if self.name.ends_with(b"/") {
            return What::Dir;
        }
        match self.unix_mode().map(|m| m & libc::S_IFMT) {
            Some(libc::S_IFLNK) => What::Link,
            Some(libc::S_IFDIR) => What::Dir,
            Some(_) => What::File,
            None if self.ext & 0x10 != 0 => What::Dir,
            None => What::File,
        }
    }

    /// Modification time: the Unix one if kept, else the MS-DOS local time.
    fn time(&self) -> Option<SystemTime> {
        if let Some(t) = self.mtime {
            let secs = std::time::Duration::from_secs(u64::try_from(t).ok()?);
            return SystemTime::UNIX_EPOCH.checked_add(secs);
        }
        let (time, date) = (i32::from(self.dos.0), i32::from(self.dos.1));
        // Safety: an all-zero tm is a valid in-parameter once filled in.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        (tm.tm_year, tm.tm_mon, tm.tm_mday) = ((date >> 9) + 80, ((date >> 5) & 0xF) - 1, date & 0x1F);
        (tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (time >> 11, (time >> 5) & 0x3F, (time & 0x1F) * 2, -1);
        // Safety: `tm` is a valid tm struct.
        let secs = unsafe { libc::mktime(&mut tm) };
        SystemTime::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(u64::try_from(secs).ok()?))
    }

    /// The path under the extraction folder; None for a name that is
    /// nothing ("./"). Absolute names and ".." are refused.
    fn safe_path(&self) -> io::Result<Option<PathBuf>> {
        let mut name = self.name.clone();
        // Archives made on Windows may separate with "\".
        if matches!(self.made_by >> 8, 0 | 11 | 14) {
            name.iter_mut().filter(|b| **b == b'\\').for_each(|b| *b = b'/');
        }
        let refuse = || io::Error::new(io::ErrorKind::InvalidData, format!("в архиве небезопасный путь: «{}»", String::from_utf8_lossy(&self.name)));
        if name.first() == Some(&b'/') {
            return Err(refuse());
        }
        let mut out = PathBuf::new();
        for part in name.split(|&b| b == b'/') {
            match part {
                b"" | b"." => {}
                b".." => return Err(refuse()),
                _ if part.contains(&0) => return Err(refuse()),
                _ => out.push(OsStr::from_bytes(part)),
            }
        }
        Ok((!out.as_os_str().is_empty()).then_some(out))
    }
}

pub(super) fn corrupt() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "архив повреждён")
}

/// Reads little-endian fields; running out is a damaged archive.
struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(corrupt());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u16(&mut self) -> io::Result<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> io::Result<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from(self.u32()?) | (u64::from(self.u32()?) << 32))
    }
}

fn read_at<R: Read + Seek>(r: &mut R, at: u64, n: usize) -> io::Result<Vec<u8>> {
    r.seek(SeekFrom::Start(at))?;
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf).map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof { corrupt() } else { e })?;
    Ok(buf)
}

/// The entries of the zip `r` (`len` bytes long), from its central directory.
pub(super) fn directory<R: Read + Seek>(r: &mut R, len: u64) -> io::Result<Vec<ZipEntry>> {
    let not_zip = || io::Error::new(io::ErrorKind::InvalidData, "это не zip-архив");
    let tail_len = len.min(22 + 0xFFFF);
    let tail = read_at(r, len - tail_len, tail_len as usize)?;
    let end = (0..tail.len().saturating_sub(21)).rev().find(|&i| tail[i..i + 4] == END_SIG.to_le_bytes()).ok_or_else(not_zip)?;
    let end_at = len - tail_len + end as u64;
    let mut c = Cur(&tail[end + 10..]);
    let (mut count, mut size, mut start) = (u64::from(c.u16()?), u64::from(c.u32()?), u64::from(c.u32()?));
    if end_at >= 20 {
        let loc = read_at(r, end_at - 20, 20)?;
        let mut l = Cur(&loc);
        if l.u32()? == LOCATOR64_SIG {
            l.u32()?;
            let rec = read_at(r, l.u64()?, 56)?;
            let mut z = Cur(&rec);
            if z.u32()? != END64_SIG {
                return Err(corrupt());
            }
            z.take(28)?;
            (count, size, start) = (z.u64()?, z.u64()?, z.u64()?);
        }
    }
    if size > MAX_DIRECTORY || start.checked_add(size).is_none_or(|e| e > len) {
        return Err(corrupt());
    }
    let dir = read_at(r, start, size as usize)?;
    let mut c = Cur(&dir);
    let mut out = Vec::new();
    while c.0.len() >= 4 && c.0[..4] == CENTRAL_SIG.to_le_bytes() {
        out.push(central(&mut c)?);
    }
    if out.is_empty() && count > 0 {
        return Err(corrupt());
    }
    Ok(out)
}

/// One central directory record.
fn central(c: &mut Cur) -> io::Result<ZipEntry> {
    c.u32()?;
    let (made_by, _needed, flags, method, time, date) = (c.u16()?, c.u16()?, c.u16()?, c.u16()?, c.u16()?, c.u16()?);
    let (crc, csize, size) = (c.u32()?, u64::from(c.u32()?), u64::from(c.u32()?));
    let (name_len, extra_len, comment_len) = (c.u16()? as usize, c.u16()? as usize, c.u16()? as usize);
    let (_disk, _internal, ext, offset) = (c.u16()?, c.u16()?, c.u32()?, u64::from(c.u32()?));
    let raw_name = c.take(name_len)?;
    let mut extra = Cur(c.take(extra_len)?);
    c.take(comment_len)?;
    let mut e = ZipEntry { name: Vec::new(), made_by, flags, method, dos: (time, date), mtime: None, crc, csize, size, offset, ext };
    let mut unicode = None;
    while extra.0.len() >= 4 {
        let (id, n) = (extra.u16()?, extra.u16()? as usize);
        let Ok(data) = extra.take(n) else { break };
        let mut d = Cur(data);
        match id {
            ZIP64_EXTRA => {
                // Only the fields whose classic value is all ones, in this order.
                if size == U32_MAX {
                    e.size = d.u64()?;
                }
                if csize == U32_MAX {
                    e.csize = d.u64()?;
                }
                if offset == U32_MAX {
                    e.offset = d.u64()?;
                }
            }
            TIME_EXTRA if data.len() >= 5 && data[0] & 1 != 0 => e.mtime = Some(i32::from_le_bytes([data[1], data[2], data[3], data[4]])),
            UNICODE_PATH_EXTRA if data.len() > 5 && data[0] == 1 => unicode = std::str::from_utf8(&data[5..]).ok().map(str::as_bytes),
            _ => {}
        }
    }
    e.name = if flags & FLAG_UTF8 != 0 || std::str::from_utf8(raw_name).is_ok() {
        raw_name.to_vec()
    } else if let Some(u) = unicode {
        u.to_vec()
    } else {
        // No UTF-8: most likely an archive from a Russian Windows.
        cp866(raw_name)
    };
    Ok(e)
}

/// Text in DOS code page 866 (Cyrillic) as UTF-8.
fn cp866(b: &[u8]) -> Vec<u8> {
    let ch = |base: u32, off: u8| char::from_u32(base + u32::from(off)).unwrap_or('_');
    b.iter()
        .map(|&c| match c {
            0..=0x7F => c as char,
            0x80..=0xAF => ch(0x410, c - 0x80),
            0xE0..=0xEF => ch(0x440, c - 0xE0),
            0xF0 => 'Ё',
            0xF1 => 'ё',
            0xFC => '№',
            0xFF => '\u{a0}',
            _ => '_',
        })
        .collect::<String>()
        .into_bytes()
}

/// Write out the data of `e` into `out`, checking its length and checksum.
pub(super) fn read_entry<R: Read + Seek>(r: &mut R, len: u64, e: &ZipEntry, out: &mut dyn Write, p: &Progress) -> io::Result<()> {
    let head = read_at(r, e.offset, 30)?;
    let mut h = Cur(&head);
    if h.u32()? != LOCAL_SIG {
        return Err(corrupt());
    }
    let (name_len, extra_len) = (u64::from(u16::from_le_bytes([head[26], head[27]])), u64::from(u16::from_le_bytes([head[28], head[29]])));
    let data = e.offset + 30 + name_len + extra_len;
    if data.checked_add(e.csize).is_none_or(|end| end > len) {
        return Err(corrupt());
    }
    r.seek(SeekFrom::Start(data))?;
    let raw = Read::take(&mut *r, e.csize);
    let src: Box<dyn Read + '_> = match e.method {
        STORED => Box::new(raw),
        DEFLATED => Box::new(DeflateDecoder::new(raw)),
        _ => return Err(io::Error::new(io::ErrorKind::Unsupported, "в архиве незнакомый способ сжатия")),
    };
    // One byte more than it says: an entry that is longer is damaged (or a bomb).
    let mut src = src.take(e.size.saturating_add(1));
    let mut crc = Crc::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; 256 << 10];
    loop {
        p.check()?;
        let n = match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::InvalidInput || err.kind() == io::ErrorKind::InvalidData => return Err(corrupt()),
            Err(err) => return Err(err),
        };
        total += n as u64;
        if total > e.size {
            return Err(corrupt());
        }
        crc.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        p.add_bytes(n as u64);
    }
    if total != e.size || crc.sum() != e.crc {
        return Err(corrupt());
    }
    Ok(())
}

/// A link at `rel` (under the extraction folder) to `target` stays inside
/// it, judged by the names alone. (Links leading through other links are
/// checked again once all are made, see `prune`.)
fn leads_inside(rel: &Path, target: &[u8]) -> bool {
    if target.is_empty() || target.first() == Some(&b'/') || target.contains(&0) {
        return false;
    }
    let mut depth = rel.components().count() as i64 - 1;
    for part in target.split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => depth += 1,
        }
    }
    true
}

/// The folders above `rel` under `root` hold no link. Each name and each
/// target may lead inside on its own, yet links made one after another
/// do not («e» → «.», then «up» → «e/../..»): an entry under «up/» would
/// be made outside `root`. What is not there yet `create_dir_all` makes as
/// a real folder.
fn through_no_link(root: &Path, rel: &Path) -> bool {
    let mut at = root.to_owned();
    for part in rel.parent().into_iter().flat_map(Path::components) {
        at.push(part);
        match fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return false,
            Ok(_) => {}
            Err(_) => return true,
        }
    }
    true
}

/// Extract the zip `archive` into the folder `root`.
pub(super) fn unzip(archive: &Path, root: &Path, p: &Progress, report: &mut Report) -> io::Result<()> {
    let file = fs::File::open(archive)?;
    let len = file.metadata()?.len();
    let mut r = BufReader::with_capacity(256 << 10, file);
    // Every name is checked before anything is written.
    let mut plan = Vec::new();
    for e in directory(&mut r, len)? {
        if e.flags & 1 != 0 {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "архив зашифрован — такие пока не открываются"));
        }
        if let Some(rel) = e.safe_path()? {
            plan.push((e, rel));
        }
    }
    // Progress is the bytes written out, of all the entries hold.
    let bytes = plan.iter().filter(|(e, _)| e.what() != What::Dir).fold(0u64, |sum, (e, _)| sum.saturating_add(e.size));
    p.set_total(Total { bytes, items: plan.len() as u64 });
    let mut links = Vec::new();
    let mut dirs = Vec::new();
    for (e, rel) in &plan {
        p.check()?;
        let at = root.join(rel);
        match e.what() {
            What::Dir => {
                fs::create_dir_all(&at)?;
                if let Some(m) = e.unix_mode() {
                    dirs.push((at, m));
                }
            }
            What::Link => links.push((e, rel)),
            What::File => {
                if let Some(parent) = at.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mode = e.unix_mode().map(|m| m & 0o777);
                let mut out = match fs::OpenOptions::new().write(true).create_new(true).mode(mode.unwrap_or(0o666)).open(&at) {
                    Ok(f) => f,
                    // The same name twice in the archive: the first one stays.
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                        report.skipped += 1;
                        continue;
                    }
                    Err(err) => return Err(err),
                };
                read_entry(&mut r, len, e, &mut out, p)?;
                if let Some(m) = mode {
                    out.set_permissions(fs::Permissions::from_mode(m))?;
                }
                if let Some(t) = e.time() {
                    let _ = out.set_modified(t);
                }
            }
        }
    }
    for (e, rel) in links {
        p.check()?;
        let mut target = Vec::new();
        if e.size > MAX_LINK {
            report.skipped += 1;
            continue;
        }
        read_entry(&mut r, len, e, &mut target, p)?;
        // Files and folders came first, before any link: only links may pass through one.
        if !leads_inside(rel, &target) || !through_no_link(root, rel) {
            report.skipped += 1;
            continue;
        }
        let at = root.join(rel);
        if let Some(parent) = at.parent() {
            fs::create_dir_all(parent)?;
        }
        match std::os::unix::fs::symlink(OsStr::from_bytes(&target), &at) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => report.skipped += 1,
            Err(err) => return Err(err),
        }
    }
    // Folders' modes last, deepest first: a read-only folder still took in
    // its contents. Never setuid or setgid.
    dirs.sort_by_key(|(d, _)| std::cmp::Reverse(d.components().count()));
    for (d, m) in dirs {
        let _ = fs::set_permissions(&d, fs::Permissions::from_mode(m & 0o1777));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::zip::{Head, ZipWriter};
    use super::*;
    use std::io::Cursor;

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            z.file(Head { name: name.as_bytes(), mode: libc::S_IFREG | 0o644, mtime: None }, &mut &data[..], data.len() as u64, &Progress::default()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-unzip-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_directory_is_read_back() {
        let b = zip_of(&[("a.txt", b"hello"), ("пусто", b"")]);
        let entries = directory(&mut Cursor::new(&b), b.len() as u64).unwrap();
        let names: Vec<_> = entries.iter().map(|e| String::from_utf8(e.name.clone()).unwrap()).collect();
        assert_eq!(names, ["a.txt", "пусто"]);
        assert_eq!((entries[0].size, entries[0].what(), entries[0].unix_mode()), (5, What::File, Some(libc::S_IFREG | 0o644)));
        let mut out = Vec::new();
        read_entry(&mut Cursor::new(&b), b.len() as u64, &entries[0], &mut out, &Progress::default()).unwrap();
        assert_eq!(out, b"hello");
        assert!(directory(&mut Cursor::new(b"not a zip at all, not even close"), 32).is_err());
    }

    #[test]
    fn a_name_leading_out_refuses_the_archive() {
        let d = tmp("slip");
        for bad in ["../x", "a/../../x", "/etc/x"] {
            let zip = d.join("bad.zip");
            fs::write(&zip, zip_of(&[("ok.txt", b"ok"), (bad, b"evil")])).unwrap();
            let root = d.join("out");
            fs::create_dir_all(&root).unwrap();
            let err = unzip(&zip, &root, &Progress::default(), &mut Report::default()).unwrap_err();
            assert!(err.to_string().contains("небезопасный путь"), "{bad}: {err}");
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0, "nothing was written");
            assert!(!d.join("x").exists());
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_damaged_entry_fails() {
        let d = tmp("crc");
        let mut b = zip_of(&[("a.txt", b"hello hello hello hello")]);
        // Flip one byte of the deflated data: the checksum no longer matches.
        b[30 + 5 + 2] ^= 0x55;
        let zip = d.join("damaged.zip");
        fs::write(&zip, b).unwrap();
        assert!(unzip(&zip, &d, &Progress::default(), &mut Report::default()).is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn links_must_stay_inside() {
        assert!(leads_inside(Path::new("a/l"), b"b.txt"));
        assert!(leads_inside(Path::new("a/l"), b"../c/d"));
        assert!(!leads_inside(Path::new("a/l"), b"../../c"));
        assert!(!leads_inside(Path::new("l"), b"/etc/passwd"));
        assert!(!leads_inside(Path::new("l"), b""));
    }

    #[test]
    fn windows_names_in_cp866() {
        assert_eq!(String::from_utf8(cp866(b"\x8f\xe0\xa8\xa2\xa5\xe2.txt")).unwrap(), "Привет.txt");
        assert_eq!(String::from_utf8(cp866(b"\xf0\xf1")).unwrap(), "Ёё");
    }
}
