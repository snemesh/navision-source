// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files the app drags out of its window ([`crate::Cx::start_drag`]): what
//! goes, the picture the pointer carries, and what became of the drag
//! ([`crate::App::drag_out`]). Pure: how other apps get the files is
//! [`offer`]'s, the Wayland side is the client's.

use crate::{Mods, Prim};
use std::path::PathBuf;

/// A drag of files out of the window: to other apps (a chat, a browser's
/// upload, a terminal), or back onto the window itself.
#[derive(Debug, Clone, PartialEq)]
pub struct DragFiles {
    /// Absolute paths.
    pub paths: Vec<PathBuf>,
    /// The picture under the pointer while it moves, drawn once: prims in
    /// logical px from its top left.
    pub icon: Vec<Prim>,
    /// The picture's size, logical px.
    pub icon_size: (f32, f32),
    /// Where the pointer holds the picture, logical px from its top left.
    pub hotspot: (f32, f32),
}

/// What became of a drag the app started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragOut {
    /// The desktop carries it now: the picture goes with the pointer, over
    /// other windows too, and this window hears no motion or release of
    /// the pointer until one of the other three comes. Should the desktop
    /// refuse the drag, none comes: the release does, as without a drag.
    Started,
    /// Let go over this very window at `pos` with `mods` held: what was
    /// dragged is the app's to move or copy (nothing is read).
    Here { pos: (f32, f32), mods: Mods },
    /// Another app took the files (a copy: they stay where they are).
    Taken,
    /// Let go where nothing takes files, or the desktop called it off.
    Cancelled,
}

pub(crate) mod offer {
    //! What other apps read of the dragged files, by mime type.

    use std::path::{Path, PathBuf};

    /// What a drag of files offers, best first: the file list every
    /// toolkit reads (Telegram, browsers, file managers), then the paths as
    /// text for whatever takes only text (a terminal, an editor).
    pub(crate) const MIMES: [&str; 3] = ["text/uri-list", "text/plain;charset=utf-8", "text/plain"];

    /// The bytes of `paths` as `mime`.
    pub(crate) fn bytes(paths: &[PathBuf], mime: &str) -> Vec<u8> {
        if mime == "text/uri-list" {
            paths.iter().map(|p| nova_paths::uri::file_uri(p) + "\r\n").collect::<String>().into_bytes()
        } else {
            // Quoted and on one line: dropped on a shell, it runs nothing.
            paths.iter().map(|p| shell_quoted(p)).collect::<Vec<_>>().join(" ").into_bytes()
        }
    }

    /// The path as a shell reads it back: plain when nothing in it is
    /// special, else in single quotes.
    fn shell_quoted(path: &Path) -> String {
        let text = path.to_string_lossy();
        let plain = !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._~+,:@%".contains(&b));
        if plain {
            text.into_owned()
        } else {
            format!("'{}'", text.replace('\'', r"'\''"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::offer::*;
    use std::path::PathBuf;

    #[test]
    fn other_apps_get_file_uris_or_quoted_paths() {
        let paths = vec![PathBuf::from("/home/u/Отчёт 1.pdf"), PathBuf::from("/home/u/notes.md")];
        let list = String::from_utf8(bytes(&paths, "text/uri-list")).unwrap();
        assert_eq!(list, "file:///home/u/%D0%9E%D1%82%D1%87%D1%91%D1%82%201.pdf\r\nfile:///home/u/notes.md\r\n");
        assert_eq!(bytes(&paths, "text/plain"), "'/home/u/Отчёт 1.pdf' /home/u/notes.md".as_bytes());
        let odd = vec![PathBuf::from("/tmp/it's; rm")];
        assert_eq!(bytes(&odd, "text/plain;charset=utf-8"), br"'/tmp/it'\''s; rm'");
    }

    #[test]
    fn the_file_list_reads_back_as_the_same_files() {
        let paths = vec![PathBuf::from("/home/u/a b/#1 %20.txt"), PathBuf::from("/x")];
        let list = String::from_utf8(bytes(&paths, "text/uri-list")).unwrap();
        assert_eq!(crate::transfer::decode(crate::PasteKind::Files, "text/uri-list", list.into_bytes(), false), Some(crate::Pasted::Files { paths, cut: false }));
    }
}
