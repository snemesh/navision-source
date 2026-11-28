// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The zip format, writing side: a local header and data per entry, then
//! the central directory and its end record. Names are flagged UTF-8,
//! Unix modes go in the external attributes, links are stored as their
//! target, file data is deflated. ZIP64 records are written once an entry,
//! an offset or the number of entries outgrows the classic fields.

use super::super::*;
use flate2::{write::DeflateEncoder, Compression, Crc};
use std::io::{Read, Seek, SeekFrom};

pub(super) const LOCAL_SIG: u32 = 0x0403_4b50;
pub(super) const CENTRAL_SIG: u32 = 0x0201_4b50;
pub(super) const END_SIG: u32 = 0x0605_4b50;
pub(super) const END64_SIG: u32 = 0x0606_4b50;
pub(super) const LOCATOR64_SIG: u32 = 0x0706_4b50;
/// Extra field ids: ZIP64 sizes and offset, Unix time ("UT").
pub(super) const ZIP64_EXTRA: u16 = 0x0001;
pub(super) const TIME_EXTRA: u16 = 0x5455;
pub(super) const FLAG_UTF8: u16 = 1 << 11;
pub(super) const STORED: u16 = 0;
pub(super) const DEFLATED: u16 = 8;
/// Version made by: Unix (3), spec 6.3.
const MADE_BY: u16 = (3 << 8) | 63;
/// Files this long or longer get ZIP64 sizes in their local header: their
/// deflated size, a little over the length at worst, must still fit.
const BIG_FILE: u64 = 0xF000_0000;
const U32_MAX: u64 = 0xFFFF_FFFF;

/// Little-endian fields of a record.
#[derive(Default)]
pub(super) struct Rec(pub Vec<u8>);

impl Rec {
    pub(super) fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub(super) fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub(super) fn u64(&mut self, v: u64) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub(super) fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.0.extend_from_slice(v);
        self
    }
}

/// What the central directory says of one entry.
struct Central {
    name: Vec<u8>,
    flags: u16,
    method: u16,
    dos: (u16, u16),
    mtime: Option<i32>,
    crc: u32,
    csize: u64,
    size: u64,
    offset: u64,
    /// `st_mode`, type bits included.
    mode: u32,
}

/// A zip being written into `out`, which is at offset 0.
pub(super) struct ZipWriter<W: Write + Seek> {
    out: W,
    pos: u64,
    entries: Vec<Central>,
}

/// Fields shared by the three kinds of entries.
pub(super) struct Head<'a> {
    pub name: &'a [u8],
    pub mode: u32,
    pub mtime: Option<SystemTime>,
}

impl<W: Write + Seek> ZipWriter<W> {
    pub(super) fn new(out: W) -> Self {
        Self { out, pos: 0, entries: Vec::new() }
    }

    /// Entries written so far.
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// A folder: `name` ends with "/".
    pub(super) fn dir(&mut self, head: Head) -> io::Result<()> {
        let c = self.local(&head, STORED, false)?;
        self.entries.push(c);
        Ok(())
    }

    /// A link, stored as its target.
    pub(super) fn link(&mut self, head: Head, target: &[u8]) -> io::Result<()> {
        let mut c = self.local(&head, STORED, false)?;
        self.write(target)?;
        let mut crc = Crc::new();
        crc.update(target);
        (c.crc, c.csize, c.size) = (crc.sum(), target.len() as u64, target.len() as u64);
        self.patch(&c, false)?;
        self.entries.push(c);
        Ok(())
    }

    /// A file of `len` bytes read from `src` (at most that many: a file
    /// growing meanwhile is cut where it was when looked at), deflated.
    pub(super) fn file(&mut self, head: Head, src: &mut dyn Read, len: u64, p: &Progress) -> io::Result<()> {
        let big = len >= BIG_FILE;
        if len == 0 {
            // No data at all: stored, and no encoder to write its end block.
            let c = self.local(&head, STORED, false)?;
            self.entries.push(c);
            return Ok(());
        }
        let mut c = self.local(&head, DEFLATED, big)?;
        let mut crc = Crc::new();
        let mut size = 0u64;
        let mut buf = vec![0u8; 256 << 10];
        let mut src = src.take(len);
        let mut enc = DeflateEncoder::new(&mut self.out, Compression::default());
        loop {
            p.check()?;
            let n = match src.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            crc.update(&buf[..n]);
            enc.write_all(&buf[..n])?;
            size += n as u64;
            p.add_bytes(n as u64);
        }
        enc.try_finish()?;
        let csize = enc.total_out();
        drop(enc);
        if !big && csize >= U32_MAX {
            return Err(io::Error::other("архив больше 4 ГБ пока не поддерживается"));
        }
        self.pos += csize;
        (c.crc, c.csize, c.size) = (crc.sum(), csize, size);
        self.patch(&c, big)?;
        self.entries.push(c);
        Ok(())
    }

