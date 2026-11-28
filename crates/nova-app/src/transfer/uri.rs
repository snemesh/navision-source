// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File lists as other programs offer them: `text/uri-list` (RFC 2483) and
//! GNOME's `x-special/gnome-copied-files`; their `file://` URIs are
//! `nova_paths::uri`'s.

use nova_paths::uri::file_path;
use std::path::PathBuf;

/// The local files of a `text/uri-list`: one URI a line, `#` comments,
/// lines ending in CRLF (or just LF). Other schemes are left out.
pub(crate) fn uri_list(text: &str) -> Vec<PathBuf> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).filter_map(file_path).collect()
}

/// The files of `x-special/gnome-copied-files`: `copy` or `cut` on the
/// first line, then one URI a line; true when it was a cut (what to do
/// about it is the app's business).
pub(crate) fn gnome_copied_files(text: &str) -> (Vec<PathBuf>, bool) {
    let mut lines = text.lines();
    match lines.next().map(str::trim) {
        Some(verb @ ("copy" | "cut")) => (uri_list(&lines.collect::<Vec<_>>().join("\n")), verb == "cut"),
        // Some programs leave the line out.
        _ => (uri_list(text), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    fn paths(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn uri_lists_with_comments_and_crlf() {
        let list = "# from Files\r\nfile:///home/u/a.png\r\n\r\nfile://localhost/tmp/b.txt\r\nhttps://example.com/c\r\nfile://otherhost/d\r\n";
        assert_eq!(uri_list(list), paths(&["/home/u/a.png", "/tmp/b.txt"]));
    }

    #[test]
    fn gnome_lists_start_with_copy_or_cut() {
        assert_eq!(gnome_copied_files("copy\nfile:///a\nfile:///b%20c"), (paths(&["/a", "/b c"]), false));
        assert_eq!(gnome_copied_files("cut\nfile:///a\n"), (paths(&["/a"]), true), "a cut");
        assert_eq!(gnome_copied_files(" cut \r\nfile:///a"), (paths(&["/a"]), true), "spaces and CRLF around the verb");
        assert_eq!(gnome_copied_files("file:///a"), (paths(&["/a"]), false), "no first line: a copy");
        assert_eq!(gnome_copied_files("copy"), (paths(&[]), false));
        assert_eq!(gnome_copied_files("cut"), (paths(&[]), true));
    }

    #[test]
    fn uris_decode_to_the_paths_they_came_from() {
        let names: [&[u8]; 6] = [
            b"/home/u/My Docs/a.txt",
            "/home/u/отчёт за май.pdf".as_bytes(),
            b"/x/100%",
            b"/x/#tag",
            b"/x/caf\xe9 \xff.txt",
            b"/a:b;c=d,e'f\"g\\h\nnl",
        ];
        for name in names {
            let path = PathBuf::from(OsString::from_vec(name.to_vec()));
            let uri = nova_paths::uri::file_uri(&path);
            assert!(uri.is_ascii() && !uri.contains(['#', ' ', '\n', '\r']), "{uri}");
            assert_eq!(uri_list(&uri), std::slice::from_ref(&path), "{uri}");
        }
    }
}
