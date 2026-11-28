// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the composer's paperclip and a new chat's folder chip ask NovaOS's
//! file chooser (`nova_pick::Files`, waited for by `nova_pick::Choosing`).

use crate::words::ui as w;
use nova_pick::{Mode, Pick};
use std::path::Path;

/// What the paperclip asks for: files (several), starting in `folder`.
/// What the folder chip asks: one folder for a new chat, from `folder`.
pub fn folder_request(folder: &Path) -> Pick {
    titled_folder_request(folder, nova_brain::words::composer::commands::folder())
}

/// A folder chooser called `title` (the project page's: «Папка проекта»).
pub fn titled_folder_request(folder: &Path, title: &str) -> Pick {
    Pick {
        mode: Mode::Open,
        title: title.into(),
        accept: Some(w::choose().into()),
        folders: true,
        folder: Some(folder.to_path_buf()),
        ..Pick::default()
    }
}

pub fn request(folder: &Path) -> Pick {
    Pick {
        mode: Mode::Open,
        title: crate::words::access::attach().into(),
        accept: Some(w::attach().into()),
        multiple: true,
        folder: Some(folder.to_path_buf()),
        ..Pick::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_pick::Mode;

    #[test]
    fn the_paperclip_asks_for_files_and_the_chip_for_a_folder() {
        let files = request(Path::new("/home/u/p"));
        assert_eq!(files.mode, Mode::Open);
        assert!(files.multiple && !files.folders, "several files");
        assert_eq!(files.folder.as_deref(), Some(Path::new("/home/u/p")), "from the chat's folder");
        let folder = folder_request(Path::new("/home/u"));
        assert!(folder.folders && !folder.multiple);
    }
}
