// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The chips a task of the dispatcher has in its chat's header, as the
//! prototype's: its schedule («↻ Каждый час», «На паузе»), «Запустить
//! сейчас» while it repeats, and the pencil that opens its settings at the
//! right. A chat that does not repeat has «Повторять» in their place (any
//! chat can be made to repeat).

use crate::words::repeat as w;
use super::{press, ID};
use crate::ui::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon};

/// Between the chips.
const GAP: f32 = 6.0;

/// The chips at the right of the header `r`, from `right` leftwards and
/// no further than `left`; returns where they start (`right` when the chat
/// is no task). In a narrow window a chip with words is its icon alone,
/// and one with no room even so is left out, rather than drawn past the
/// window's edge: the task's panel has all of them.
pub(crate) fn chips(b: &mut B, app: &BrainApp, r: RectF, left: f32, right: f32, m: &mut dyn Measure) -> f32 {
    let Some(s) = app.shown_task() else { return right };
    let y = r.y + (r.h - Size::S.height()) / 2.0;
    let mut x = right;
    let mut put = |b: &mut B, tag: &str, button: Button, action: BrainAction, m: &mut dyn Measure| {
        // The same chip without its words: every one of them has an icon or is one.
        let short = button.icon.map(|icon| Button::new("", Size::S).icon(icon));
        let Some(fits) = [Some(button), short].into_iter().flatten().find(|c| x - c.width(m) >= left) else { return };
        x -= fits.width(m);
        b.button(tag, x, y, fits, action, m);
        x -= GAP;
    };
    // A chat that never repeated has «Повторять» alone: it opens the panel at its choice.
    if s.repeat.is_none() && s.parent.is_none() {
        put(b, "head-repeat", Button::new(w::repeat(), Size::S).icon(Icon::Restart), press("open:every"), m);
        return x - 8.0;
    }
    put(b, "head-task-edit", Button::new("", Size::S).icon(Icon::Edit), BrainAction::TogglePane(ID), m);
    match &s.repeat {
        Some(rep) => {
            if !rep.paused {
                put(b, "head-run-now", Button::new(w::run_now(), Size::S), press("run"), m);
            }
            let icon = if rep.every == nova_brain::repeat::Every::Event { Icon::Bolt } else { Icon::Restart };
            put(b, "head-repeat", Button::new(&chip(rep), Size::S).icon(icon), press("chip"), m);
        }
        None => put(b, "head-repeat", Button::new(w::repeat(), Size::S).icon(Icon::Restart), press("open:every"), m),
    }
    x - 8.0
}

/// What the schedule's chip says: «Пауза», «По событию» (which ones, the
/// panel says) or the schedule («Каждый день в 03:00»).
pub(crate) fn chip(rep: &nova_brain::repeat::Repeat) -> String {
    if rep.paused {
        w::paused().to_string()
    } else if rep.every == nova_brain::repeat::Every::Event {
        rep.every.said()
    } else {
        rep.said()
    }
}
