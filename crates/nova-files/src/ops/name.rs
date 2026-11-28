// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Names for copies: where «копия» or a number goes in a name, and a free
//! name in a folder that fits in NAME_MAX.
//!
//! The extension is found as Nautilus finds it
//! (`nautilus_filename_get_extension`): after the last dot, not the first
//! character, not empty, without spaces; a «.tar» before it belongs to it
//! («архив.tar.gz» → «архив копия.tar.gz»). A folder's name has none:
//! «Мой.2024» → «Мой.2024 копия».

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::{fs, io};

use super::taken;

/// Longest file name Linux file systems take, in bytes.
pub(super) const NAME_MAX: usize = 255;

/// Whether a copy of `path` keeps an extension at the end of its name: not
/// for a folder (nor a link to one), whose dots are just part of the name.
pub(super) fn has_ext(path: &Path) -> bool {
    !fs::metadata(path).is_ok_and(|m| m.is_dir())
}

/// Where the extension of `name` starts, if it has one (see the module).
fn ext_start(name: &[u8]) -> Option<usize> {
    let dot = name.iter().rposition(|&b| b == b'.').filter(|&i| i > 0 && i + 1 < name.len())?;
    if String::from_utf8_lossy(&name[dot..]).chars().any(char::is_whitespace) {
        return None;
    }
    // Nautilus: «.tar» before it is part of it, as long as it is not the start of the name.
    // Any «.tar.*» is caught (a «.tar.jpg» too): a list of compressors would always lag.
    match dot.checked_sub(4) {
        Some(tar) if tar > 0 && &name[tar..dot] == b".tar" => Some(tar),
        _ => Some(dot),
    }
}

/// "отчёт.txt" → "отчёт копия.txt" (n = 1), "отчёт копия 2.txt" (n = 2)…;
/// n = 0 adds nothing. `ext`: the name has an extension to keep at the end
/// (see [`has_ext`]); a folder's has none. At most `max` bytes: a long stem
/// is cut (between characters), the suffix and the extension stay.
pub(super) fn suffixed(name: &OsStr, suffix: &str, n: u64, max: usize, ext: bool) -> OsString {
    let tail = match n {
        0 => String::new(),
        1 => format!(" {suffix}"),
        _ => format!(" {suffix} {n}"),
    };
    with_tail(name, &tail, max, ext)
}

/// `name` with `tail` put before its extension when `split_ext` ("a.txt" + " 2"
/// → "a 2.txt"), else at the end; at most `max` bytes: a long stem is cut
/// (between characters). When the extension itself takes too much room,
/// shorten the whole name and add the suffix at the end.
pub(super) fn with_tail(name: &OsStr, tail: &str, max: usize, split_ext: bool) -> OsString {
    let bytes = name.as_bytes();
    let available = max.saturating_sub(tail.len());
    let (mut stem, ext) = match ext_start(bytes) {
        Some(i) if split_ext && bytes.len() - i <= available => bytes.split_at(i),
        _ => (bytes, &[][..]),
    };
    let room = available - ext.len();
    if stem.len() > room {
        let mut cut = room;
        // Never inside a UTF-8 character (its later bytes are 10xxxxxx).
        while cut > 0 && stem[cut] & 0xC0 == 0x80 {
            cut -= 1;
        }
        stem = &stem[..cut];
    }
    let mut out = stem.to_vec();
    out.extend_from_slice(tail.as_bytes());
    out.extend_from_slice(ext);
    OsString::from_vec(out)
}

/// A free name in `dir` for `name`: "отчёт.txt", "отчёт копия.txt", "отчёт копия 2.txt".
/// `ext` as in [`suffixed`]. Never longer than NAME_MAX, the first name
/// tried too (#1762: «.имя.заменяется» of a 255-byte name). Names that are
/// not UTF-8 stay byte for byte.
pub fn free_name(dir: &Path, name: &OsStr, suffix: &str, ext: bool) -> PathBuf {
    let mut n = 0;
    loop {
        let p = dir.join(suffixed(name, suffix, n, NAME_MAX, ext));
        if !taken(&p) {
            return p;
        }
        n += 1;
    }
}

/// Run `place` on free names for `name` in `dir` until one is still free
/// when it gets there (`place` answers Ok(false) for a name taken meanwhile).
/// `ext` as in [`suffixed`].
pub(super) fn at_free_name(dir: &Path, name: &OsStr, ext: bool, mut place: impl FnMut(&Path) -> io::Result<bool>) -> io::Result<PathBuf> {
    loop {
        let target = free_name(dir, name, "копия", ext);
        if place(&target)? {
            return Ok(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_as_nautilus_sees_them() {
        let t = |name: &str| with_tail(OsStr::new(name), " 2", NAME_MAX, true).into_string().unwrap();
        assert_eq!(t("отчёт.txt"), "отчёт 2.txt");
        assert_eq!(t("архив.tar.gz"), "архив 2.tar.gz");
        assert_eq!(t("архив.tar.zst"), "архив 2.tar.zst");
        assert_eq!(t("a.b.c"), "a.b 2.c");
        assert_eq!(t(".bashrc"), ".bashrc 2", "a dot first starts no extension");
        assert_eq!(t(".tar.gz"), ".tar 2.gz", "nor a «.tar» first");
        assert_eq!(t("заметки."), "заметки. 2", "an empty extension is none");
        assert_eq!(t("Глава 1. Начало"), "Глава 1. Начало 2", "nor one with a space");
        let folder = with_tail(OsStr::new("Мой.2024"), " 2", NAME_MAX, false);
        assert_eq!(folder, "Мой.2024 2");
    }

    #[test]
    fn free_names_fit_in_name_max() {
        // #1762: even the first name tried is cut to NAME_MAX, between characters;
        // the tag of a name aside stays whole, like an extension.
        let d = std::env::temp_dir().join(format!("nova-files-name-long-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let hidden = format!(".{}.заменяется", "ж".repeat(127));
        let free = free_name(&d, OsStr::new(&hidden), "копия", true);
        let name = free.file_name().unwrap().to_str().expect("cut between characters");
        assert!(name.len() <= NAME_MAX && name.ends_with(".заменяется") && name.starts_with(".ж"), "{name}");
        fs::write(&free, "x").unwrap();
        let next = free_name(&d, OsStr::new(&hidden), "копия", true);
        let name = next.file_name().unwrap().to_str().unwrap();
        assert!(name.len() <= NAME_MAX && name.ends_with(" копия.заменяется"), "{name}");
        fs::remove_dir_all(d).unwrap();
    }
}