    /// Write the central directory and the end records; the zip is whole.
    pub(super) fn finish(mut self) -> io::Result<W> {
        let start = self.pos;
        let entries = std::mem::take(&mut self.entries);
        for c in &entries {
            let rec = central(c);
            self.write(&rec.0)?;
        }
        let (count, size) = (entries.len() as u64, self.pos - start);
        let mut end = Rec::default();
        if count >= 0xFFFF || size >= U32_MAX || start >= U32_MAX {
            let at = self.pos;
            end.u32(END64_SIG).u64(44).u16(MADE_BY).u16(45).u32(0).u32(0).u64(count).u64(count).u64(size).u64(start);
            end.u32(LOCATOR64_SIG).u32(0).u64(at).u32(1);
        }
        let small = |v: u64, max: u64| v.min(max);
        end.u32(END_SIG).u16(0).u16(0).u16(small(count, 0xFFFF) as u16).u16(small(count, 0xFFFF) as u16);
        end.u32(small(size, U32_MAX) as u32).u32(small(start, U32_MAX) as u32).u16(0);
        self.write(&end.0)?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn write(&mut self, b: &[u8]) -> io::Result<()> {
        self.out.write_all(b)?;
        self.pos += b.len() as u64;
        Ok(())
    }

    /// Write a local header with the sizes and checksum still blank.
    fn local(&mut self, head: &Head, method: u16, big: bool) -> io::Result<Central> {
        if head.name.len() > 0xFFFF {
            return Err(invalid("слишком длинный путь для архива"));
        }
        let mtime = head.mtime.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).and_then(|d| i32::try_from(d.as_secs()).ok());
        let c = Central {
            name: head.name.to_vec(),
            flags: if std::str::from_utf8(head.name).is_ok() { FLAG_UTF8 } else { 0 },
            method,
            dos: dos_time(mtime),
            mtime,
            crc: 0,
            csize: 0,
            size: 0,
            offset: self.pos,
            mode: head.mode,
        };
        let mut extra = Rec::default();
        if big {
            extra.u16(ZIP64_EXTRA).u16(16).u64(0).u64(0);
        }
        if let Some(t) = mtime {
            extra.u16(TIME_EXTRA).u16(5).bytes(&[1]).u32(t as u32);
        }
        let blank = if big { U32_MAX as u32 } else { 0 };
        let mut rec = Rec::default();
        rec.u32(LOCAL_SIG).u16(if big { 45 } else { 20 }).u16(c.flags).u16(method).u16(c.dos.0).u16(c.dos.1);
        rec.u32(0).u32(blank).u32(blank).u16(c.name.len() as u16).u16(extra.0.len() as u16);
        rec.bytes(&c.name).bytes(&extra.0);
        self.write(&rec.0)?;
        Ok(c)
    }

    /// Fill in the checksum and sizes of the local header of `c`, now
    /// that its data is written.
    fn patch(&mut self, c: &Central, big: bool) -> io::Result<()> {
        let mut rec = Rec::default();
        if big {
            rec.u32(c.crc).u32(U32_MAX as u32).u32(U32_MAX as u32);
        } else {
            rec.u32(c.crc).u32(c.csize as u32).u32(c.size as u32);
        }
        self.out.seek(SeekFrom::Start(c.offset + 14))?;
        self.out.write_all(&rec.0)?;
        if big {
            // The ZIP64 extra comes first after the name: id, length, sizes.
            self.out.seek(SeekFrom::Start(c.offset + 30 + c.name.len() as u64 + 4))?;
            self.out.write_all(&Rec::default().u64(c.size).u64(c.csize).0)?;
        }
        self.out.seek(SeekFrom::Start(self.pos))?;
        Ok(())
    }
}

