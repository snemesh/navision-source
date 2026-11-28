// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a copy offers other programs: the mime types it goes by and the
//! bytes for each — text as it is, files as `x-special/gnome-copied-files`
//! (Nautilus), `text/uri-list` (RFC 2483, Chrome and most others) and plain
//! text paths (terminals).
//!
//! Pure: the client writes [`Offer::bytes`] to the reader from a thread.

use super::{FILE_MIMES, TEXT_MIMES};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// A copy, made once into every form it is offered in. The bytes are
/// shared: each request hands a thread its form without copying it.
#[derive(Debug, Clone)]
pub(crate) struct Offer {
    text: Arc<[u8]>,
    files: Option<Files>,
}

#[derive(Debug, Clone)]
struct Files {
    gnome: Arc<[u8]>,
    uri_list: Arc<[u8]>,
}

impl Offer {
    pub(crate) fn text(text: String) -> Self {
        Offer { text: text.into_bytes().into(), files: None }
    }

    /// Files to paste elsewhere: copied, or (`cut`) to be moved by whoever
    /// pastes them. Only absolute paths can be URIs: others are left out.
    pub(crate) fn files(paths: &[PathBuf], cut: bool) -> Self {
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).filter(|p| p.is_absolute()).collect();
        let uris: Vec<String> = paths.iter().map(|p| nova_paths::uri::file_uri(p)).collect();
        // Nautilus: the verb, then one URI a line, no newline at the end.
        let verb = if cut { "cut" } else { "copy" };
        let gnome = std::iter::once(verb).chain(uris.iter().map(String::as_str)).collect::<Vec<_>>().join("\n");
        // RFC 2483: every line ends in CRLF.
        let uri_list: String = uris.iter().map(|u| format!("{u}\r\n")).collect();
        let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
        Offer {
            text: text.into_bytes().into(),
            files: Some(Files { gnome: gnome.into_bytes().into(), uri_list: uri_list.into_bytes().into() }),
        }
    }

    /// The mime types offered, best first.
    pub(crate) fn mimes(&self) -> Vec<&'static str> {
        let files: &[&'static str] = if self.files.is_some() { &FILE_MIMES } else { &[] };
        files.iter().chain(TEXT_MIMES.iter()).copied().collect()
    }

    /// The bytes for `mime`; None for a type not offered.
    pub(crate) fn bytes(&self, mime: &str) -> Option<Arc<[u8]>> {
        if TEXT_MIMES.contains(&mime) {
            return Some(self.text.clone());
        }
        let files = self.files.as_ref()?;
        match mime {
            "x-special/gnome-copied-files" => Some(files.gnome.clone()),
            "text/uri-list" => Some(files.uri_list.clone()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfer::{decode, PasteKind, Pasted};
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    fn bytes(offer: &Offer, mime: &str) -> Option<Vec<u8>> {
        offer.bytes(mime).map(|b| b.to_vec())
    }

    #[test]
    fn text_goes_by_the_text_types_only() {
        let o = Offer::text("привет".into());
        assert_eq!(o.mimes(), TEXT_MIMES);
        for mime in TEXT_MIMES {
            assert_eq!(bytes(&o, mime), Some("привет".as_bytes().to_vec()), "{mime}");
        }
        assert_eq!(bytes(&o, "text/uri-list"), None);
        assert_eq!(bytes(&o, "image/png"), None);
    }

    #[test]
    fn files_go_as_gnome_list_uri_list_and_text() {
        let o = Offer::files(&["/home/u/My Docs".into(), "/tmp/отчёт.pdf".into()], false);
        assert_eq!(o.mimes()[..2], ["x-special/gnome-copied-files", "text/uri-list"]);
        assert_eq!(o.mimes()[2..], TEXT_MIMES);
        assert_eq!(bytes(&o, "x-special/gnome-copied-files").unwrap(), b"copy\nfile:///home/u/My%20Docs\nfile:///tmp/%D0%BE%D1%82%D1%87%D1%91%D1%82.pdf");
        assert_eq!(bytes(&o, "text/uri-list").unwrap(), b"file:///home/u/My%20Docs\r\nfile:///tmp/%D0%BE%D1%82%D1%87%D1%91%D1%82.pdf\r\n");
        assert_eq!(bytes(&o, "UTF8_STRING").unwrap(), "/home/u/My Docs\n/tmp/отчёт.pdf".as_bytes());
        assert_eq!(bytes(&o, "application/x-thing"), None);
        let cut = Offer::files(&["/a".into()], true);
        assert_eq!(bytes(&cut, "x-special/gnome-copied-files").unwrap(), b"cut\nfile:///a");
    }

    #[test]
    fn relative_paths_are_left_out() {
        let o = Offer::files(&["rel/a".into(), "/b".into()], false);
        assert_eq!(bytes(&o, "text/uri-list").unwrap(), b"file:///b\r\n");
        assert_eq!(bytes(&o, "text/plain").unwrap(), b"/b");
    }

    #[test]
    fn a_copy_pastes_back_as_the_same_files() {
        let odd = PathBuf::from(OsString::from_vec(b"/x/caf\xe9 #1 100%".to_vec()));
        let paths = vec!["/home/u/a b.txt".into(), "/home/u/Документы".into(), odd];
        for cut in [false, true] {
            let o = Offer::files(&paths, cut);
            let gnome = decode(PasteKind::Files, "x-special/gnome-copied-files", bytes(&o, "x-special/gnome-copied-files").unwrap(), false);
            assert_eq!(gnome, Some(Pasted::Files { paths: paths.clone(), cut }));
            let list = decode(PasteKind::Files, "text/uri-list", bytes(&o, "text/uri-list").unwrap(), false);
            assert_eq!(list, Some(Pasted::Files { paths: paths.clone(), cut: false }), "a uri-list knows no cut");
        }
    }
}
