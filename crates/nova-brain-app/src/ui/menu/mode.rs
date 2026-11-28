// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The mode chip's menu, as Claude Code's «Permissions»: «Разрешения · этот
//! чат», then each permission mode the chat's CLI offers
//! (`CliAdapter::modes`) as its name over what it does, in Claude Code's
//! order (`Autonomy::MENU`), ✓ on the one in force. A pick counts at once
//! for a running agent when its CLI can switch (`Control::Mode`), else from
//! its next start.

use crate::words::talk as w;
use super::Line;
use crate::ui::BrainAction;
use nova_brain::{Autonomy, BrainApp};

pub(super) fn lines(app: &BrainApp) -> Vec<Line> {
    let offered = app.menu_provider().adapter().map_or(&Autonomy::ALL[..], |a| a.modes());
    let now = app.chosen_autonomy();
    let mut out = vec![Line::Caption(w::permissions_caption().into())];
    out.extend(Autonomy::MENU.iter().filter(|m| offered.contains(m)).map(|&mode| Line::Two {
        text: label(mode).into(),
        sub: does(mode).into(),
        action: BrainAction::PickAutonomy(mode),
        on: mode == now,
    }));
    out
}

/// A permission mode's name, on its chip and in the menu.
pub(crate) fn label(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Ask => w::ask(),
        Autonomy::AcceptEdits => w::accept_edits(),
        Autonomy::Plan => w::plan(),
        Autonomy::Reviewed => w::reviewed(),
        Autonomy::Auto => w::auto(),
    }
}

/// What the mode lets the agent do, under its name.
fn does(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Reviewed => w::reviewed_does(),
        Autonomy::Ask => w::ask_does(),
        Autonomy::AcceptEdits => w::accept_edits_does(),
        Autonomy::Plan => w::plan_does(),
        Autonomy::Auto => w::auto_does(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::{NewChat, Provider};
    use std::sync::Arc;

    #[test]
    fn the_modes_come_in_claude_codes_order_with_a_tick_on_the_one_in_force() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Plan, cwd: "/".into(), profile: None };
        let a = BrainApp::new("/nonexistent/nova-brain-mode.sock".into(), chat, Arc::new(|| {}));
        let shown = lines(&a);
        let names: Vec<&str> = shown.iter().filter_map(|l| if let Line::Two { text, .. } = l { Some(text.as_str()) } else { None }).collect();
        assert_eq!(names, [w::reviewed(), w::ask(), w::accept_edits(), w::plan(), w::auto()]);
        let on: Vec<_> = shown.iter().filter_map(|l| if let Line::Two { action, on: true, .. } = l { Some(action.clone()) } else { None }).collect();
        assert_eq!(on, [BrainAction::PickAutonomy(Autonomy::Plan)]);
    }
}
