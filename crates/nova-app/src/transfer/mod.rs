// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a paste or a drop brings: which of the offered mime types to take
//! (image, then files, then text), how much of it, and what the bytes mean.
//! The other way, what a copy offers, is [`offer`].
//!
//! Pure: no Wayland here. The client reads the chosen type off the main
//! thread ([`read`]) and hands the result to [`decode`]; what it gives away
//! goes out through `nova_outbox`.

pub(crate) mod offer;
pub(crate) mod read;
mod uri;

use std::path::PathBuf;

/// Every mime type plain text goes by on the clipboard, best first.
pub(crate) const TEXT_MIMES: [&str; 5] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "TEXT", "STRING"];
/// Pictures an app may take, best first: PNG is lossless and what NovaOS's
/// own screenshots offer.
pub(crate) const IMAGE_MIMES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];
/// File lists, best first: GNOME's (Nautilus copies with it; its `copy`/`cut`
/// first line tells a cut), and the standard one with the same URIs.
pub(crate) const FILE_MIMES: [&str; 2] = ["x-special/gnome-copied-files", "text/uri-list"];

/// The most text a paste takes in: a paste is a message, not a file.
pub(crate) const MAX_TEXT: usize = 256 * 1024;
/// The largest picture a paste or a drop takes in.
pub(crate) const MAX_IMAGE: usize = 64 * 1024 * 1024;
/// The longest file list.
pub(crate) const MAX_FILES: usize = 1024 * 1024;

/// What came from the clipboard ([`crate::Cx::paste_any`]) or a drop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pasted {
    Text(String),
    /// Encoded picture bytes as offered (`mime` is one of `image/png`,
    /// `image/jpeg`, `image/webp`); decoding is the app's business.
    Image { mime: String, bytes: Vec<u8> },
    /// Local files, absolute paths (non-`file://` URIs are left out).
    /// `cut`: the program they came from wants them moved, not copied
    /// (only `x-special/gnome-copied-files` says so, with a first line
    /// `cut`); acting on it is the app's choice.
    Files { paths: Vec<PathBuf>, cut: bool },
}

/// The kind of thing on offer, known before its bytes are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteKind {
    Text,
    Image,
    Files,
}

impl PasteKind {
    /// The most bytes of this kind taken in.
    pub(crate) fn limit(self) -> usize {
        match self {
            PasteKind::Text => MAX_TEXT,
            PasteKind::Image => MAX_IMAGE,
            PasteKind::Files => MAX_FILES,
        }
    }
}

/// The best of the offered mime types: an image over files over text.
/// `rich: false` looks for text only (the plain [`crate::Cx::paste`]).
pub(crate) fn pick(offered: &[String], rich: bool) -> Option<(PasteKind, String)> {
    let first = |mimes: &[&str], kind| mimes.iter().find(|m| offered.iter().any(|o| o == *m)).map(|m| (kind, m.to_string()));
    let rich_pick = || first(&IMAGE_MIMES, PasteKind::Image).or_else(|| first(&FILE_MIMES, PasteKind::Files));
    rich.then(rich_pick).flatten().or_else(|| first(&TEXT_MIMES, PasteKind::Text))
}

