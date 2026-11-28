// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What of the top bar is lit by what is open over it: a popover's icon,
//! the power button under its menu, the app's name under the window menu,
//! the right pill ringed under the control centre, the search button under
//! the command bar, a tray icon or a pin under its menu. The bar reads it
//! from what is open ([`BarLit::of`]); a Remote Navision client, which
//! draws the bar but not those menus, says it outright
//! ([`ShellInput::bar_lit`]).

use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BarLit {
    pub pop: Option<PopKind>,
    pub power: bool,
    pub window_menu: bool,
    /// The control centre is open and not closing.
    pub control: bool,
    pub command: bool,
    /// The tray icon whose own menu is open.
    pub tray: Option<u64>,
    /// The pin whose menu is open.
    pub pin: Option<usize>,
}

impl BarLit {
    /// What lights the bar of `input`: what it says, else what is open in it.
    pub fn of(input: &ShellInput<'_>) -> Self {
        if let Some(lit) = input.bar_lit {
            return lit;
        }
        BarLit {
            pop: input.pop.map(|p| p.kind),
            power: input.power.is_some(),
            window_menu: input.window_menu.is_some(),
            control: input.control.is_some_and(|v| !v.pose.is_some_and(|p| p.closing)),
            command: input.command_bar.is_some(),
            tray: input.tray_menu.as_ref().filter(|m| m.pin.is_none()).map(|m| m.item),
            pin: input.tray_menu.as_ref().and_then(|m| m.pin),
        }
    }
}
