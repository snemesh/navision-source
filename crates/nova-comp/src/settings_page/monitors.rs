// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Мониторы: the monitors as pictures, the one shown, its modes
//! on trial, variable refresh (`crate::outputs`), and the control centre's
//! brightness and night mode, which change here the way they do there.

use super::Page;
use crate::outputs::page as out;
use crate::state::NovaState;
use crate::system::Holder;
use nova_settings::SectionModel;
use nova_shell_ui::settings::{MonitorAction, MonitorsModel};
use nova_system::Part;

pub(super) struct Monitors;

impl Page for Monitors {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        let monitors = state.monitors();
        // The dock's monitor is the primary one; with one head it is that one.
        let heads = state.wm.heads();
        let primary = heads.iter().find(|h| h.dock || heads.len() == 1).map(|h| h.output.name());
        let mut shown = state.settings_monitor(&monitors).and_then(|i| out::page(&monitors, i, state.trial_shown(&monitors[i].output), primary.as_deref()));
        if let Some(p) = &mut shown {
            p.wallpaper = state.shell.theme().wallpaper_index(state.settings.wallpaper());
            p.menu = state.monitor_menu();
        }
        // As the control centre shows it: NovaOS's own dimming where no monitor answers DDC/CI.
        let system = state.system_view();
        MonitorsModel {
            displays: shown,
            brightness: system.brightness.ready().map(|b| b.percent),
            brightness_ddc: matches!(state.system.state().brightness, Part::Ready(_)),
            night: state.settings.night(),
        }
        .into()
    }

    /// The brightness a monitor has over DDC/CI is nova-sysd's to tell.
    fn shown(&self, state: &mut NovaState) {
        state.system_hold(Holder::Monitors, true);
    }

    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.set_monitor_menu(None);
        state.system_hold(Holder::Monitors, false);
    }
}

pub(super) fn act(state: &mut NovaState, a: MonitorAction) {
    // A choice closes the menu it was made in.
    if !matches!(a, MonitorAction::Menu(_)) {
        state.set_monitor_menu(None);
    }
    match a {
        MonitorAction::Monitor(i) => state.choose_monitor(i),
        MonitorAction::Resolution(i) => state.settings_monitor_click(|m| out::size_change(m, i)),
        MonitorAction::Refresh(i) => state.settings_monitor_click(|m| out::refresh_change(m, i)),
        MonitorAction::Scale(i) => state.settings_monitor_click(|m| out::scale_change(m, i)),
        MonitorAction::Keep => state.keep_output_mode(),
        MonitorAction::Flip => state.flip_output_mode(),
        MonitorAction::Revert => state.revert_output_mode(),
        MonitorAction::Menu(menu) => {
            let open = state.monitor_menu() != Some(menu);
            state.set_monitor_menu(open.then_some(menu));
        }
        MonitorAction::CloseMenu => {}
        MonitorAction::Night(on) => state.set_night(on),
    }
}