/// The central directory record of `c`.
fn central(c: &Central) -> Rec {
    let mut z64 = Rec::default();
    let mut field = |v: u64| {
        if v >= U32_MAX {
            z64.u64(v);
            U32_MAX as u32
        } else {
            v as u32
        }
    };
    let (size, csize, offset) = (field(c.size), field(c.csize), field(c.offset));
    let mut extra = Rec::default();
    if !z64.0.is_empty() {
        extra.u16(ZIP64_EXTRA).u16(z64.0.len() as u16).bytes(&z64.0);
    }
    if let Some(t) = c.mtime {
        extra.u16(TIME_EXTRA).u16(5).bytes(&[1]).u32(t as u32);
    }
    let needed = if z64.0.is_empty() { 20 } else { 45 };
    let dos_dir = if c.mode & libc::S_IFMT == libc::S_IFDIR { 0x10 } else { 0 };
    let mut rec = Rec::default();
    rec.u32(CENTRAL_SIG).u16(MADE_BY).u16(needed).u16(c.flags).u16(c.method).u16(c.dos.0).u16(c.dos.1);
    rec.u32(c.crc).u32(csize).u32(size).u16(c.name.len() as u16).u16(extra.0.len() as u16).u16(0);
    rec.u16(0).u16(0).u32((c.mode << 16) | dos_dir).u32(offset);
    rec.bytes(&c.name).bytes(&extra.0);
    rec
}

/// MS-DOS time and date of a Unix time, in local time; 1980 at the earliest.
fn dos_time(secs: Option<i32>) -> (u16, u16) {
    let Some(secs) = secs else { return (0, 0x21) };
    let t = secs as libc::time_t;
    // Safety: an all-zero tm is a valid out-parameter.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // Safety: valid pointers to a time_t and an out tm struct.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() || tm.tm_year < 80 {
        return (0, 0x21);
    }
    let time = (tm.tm_hour << 11) | (tm.tm_min << 5) | (tm.tm_sec / 2);
    let date = ((tm.tm_year - 80).min(127) << 9) | ((tm.tm_mon + 1) << 5) | tm.tm_mday;
    (time as u16, date as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn head(name: &str, mode: u32) -> Head<'_> {
        Head { name: name.as_bytes(), mode, mtime: Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)) }
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn records_are_laid_out_as_the_format_says() {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        z.dir(head("папка/", libc::S_IFDIR | 0o755)).unwrap();
        z.file(head("папка/a.txt", libc::S_IFREG | 0o644), &mut &b"hello hello hello"[..], 17, &Progress::default()).unwrap();
        z.link(head("папка/l", libc::S_IFLNK | 0o777), b"a.txt").unwrap();
        assert_eq!(z.len(), 3);
        let b = z.finish().unwrap().into_inner();
        assert_eq!(u32_at(&b, 0), LOCAL_SIG);
        let end = b.len() - 22;
        assert_eq!(u32_at(&b, end), END_SIG);
        assert_eq!(u16::from_le_bytes([b[end + 10], b[end + 11]]), 3, "three entries");
        let cd = u32_at(&b, end + 16) as usize;
        assert_eq!(u32_at(&b, cd), CENTRAL_SIG);
        assert_eq!(u16::from_le_bytes([b[cd + 8], b[cd + 9]]) & FLAG_UTF8, FLAG_UTF8);
        assert_eq!(u32_at(&b, cd + 38) >> 16, libc::S_IFDIR | 0o755, "the mode in the external attributes");
        // The file's local header got its checksum and sizes afterwards.
        let second = 30 + "папка/".len() + 9;
        assert_eq!(u32_at(&b, second), LOCAL_SIG);
        let mut crc = Crc::new();
        crc.update(b"hello hello hello");
        assert_eq!(u32_at(&b, second + 14), crc.sum());
        assert_eq!(u32_at(&b, second + 22), 17);
    }

    #[test]
    fn many_entries_get_zip64_end_records() {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..0x10000u32 {
            z.dir(Head { name: format!("{i}/").as_bytes(), mode: libc::S_IFDIR | 0o755, mtime: None }).unwrap();
        }
        let b = z.finish().unwrap().into_inner();
        let end = b.len() - 22;
        assert_eq!(u16::from_le_bytes([b[end + 10], b[end + 11]]), 0xFFFF);
        assert_eq!(u32_at(&b, end - 20), LOCATOR64_SIG);
        let at = u64::from_le_bytes(b[end - 12..end - 4].try_into().unwrap()) as usize;
        assert_eq!(u32_at(&b, at), END64_SIG);
        assert_eq!(u64::from_le_bytes(b[at + 32..at + 40].try_into().unwrap()), 0x10000);
    }

    #[test]
    fn dos_times_start_in_1980() {
        assert_eq!(dos_time(None), (0, 0x21));
        assert_eq!(dos_time(Some(0)), (0, 0x21));
        let (_, date) = dos_time(Some(1_700_000_000));
        assert_eq!(date >> 9, 2023 - 1980);
    }
}
