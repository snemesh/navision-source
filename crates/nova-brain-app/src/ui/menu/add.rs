// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menu of the composer's «+», as Claude Code's «Add files or photos ·
//! Slash commands»: files to attach (the chooser), the commands (types «/»)
//! and a file of the chat's folder (types «@»), each with the key that does
//! the same in the field — and an element of the «Превью» page, picked
//! with a click (the pane may be closed: a window halved beside the page
//! has no room for it).

use crate::words::ui as w;
use super::{item, Line};
use crate::ui::{panes::preview, BrainAction};
use nova_brain::BrainApp;

pub(super) fn lines(app: &BrainApp) -> Vec<Line> {
    let pick = if app.picking() { w::preview_pick_cancel() } else { w::pick_on_page() };
    vec![
        item(w::attach_files(), BrainAction::Attach, false),
        item(pick, BrainAction::Pane(preview::ID, "pick".into()), false),
        Line::Keyed { text: w::commands().into(), key: "/", action: BrainAction::Begin("/") },
        Line::Keyed { text: w::chat_file().into(), key: "@", action: BrainAction::Begin("@") },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plus_offers_files_an_element_of_the_page_commands_and_a_file_of_the_folder() {
        let actions: Vec<BrainAction> = lines(&crate::ui::tests::app())
            .into_iter()
            .filter_map(|l| match l {
                Line::Item { action, .. } | Line::Keyed { action, .. } => Some(action),
                _ => None,
            })
            .collect();
        let pick = BrainAction::Pane(preview::ID, "pick".into());
        assert_eq!(actions, [BrainAction::Attach, pick, BrainAction::Begin("/"), BrainAction::Begin("@")]);
    }
}
