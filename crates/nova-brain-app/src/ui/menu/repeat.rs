// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new chat's «Повторять»: how often it will repeat, each choice with
//! its pastel squircle (the settings panel's, `panes::repeat`), a tick on
//! the one chosen. With one chosen the chat starts as a task of the
//! dispatcher; «Не повторять» is an ordinary chat.

use crate::words::repeat as w;
use super::Line;
use crate::ui::panes::repeat::{badge, ID};
use crate::ui::BrainAction;
use nova_brain::repeat::everies;
use nova_brain::BrainApp;

pub(super) fn lines(app: &BrainApp) -> Vec<Line> {
    let mut out = vec![Line::Caption(w::new_task_caption().into())];
    for (i, (text, sub, every)) in everies(None).into_iter().enumerate() {
        let (icon, pastel) = badge(every);
        out.push(Line::Badged { text: text.into(), sub, icon, pastel, action: BrainAction::Pane(ID, format!("new:{i}")), on: app.repeat.new == every });
    }
    out.push(Line::Why(w::new_task_why().into()));
    out
}
