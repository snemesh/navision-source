// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Local paths as `file://` URIs (RFC 8089) and back. Paths on Linux are
//! bytes, so every byte but the unreserved ones (RFC 3986) and `/` is
//! percent-encoded, and what decodes is kept even if it is not UTF-8.

use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

/// `bytes` with every byte but the unreserved ones and `/` as `%XX`.
pub fn percent_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `%XX` escapes back to bytes. A `%` that starts no escape is kept as it
/// is, as programs that do not escape it mean it; None when the bytes
/// hold a NUL, which no path does.
pub fn percent_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|&b| (b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    (!out.contains(&0)).then_some(out)
}

/// `path` with its `%XX` escapes read: what a Markdown link to a file
/// with spaces in its name is written with (`My%20Docs/a.md`). None when
/// it has none, so the path is itself. For a path that is not on the
/// disk as written: a file may have `%20` in its very name.
pub fn unescaped(path: &Path) -> Option<PathBuf> {
    let bytes = path.as_os_str().as_bytes();
    let decoded = percent_decode(std::str::from_utf8(bytes).ok()?)?;
    (decoded != bytes).then(|| PathBuf::from(OsString::from_vec(decoded)))
}

/// The `file://` URI of an absolute local path.
pub fn file_uri(path: &Path) -> String {
    format!("file://{}", percent_encode(path.as_os_str().as_bytes()))
}

/// The local path of a `file:` URI: `file:///p`, `file://localhost/p` or
/// `file:/p`, the scheme in any case, a query or fragment left out. None
/// for another host, a relative path or another scheme.
pub fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.get(..5).filter(|s| s.eq_ignore_ascii_case("file:")).map(|_| &uri[5..])?;
    let path = match rest.strip_prefix("//") {
        Some(authority) => {
            let slash = authority.find('/')?;
            let host = &authority[..slash];
            if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
                return None;
            }
            &authority[slash..]
        }
        None => rest,
    };
    let path = path.split(['?', '#']).next().unwrap_or(path);
    if !path.starts_with('/') {
        return None;
    }
    Some(PathBuf::from(OsString::from_vec(percent_decode(path)?)))
}

/// What a program is handed to open: a `file:` URI ([`file_path`]) or a
/// path as it is. None for a URI of another scheme or a broken `file:` one.
pub fn path_or_uri(arg: &str) -> Option<PathBuf> {
    let scheme = arg.split_once(':').map(|(s, _)| s).filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)));
    match scheme {
        Some(s) if s.eq_ignore_ascii_case("file") => file_path(arg),
        Some(_) if arg.contains("://") => None,
        _ => Some(PathBuf::from(arg)),
    }
}

/// A program's arguments as text, for one that takes them as text (they go
/// on to its running window as strings). An argument that is not UTF-8 can
/// only be a file's name: it becomes its `file://` address, made whole from
/// `cwd`, which [`path_or_uri`] reads back byte for byte. Text stays as it is.
pub fn text_args(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Vec<String> {
    args.into_iter().map(|a| a.into_string().unwrap_or_else(|name| file_uri(&cwd.join(name)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_that_are_not_utf8_come_as_addresses_of_the_same_bytes() {
        let name = |bytes: &[u8]| OsString::from_vec(bytes.to_vec());
        let args = text_args(["--line".into(), "3".into(), name(b"/tmp/caf\xe9.txt"), name(b"d\xff/a b")], Path::new("/home/u"));
        assert_eq!(&args[..2], ["--line", "3"], "text stays as it is");
        assert_eq!(path_or_uri(&args[2]).unwrap().as_os_str(), name(b"/tmp/caf\xe9.txt"));
        assert_eq!(path_or_uri(&args[3]).unwrap().as_os_str(), name(b"/home/u/d\xff/a b"), "a relative one is made whole");
    }

    #[test]
    fn paths_are_encoded_and_come_back() {
        assert_eq!(file_uri(Path::new("/home/u/a b#1.txt")), "file:///home/u/a%20b%231.txt");
        assert_eq!(file_uri(Path::new("/tmp/отчёт.pdf")), "file:///tmp/%D0%BE%D1%82%D1%87%D1%91%D1%82.pdf");
        assert_eq!(file_uri(Path::new("/a/b-c_d.e~")), "file:///a/b-c_d.e~");
        for p in ["/a b#1", "/tmp/отчёт.pdf", "/x/%41", "/a?b"] {
            assert_eq!(file_path(&file_uri(Path::new(p))), Some(PathBuf::from(p)), "{p}");
        }
        let odd = PathBuf::from(OsString::from_vec(b"/x\xff".to_vec()));
        assert_eq!(file_path(&file_uri(&odd)), Some(odd), "a name that is not UTF-8");
    }

    #[test]
    fn uris_of_this_machine_only() {
        assert_eq!(file_path("file://localhost/tmp/x"), Some(PathBuf::from("/tmp/x")));
        assert_eq!(file_path("FILE:///x"), Some(PathBuf::from("/x")));
        assert_eq!(file_path("file:/short/form"), Some(PathBuf::from("/short/form")));
        assert_eq!(file_path("file:///tmp/a?query#frag"), Some(PathBuf::from("/tmp/a")));
        assert_eq!(file_path("file://otherhost/a"), None);
        assert_eq!(file_path("file:relative"), None);
        assert_eq!(file_path("https://example.com/a"), None);
        assert_eq!(file_path("file:///a%00b"), None, "no NUL in a path");
    }

    #[test]
    fn a_stray_percent_stays() {
        assert_eq!(file_path("file:///tmp/100%"), Some(PathBuf::from("/tmp/100%")));
        assert_eq!(file_path("file:///a%zz"), Some(PathBuf::from("/a%zz")));
        assert_eq!(percent_decode("%41%4a%2"), Some(b"AJ%2".to_vec()));
    }

    #[test]
    fn arguments_are_uris_or_paths() {
        assert_eq!(path_or_uri("file:///home/u/My%20Docs"), Some(PathBuf::from("/home/u/My Docs")));
        assert_eq!(path_or_uri("/tmp/a#b"), Some(PathBuf::from("/tmp/a#b")), "a bare path is not decoded");
        assert_eq!(path_or_uri("notes.txt"), Some(PathBuf::from("notes.txt")));
        assert_eq!(path_or_uri("C:notes"), Some(PathBuf::from("C:notes")), "a colon in a name");
        assert_eq!(path_or_uri("https://example.com/a"), None);
        assert_eq!(path_or_uri("file://otherhost/a"), None);
    }

    #[test]
    fn escapes_in_a_path_are_read_when_it_has_them() {
        assert_eq!(unescaped(Path::new("/home/u/My%20Docs/a%3Ab.md")), Some(PathBuf::from("/home/u/My Docs/a:b.md")));
        assert_eq!(unescaped(Path::new("/tmp/100%/a b.md")), None, "nothing to read: the path is itself");
        assert_eq!(unescaped(Path::new("/tmp/a%00b")), None, "no NUL in a path");
    }
}
