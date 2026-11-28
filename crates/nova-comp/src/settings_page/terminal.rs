// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Терминал: the font, size, cursor and spacing of new windows
//! (`crate::programs::term_look`).

use super::Page;
use crate::state::NovaState;
use nova_shell_ui::settings::TerminalAction;
use nova_settings::SectionModel;

pub(super) struct Terminal;

impl Page for Terminal {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        state.settings.terminal().model(state.shell.term_fonts().list()).into()
    }
    /// The installed monospace fonts, asked for once.
    fn shown(&self, state: &mut NovaState) {
        state.terminal_fonts_wanted();
    }
}

pub(super) fn act(state: &mut NovaState, a: TerminalAction) {
    let TerminalAction::Choose(choice, i) = a;
    state.set_terminal(choice, i);
}
