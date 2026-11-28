// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menu of «Архивировать завершённые» over the sidebar
//! ([`nova_brain::tidy`]): the service's list of a project's finished
//! tasks as rows, and one button that archives them.

use super::project::{pop_menu_as, Pop};
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::Popup;
use nova_brain::tidy::Press;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// Room for a held task's row: its reason, then its title.
const WIDTH: f32 = 460.0;

/// What a press on the menu does.
#[derive(Debug, Clone, PartialEq)]
pub enum TidyAct {
    /// «Архивировать завершённые…» of a project.
    Finished(String),
    /// A row of the report.
    Press(Press),
    /// A row that only says something: the menu stays.
    Info(String),
}

/// The open report, kept inside `body`.
pub(super) fn tidy_menu(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(Popup::Tidy { at, .. }) = app.projects.popup else { return };
    let lines = app.tidy_lines_fitting(super::project::rows_in(body.h));
    let items = lines
        .iter()
        .map(|l| match &l.press {
            Some(press) => (Icon::Trash, l.text.as_str(), BrainAction::Tidy(TidyAct::Press(press.clone()))),
            None => (Icon::List, l.text.as_str(), BrainAction::Tidy(TidyAct::Info(l.text.clone()))),
        })
        .collect();
    pop_menu_as(b, body, at, items, 0, Pop { width: Some(WIDTH.min(body.w - 16.0)), ..Pop::default() }, m);
}
