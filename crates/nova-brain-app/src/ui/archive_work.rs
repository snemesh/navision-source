// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The card before archiving work ([`nova_brain::archive_work`]): over any
//! page, where the «×» or «В архив» that opened it was — «Под ним работают
//! 3 задачи. Убрать в архив вместе с ними?», what goes and who works, then
//! «Оставить» and «В архив». A press beside it, «Оставить» or Esc leaves
//! everything as it was; Enter does not archive.

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::words::archive as w;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// What a press on the card does.
#[derive(Debug, Clone, PartialEq)]
pub enum ArchiveAct {
    /// «В архив»: the tree goes, its work with it.
    Confirm,
    /// «Оставить», or a press beside the card.
    Keep,
    /// A press on the card's own ground: nothing.
    Card,
}

/// Where the card stands when no press placed it (the service asked).
const OVER_BODY: (f32, f32) = (80.0, 80.0);

/// The card, while the archive of work is asked.
pub(super) fn card(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(a) = app.archive_asking() else { return };
    let question = a.question();
    let c = super::confirm::Confirm {
        question: &question,
        lines: a.lines(),
        warn: None,
        note: None,
        at: a.at.unwrap_or(OVER_BODY),
        go: (w::archive(), Icon::Close, false, "archive-work-go", BrainAction::ArchiveWork(ArchiveAct::Confirm)),
        no: (w::keep(), "archive-work-keep", BrainAction::ArchiveWork(ArchiveAct::Keep)),
        card: BrainAction::ArchiveWork(ArchiveAct::Card),
        beside: BrainAction::ArchiveWork(ArchiveAct::Keep),
    };
    super::confirm::card(b, c, body, m);
}
