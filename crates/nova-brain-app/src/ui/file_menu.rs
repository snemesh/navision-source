// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A file's menu in the transcript: a right click on a link to a file in
//! an answer, on a step's card that read or changed one, or on a picture's
//! thumbnail opens it at the pointer — «Открыть» (as a click does: a
//! picture in «Разметка», a file at a line in the editor), «Показать в
//! Файлах» (selected in its folder) and «Скопировать путь».

use super::project::{pop_menu_as, Pop};
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::markdown::Link;
use nova_brain::project::Popup;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// What a press of a file's menu does.
#[derive(Debug, Clone, PartialEq)]
pub enum FileAct {
    /// As a click on it does.
    Open(Link),
    /// Selected in its folder in Files.
    Show(Link),
    /// Its full path to the clipboard.
    Copy(Link),
}

/// What a press under the pointer names as a file: a link to a path in an
/// answer or on a step's card, a picture that opens.
pub fn file_of(action: &BrainAction) -> Option<Link> {
    match action {
        BrainAction::OpenLink(link @ Link::Path { .. }) => Some(link.clone()),
        BrainAction::Open(path) => Some(Link::Path { path: path.clone(), line: None }),
        _ => None,
    }
}

/// The open file menu, kept inside `body`.
pub(super) fn file_menu(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(Popup::File { link, at }) = &app.projects.popup else { return };
    let items = vec![
        (Icon::File, crate::words::ui::open(), BrainAction::File(FileAct::Open(link.clone()))),
        (Icon::Folder, crate::words::ui::show_in_files(), BrainAction::File(FileAct::Show(link.clone()))),
        (Icon::Copy, crate::words::side::copy_path(), BrainAction::File(FileAct::Copy(link.clone()))),
    ];
    pop_menu_as(b, body, *at, items, 0, Pop::default(), m);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_links_to_paths_and_pictures() {
        let at = |p: &str, line| Some(Link::Path { path: p.into(), line });
        assert_eq!(file_of(&BrainAction::Open("/a.png".into())), at("/a.png", None));
        assert_eq!(file_of(&BrainAction::OpenLink(Link::Path { path: "src/x.rs".into(), line: Some(3) })), at("src/x.rs", Some(3)));
        assert_eq!(file_of(&BrainAction::OpenLink(Link::Url("https://x.org".into()))), None);
        assert_eq!(file_of(&BrainAction::Send), None);
    }
}
