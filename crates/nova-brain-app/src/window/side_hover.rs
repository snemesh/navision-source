// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which row of the sidebar is under the pointer: the sidebar lights it,
//! and the window draws anew only when the pointer passes to another row
//! (or leaves them), not on every move.

use super::all_under;
use crate::ui::sidebar::arrange::GroupAction;
use crate::ui::sidebar::history::HistoryAction;
use crate::ui::{BrainAction, BrainHit, ProjectAction};
use nova_anim::RectF;

#[derive(Debug, Default)]
pub(super) struct SideHover {
    row: Option<RectF>,
}

impl SideHover {
    /// The pointer moved to `pos` (none: it left) over `hits`: true when
    /// the row under it changed.
    pub(super) fn follow(&mut self, hits: &[BrainHit], pos: Option<(f32, f32)>) -> bool {
        // An open menu's card and the backdrop round it hide the rows under them.
        let row = pos.and_then(|p| all_under(hits, p).take_while(|h| !is_cover(&h.action)).find(|h| is_row(&h.action)).map(|h| h.rect));
        if row == self.row {
            return false;
        }
        self.row = row;
        true
    }
}

/// A menu's card or the backdrop it lays over the window.
fn is_cover(action: &BrainAction) -> bool {
    matches!(action, BrainAction::CloseMenu | BrainAction::Project(ProjectAction::Popup | ProjectAction::ClosePopup))
}

/// A whole row of the sidebar: a session, a group's head, the history's
/// line or one of its sessions, «Архив» and an archived group's head, an
/// item of the top.
fn is_row(action: &BrainAction) -> bool {
    use nova_brain::tree::Fold;
    matches!(
        action,
        BrainAction::Select(_)
            | BrainAction::Fold(Fold::Group(_) | Fold::History(_) | Fold::Hidden)
            | BrainAction::Group(GroupAction::Show(_))
            | BrainAction::History(HistoryAction::Resume(_))
            | BrainAction::Cloud(crate::ui::cloud::CloudAction::Open(_))
            | BrainAction::Search
            | BrainAction::Dispatcher
            | BrainAction::Project(ProjectAction::New)
    ) || matches!(action, BrainAction::Pane(id, what) if *id == crate::ui::CHANGES && what.starts_with("line:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(x: f32, y: f32, w: f32, h: f32, action: BrainAction) -> BrainHit {
        BrainHit { rect: RectF::new(x, y, w, h), action, glass: false }
    }

    #[test]
    fn it_draws_anew_only_when_the_row_changes() {
        // Topmost first, as the window keeps them.
        let hits = [
            hit(200.0, 0.0, 20.0, 30.0, BrainAction::Close(1)),
            hit(0.0, 0.0, 240.0, 30.0, BrainAction::Select(1)),
            hit(0.0, 30.0, 240.0, 30.0, BrainAction::Select(2)),
            hit(0.0, 0.0, 272.0, 600.0, BrainAction::Sidebar),
        ];
        let mut h = SideHover::default();
        assert!(h.follow(&hits, Some((10.0, 10.0))), "onto a row");
        assert!(!h.follow(&hits, Some((100.0, 20.0))), "along the same row");
        assert!(!h.follow(&hits, Some((205.0, 10.0))), "its × is still its row");
        assert!(h.follow(&hits, Some((10.0, 40.0))), "the next row");
        assert!(h.follow(&hits, Some((250.0, 300.0))), "off the rows");
        assert!(!h.follow(&hits, None), "nothing lit to put out");
    }

    #[test]
    fn no_row_is_lit_under_an_open_menu() {
        let hits = [
            hit(100.0, 0.0, 200.0, 60.0, BrainAction::Project(ProjectAction::Popup)),
            hit(0.0, 0.0, 1000.0, 700.0, BrainAction::Project(ProjectAction::ClosePopup)),
            hit(0.0, 0.0, 240.0, 30.0, BrainAction::Select(1)),
            hit(0.0, 30.0, 240.0, 30.0, BrainAction::Select(2)),
        ];
        let mut h = SideHover::default();
        assert!(!h.follow(&hits, Some((150.0, 10.0))), "the menu over the row");
        assert!(!h.follow(&hits, Some((10.0, 40.0))), "the backdrop beside it");
    }
}