/// What the bytes read for `mime` mean. `overflow`: there was more than
/// [`PasteKind::limit`] (the bytes hold only that much): text is cut, a
/// cut picture is worthless, a cut file list loses its unfinished line.
/// None when nothing usable came.
pub(crate) fn decode(kind: PasteKind, mime: &str, mut bytes: Vec<u8>, overflow: bool) -> Option<Pasted> {
    match kind {
        PasteKind::Text => {
            let cut = overflow || bytes.len() > MAX_TEXT;
            bytes.truncate(MAX_TEXT);
            // The cut may fall inside a letter: the text ends before it,
            // not on a «�» the user never copied.
            if let Some(whole) = std::str::from_utf8(&bytes).err().filter(|e| cut && e.error_len().is_none()).map(|e| e.valid_up_to()) {
                bytes.truncate(whole);
            }
            let text = String::from_utf8_lossy(&bytes).into_owned();
            (!text.is_empty()).then_some(Pasted::Text(text))
        }
        PasteKind::Image => {
            if overflow {
                tracing::warn!(mime, "the picture is larger than {} MiB: not taken", MAX_IMAGE >> 20);
                return None;
            }
            (!bytes.is_empty()).then(|| Pasted::Image { mime: mime.to_string(), bytes })
        }
        PasteKind::Files => {
            if overflow {
                // The last line may be cut in the middle.
                let end = bytes.iter().rposition(|b| *b == b'\n').unwrap_or(0);
                bytes.truncate(end);
            }
            let text = String::from_utf8_lossy(&bytes);
            let (paths, cut) = if mime == "x-special/gnome-copied-files" { uri::gnome_copied_files(&text) } else { (uri::uri_list(&text), false) };
            (!paths.is_empty()).then_some(Pasted::Files { paths, cut })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_paste_is_cut_between_letters() {
        // «ж» is two bytes: after one of ASCII the limit falls inside a letter.
        let mut big = b"a".to_vec();
        big.extend("ж".repeat(MAX_TEXT).bytes());
        big.truncate(MAX_TEXT);
        let Some(Pasted::Text(text)) = decode(PasteKind::Text, "text/plain;charset=utf-8", big.clone(), true) else { panic!("no text") };
        assert!(text.ends_with('ж') && !text.contains('\u{FFFD}'), "the cut left half a letter: {:?}", text.chars().last());
        assert_eq!(text.len(), MAX_TEXT - 1);
        big.push(0xD0);
        let Some(Pasted::Text(longer)) = decode(PasteKind::Text, "text/plain", big, false) else { panic!("no text") };
        assert_eq!(longer, text, "more than the limit handed in whole is cut the same way");
        // What was not cut is the source's own: its broken bytes stay seen.
        assert_eq!(decode(PasteKind::Text, "text/plain", b"ab\xD0".to_vec(), false), Some(Pasted::Text("ab\u{FFFD}".into())));
    }

    fn offer(m: &[&str]) -> Vec<String> {
        m.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn images_over_files_over_text() {
        let all = offer(&["text/plain", "text/uri-list", "image/jpeg", "image/png"]);
        assert_eq!(pick(&all, true), Some((PasteKind::Image, "image/png".into())));
        let files = offer(&["UTF8_STRING", "x-special/gnome-copied-files", "text/uri-list"]);
        assert_eq!(pick(&files, true), Some((PasteKind::Files, "x-special/gnome-copied-files".into())), "GNOME's list tells a cut");
        let standard = offer(&["UTF8_STRING", "text/uri-list"]);
        assert_eq!(pick(&standard, true), Some((PasteKind::Files, "text/uri-list".into())));
        let gnome = offer(&["x-special/gnome-copied-files", "STRING"]);
        assert_eq!(pick(&gnome, true), Some((PasteKind::Files, "x-special/gnome-copied-files".into())));
        let text = offer(&["STRING", "text/plain;charset=utf-8"]);
        assert_eq!(pick(&text, true), Some((PasteKind::Text, "text/plain;charset=utf-8".into())));
        assert_eq!(pick(&offer(&["image/webp"]), true), Some((PasteKind::Image, "image/webp".into())));
        assert_eq!(pick(&offer(&["application/x-thing", "image/gif"]), true), None);
    }

    #[test]
    fn a_plain_paste_takes_only_text() {
        assert_eq!(pick(&offer(&["image/png", "text/plain"]), false), Some((PasteKind::Text, "text/plain".into())));
        assert_eq!(pick(&offer(&["image/png", "text/uri-list"]), false), None);
    }

    #[test]
    fn text_is_cut_at_the_limit() {
        let mut big = vec![b'a'; MAX_TEXT];
        big.extend_from_slice(b"tail");
        let Some(Pasted::Text(t)) = decode(PasteKind::Text, "text/plain", big, true) else { panic!() };
        assert_eq!(t.len(), MAX_TEXT);
        assert_eq!(decode(PasteKind::Text, "text/plain", Vec::new(), false), None, "nothing to paste");
    }

    #[test]
    fn a_cut_picture_is_dropped() {
        let png = vec![0x89, b'P', b'N', b'G'];
        assert_eq!(decode(PasteKind::Image, "image/png", png.clone(), false), Some(Pasted::Image { mime: "image/png".into(), bytes: png.clone() }));
        assert_eq!(decode(PasteKind::Image, "image/png", png, true), None);
        assert_eq!(PasteKind::Image.limit(), 64 << 20);
    }

    #[test]
    fn a_cut_file_list_loses_its_last_line() {
        let list = b"file:///a\r\nfile:///b\r\nfile:///unfini".to_vec();
        assert_eq!(decode(PasteKind::Files, "text/uri-list", list, true), Some(Pasted::Files { paths: vec!["/a".into(), "/b".into()], cut: false }));
        let gnome = b"copy\nfile:///home/u/x%20y\nfile:///unfini".to_vec();
        assert_eq!(decode(PasteKind::Files, "x-special/gnome-copied-files", gnome, true), Some(Pasted::Files { paths: vec!["/home/u/x y".into()], cut: false }));
        assert_eq!(decode(PasteKind::Files, "text/uri-list", b"# nothing\n".to_vec(), false), None);
    }

    #[test]
    fn only_gnome_lists_tell_a_cut() {
        let gnome = b"cut\nfile:///home/u/x%20y".to_vec();
        assert_eq!(decode(PasteKind::Files, "x-special/gnome-copied-files", gnome, false), Some(Pasted::Files { paths: vec!["/home/u/x y".into()], cut: true }));
        assert_eq!(decode(PasteKind::Files, "text/uri-list", b"cut\nfile:///a".to_vec(), false), Some(Pasted::Files { paths: vec!["/a".into()], cut: false }), "`cut` is no URI");
        assert_eq!(decode(PasteKind::Files, "x-special/gnome-copied-files", b"cut\n".to_vec(), false), None, "a cut of nothing");
    }
}
