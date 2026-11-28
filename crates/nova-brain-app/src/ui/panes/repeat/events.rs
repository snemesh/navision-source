// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The events a task runs by, in «Расписание» when it repeats «По событию
//! GitHub» ([`nova_brain::repeat::triggers`]): a row with a switch for
//! each — CI failed on main, a new PR, an issue labelled bug — as the
//! system's Settings switch what may be on at once.

use super::list::Group;
use super::{press, B};
use nova_app::Measure;
use nova_brain::repeat::{triggers, Repeat, Trigger};
use nova_paint::Icon;

/// The rows of `rep`'s events, in group `g`.
pub(super) fn rows(g: &mut Group, b: &mut B, rep: &Repeat, m: &mut dyn Measure) {
    let a = b.theme.accent.clone();
    for (i, trigger) in triggers().into_iter().enumerate() {
        let (icon, colors) = match trigger {
            Trigger::CiFailed => (Icon::Alert, a.peach),
            Trigger::PullOpened => (Icon::Worktree, a.sky),
            _ => (Icon::Shield, a.mint),
        };
        let on = rep.on.contains(&trigger);
        g.switch(b, &format!("rp-on-{i}"), icon, colors, &trigger.said(), on, press(format!("on:{i}")), m);
    }
}
