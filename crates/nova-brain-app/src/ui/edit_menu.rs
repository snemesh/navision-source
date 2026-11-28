// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menu a right click on text opens, as macOS's: «Копировать» and
//! «Выделить всё» over the transcript and any words on screen, and in a
//! text field «Вырезать» and «Вставить» too. What each does is the
//! window's (`window::edit_menu`): the same as ⌘X ⌘C ⌘V ⌘A there.

use super::project::{pop_menu_as, Pop};
use super::{BrainAction, B};
use crate::words::ui as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::Popup;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// What a press of the menu does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditAct {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl EditAct {
    /// Its row's words.
    pub fn label(self) -> &'static str {
        match self {
            EditAct::Cut => w::cut(),
            EditAct::Copy => w::copy(),
            EditAct::Paste => w::paste(),
            EditAct::SelectAll => w::select_all(),
        }
    }

    /// Its rows: a field's four, else copying and selecting.
    pub fn of(field: bool) -> &'static [EditAct] {
        if field {
            &[EditAct::Cut, EditAct::Copy, EditAct::Paste, EditAct::SelectAll]
        } else {
            &[EditAct::Copy, EditAct::SelectAll]
        }
    }

    fn icon(self) -> Icon {
        match self {
            EditAct::Cut => Icon::Eraser,
            EditAct::Copy => Icon::Copy,
            EditAct::Paste => Icon::File,
            EditAct::SelectAll => Icon::List,
        }
    }
}

/// The open menu, kept inside `body`.
pub(super) fn edit_menu(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(Popup::Edit { at, field }) = app.projects.popup else { return };
    let items = EditAct::of(field).iter().map(|&a| (a.icon(), a.label(), BrainAction::Edit(a))).collect();
    pop_menu_as(b, body, at, items, 0, Pop::default(), m);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_cuts_and_pastes_the_rest_only_copies() {
        assert_eq!(EditAct::of(true), [EditAct::Cut, EditAct::Copy, EditAct::Paste, EditAct::SelectAll]);
        assert_eq!(EditAct::of(false), [EditAct::Copy, EditAct::SelectAll]);
        assert_eq!(EditAct::Copy.label(), w::copy());
    }
}
