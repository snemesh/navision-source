// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Обои: the wallpaper, its drift and the star dust.

use super::Page;
use crate::state::NovaState;
use nova_shell_ui::settings::{WallpaperAction, WallpaperModel};
use nova_settings::SectionModel;

pub(super) struct Wallpaper;

impl Page for Wallpaper {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        WallpaperModel {
            wallpaper: state.shell.theme().wallpaper_index(state.settings.wallpaper()),
            motion: state.settings.motion(),
            dust: state.settings.dust(),
            screen: state.wm.active().map_or((0.0, 0.0), |h| {
                let s = state.wm.screen(h.id);
                (s.w, s.h)
            }),
        }
        .into()
    }
}

pub(super) fn act(state: &mut NovaState, a: WallpaperAction) {
    let WallpaperAction::Pick(i) = a;
    if let Some(id) = state.shell.theme().wallpapers.get(i).map(|w| w.id.clone()) {
        state.set_wallpaper(&id);
    }
}
