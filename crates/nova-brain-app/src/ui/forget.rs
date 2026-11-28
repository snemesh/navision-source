// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить проект…»'s card ([`nova_brain::project::forget`]): over any
//! page, where the project's menu was — «Удалить проект «…»?», what goes,
//! what stays and who works, one line each, a red line when something
//! works, then «Отмена» and «Удалить» in red. A press beside it, «Отмена»
//! or Esc leaves it.

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::words::forget as w;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// What a press does with «Удалить проект…».
#[derive(Debug, Clone, PartialEq)]
pub enum ForgetAct {
    /// The menu's item: the card for project `.0`.
    Ask(String),
    /// «Удалить» on the card.
    Confirm,
    /// «Отмена», or a press beside the card.
    Cancel,
    /// A press on the card's own ground: nothing.
    Card,
}

/// The card, while a project's deletion is asked.
pub(super) fn card(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(f) = app.forgetting() else { return };
    let question = f.question();
    let c = super::confirm::Confirm {
        question: &question,
        lines: f.lines(),
        warn: f.warn(),
        note: None,
        at: f.at,
        go: (w::delete(), Icon::Trash, true, "forget-go", BrainAction::Forget(ForgetAct::Confirm)),
        no: (w::cancel(), "forget-no", BrainAction::Forget(ForgetAct::Cancel)),
        card: BrainAction::Forget(ForgetAct::Card),
        beside: BrainAction::Forget(ForgetAct::Cancel),
    };
    super::confirm::card(b, c, body, m);
}
