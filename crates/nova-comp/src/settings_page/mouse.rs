// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Мышь и трекпад: its switches, which `crate::settings::apply`
//! turns over (`Action::Toggle`), and its speeds ([`crate::input::pointer`]).

use super::Page;
use crate::state::NovaState;
use nova_shell_ui::settings::MouseModel;
use nova_settings::SectionModel;

pub(super) struct Mouse;

impl Page for Mouse {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        let p = &state.settings.pointer();
        MouseModel {
            natural_scroll: state.settings.natural_scroll(),
            pointer_speed: p.speed_slider(),
            scroll_speed: p.scroll_slider(),
            acceleration: p.acceleration,
            tap_to_click: p.tap_to_click,
            two_finger_click: p.two_finger_click,
            typing_rests_trackpad: p.typing_rests_trackpad,
        }
        .into()
    }
}
