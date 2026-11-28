// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Сочетания: the keymap in effect, as names and keycaps.

use super::Page;
use crate::state::NovaState;
use nova_shell_ui::settings::ShortcutsModel;
use nova_settings::SectionModel;

pub(super) struct Shortcuts;

impl Page for Shortcuts {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        let trigger = nova_words::keys::caption(&state.settings.voice_trigger().label(), state.mac_layout()).into_owned();
        ShortcutsModel { shortcuts: state.input.keymap().rows(state.mac_layout(), &trigger) }.into()
    }
}
