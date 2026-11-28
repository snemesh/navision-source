// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Wi‑Fi: what nova-sysd says and the list shown. Joining and
//! the radio are the control centre's too (`crate::wifi_join`, `Action::System`);
//! while the section shows NovaOS searches (`crate::settings_page::pages`).

use super::Page;
use crate::state::NovaState;
use nova_shell_ui::settings::{WifiAction, WifiModel};
use nova_settings::SectionModel;

pub(super) struct Wifi;

impl Page for Wifi {
    fn model(&self, state: &NovaState, system: &nova_system::SystemState) -> SectionModel {
        WifiModel { wifi: system.wifi.clone(), list: state.shell.wifi_list() }.into()
    }
}

pub(super) fn act(state: &mut NovaState, a: WifiAction) {
    let WifiAction::List(i) = a;
    state.shell.set_wifi_list(i);
}
