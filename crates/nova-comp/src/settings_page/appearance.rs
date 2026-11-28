// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Внешний вид: the theme, the accent and the glass; and how
//! desktops switch, an action of its own that Стол и Док's page draws now
//! (agents' `{"Appearance":{"DeskLook":i}}` goes on working).

use super::Page;
use crate::state::NovaState;
use crate::windows::desk_slide::Look;
use nova_shell_ui::settings::{AppearanceAction, AppearanceModel};
use nova_settings::SectionModel;

pub(super) struct Appearance;

impl Page for Appearance {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        AppearanceModel {
            theme: state.settings.theme().index(),
            accent: state.shell.base().accent_index(&state.settings.look().accent),
            sliding: state.shell.sliding(),
            app_look: state.settings.app_look(),
            glass: Some((state.shell.theme().glass.transparency, state.shell.theme().glass.blur)),
            desk_look: Look::ALL.iter().position(|&l| l == state.settings.desk_look()).unwrap_or(0),
            solid: state.settings.solid(),
        }
        .into()
    }
}

pub(super) fn act(state: &mut NovaState, a: AppearanceAction) {
    match a {
        AppearanceAction::Theme(i) => state.set_theme(crate::settings::ThemeChoice::ALL[i.min(2)]),
        AppearanceAction::Accent(i) => state.set_accent(i),
        AppearanceAction::DeskLook(i) => {
            if let Some(&look) = Look::ALL.get(i) {
                state.settings.set_desk_look(look);
                state.settings.save();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desk_looks_are_named_as_settings_keeps_them() {
        let names: Vec<String> = Look::ALL.iter().map(|l| serde_json::to_value(l).unwrap().as_str().unwrap().to_string()).collect();
        assert_eq!(names, nova_settings::DESK_LOOKS, "what agents read beside desk_look");
    }
}
