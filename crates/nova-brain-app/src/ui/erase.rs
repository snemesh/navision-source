// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить навсегда»'s card ([`nova_brain::erase`]): over any page, where
//! the press that opened it was — «Удалить «…» навсегда?», what will go,
//! one line each, «Вернуть будет нельзя.», then «Отмена» and «Удалить
//! навсегда» in red. A press beside it, «Отмена» or Esc leaves it.

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::words::erase as w;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// What a press does with «Удалить навсегда».
#[derive(Debug, Clone, PartialEq)]
pub enum EraseAct {
    /// The first press: the card for chat `.0`.
    Ask(u64),
    /// «Удалить навсегда» on the card: the second press.
    Confirm,
    /// «Отмена», or a press beside the card.
    Cancel,
    /// A press on the card's own ground: nothing.
    Card,
}

/// The card, when a deletion is being asked.
pub(super) fn card(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(a) = app.erasing() else { return };
    let question = w::ask(&a.title);
    let c = super::confirm::Confirm {
        question: &question,
        lines: a.lines(),
        warn: Some(w::no_undo()),
        note: None,
        at: a.at,
        go: (w::delete(), Icon::Trash, true, "erase-go", BrainAction::Erase(EraseAct::Confirm)),
        no: (w::cancel(), "erase-no", BrainAction::Erase(EraseAct::Cancel)),
        card: BrainAction::Erase(EraseAct::Card),
        beside: BrainAction::Erase(EraseAct::Cancel),
    };
    super::confirm::card(b, c, body, m);
}
