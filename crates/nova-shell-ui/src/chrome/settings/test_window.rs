// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tests only: the Settings window laid out on a screen, as the panel
//! inside the compositor was (52vw × 64vh, 96 px from the top, the window
//! plate «settings» and two controls), around the same body the Settings
//! app draws ([`super::frame::body`]). The pages' tests check their rows
//! fit such a window on small screens.

use super::*;
use super::frame::body;

/// The height Клавиатура, the tallest section, takes under the header:
/// two rows with segments under their text, one beside, the row to its
/// shortcuts, and two groups of two switches.
fn tallest() -> f32 {
    let below = row::H_SUB + row::BELOW_GAP + Size::M.height() + row::BELOW_PAD;
    let switches = row::GROUP_GAP + row::HEAD.0 + row::HEAD.1 + 2.0 * row::H_SUB;
    2.0 * below + row::H_SUB + row::H + 2.0 * switches
}

pub(in crate::chrome) fn test_window(c: &mut Ctx, v: &SettingsView, m: &mut dyn Measure) {
    let (ow, oh) = c.input.output;
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode);
    // An invisible layer: a click outside the window closes Settings.
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: SettingsAction::Close.into() });

    // Window: 52vw × 64vh, 96 px from the top, and tall enough for every
    // row of its sidebar and for its tallest section where the screen
    // allows: one height for all sections.
    let w = (ow * 0.52).round().clamp(640.0_f32.min(ow - 24.0), ow - 24.0);
    let rows = super::sidebar::height();
    let head = set::TITLEBAR + set::CONTENT_GAP;
    let h = (oh * 0.64).round().max(rows).max(head + tallest() + set::PAD_BOTTOM).clamp(420.0_f32.min(oh - 140.0), oh - 140.0);
    let win = RectF::new(((ow - w) / 2.0).round(), 96.0, w, h);
    c.frost_under("settings", win, theme.radius.outer);
    c.shadows("settings-shadow", win, theme.radius.outer, &window_drops(p, true));
    let fill = if c.input.solid { p.solid_window } else { p.window };
    let fill = c.frosted(fill);
    c.plate("settings", win, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(theme.radius.outer, fill, fill) });
    c.hits.push(Hit { rect: win, action: Action::Noop });

    // Window controls, centred in the title band.
    let control = theme.shell.window_control;
    let cy = win.y + (set::TITLEBAR - control) / 2.0;
    let close = RectF::new(win.x + win.w - 12.0 - control, cy, control, control);
    let max = RectF::new(close.x - 6.0 - control, cy, control, control);
    body(c, v, win, max.x - 16.0, Scrolls::default(), m);
    for (rect, icon, name) in [(max, Icon::Max, "max"), (close, Icon::Close, "close")] {
        c.raised(format!("settings-{name}"), rect, c.chip(control / 2.0), &c.chip_drops());
        c.icon(RectF::new(rect.x + 7.0, rect.y + 7.0, 14.0, 14.0), icon, c.text_color().with_alpha(0.75));
    }
    c.hits.push(Hit { rect: max, action: Action::Noop });
    c.hits.push(Hit { rect: close, action: SettingsAction::Close.into() });
}

