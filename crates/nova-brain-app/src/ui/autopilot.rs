// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's «Автопилот» ([`nova_brain::autopilot`]): its button in
//! the chat's header, lit while on, and the card that tells what is handed
//! over before it turns on — «Включить Автопилот?», one line per thing the
//! dispatcher will decide, what stays the user's, then «Отмена» and
//! «Включить». A press beside it, «Отмена» or Esc leaves it off.

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::words::autopilot as w;
use nova_brain::{BrainApp, SessionInfo};
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint};

/// What a press does with the autopilot.
#[derive(Debug, Clone, PartialEq)]
pub enum AutopilotAct {
    /// The header's button of dispatcher `.0`: on, it turns off at once;
    /// off, the card asks first.
    Press(u64),
    /// «Включить» on the card.
    Confirm,
    /// «Отмена», or a press beside the card.
    Cancel,
    /// A press on the card's own ground: nothing.
    Card,
}

/// The header's button of dispatcher `d`, its right edge at `right` in
/// row `r`: where its left edge is.
pub(super) fn button(b: &mut B, d: &SessionInfo, r: RectF, right: f32, m: &mut dyn Measure) -> f32 {
    let mut button = Button::new(w::name(), Size::S).icon(Icon::Bolt);
    if d.autopilot {
        button = button.tint(Tint::Accent(b.theme.accent.warning));
    }
    let x = right - button.width(m);
    b.button("head-autopilot", x, r.y + (r.h - Size::S.height()) / 2.0, button, BrainAction::Autopilot(AutopilotAct::Press(d.id)), m);
    x
}

/// The card, when the autopilot is being turned on.
pub(super) fn card(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(a) = app.autopilot_asking() else { return };
    let c = super::confirm::Confirm {
        question: w::ask(),
        lines: nova_brain::autopilot::delegated(),
        warn: None,
        note: Some(w::kept()),
        at: a.at,
        go: (w::turn_on(), Icon::Bolt, false, "autopilot-go", BrainAction::Autopilot(AutopilotAct::Confirm)),
        no: (w::cancel(), "autopilot-no", BrainAction::Autopilot(AutopilotAct::Cancel)),
        card: BrainAction::Autopilot(AutopilotAct::Card),
        beside: BrainAction::Autopilot(AutopilotAct::Cancel),
    };
    super::confirm::card(b, c, body, m);
}
