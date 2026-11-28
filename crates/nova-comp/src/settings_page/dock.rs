// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Стол и Док: when the dock shows, how full the top bar is,
//! the icons growing under the pointer, the music capsule, tiling of new
//! windows, how desktops switch, how each desktop tiles and Claude's shared chats.

use super::Page;
use crate::chrome::dock_bar::{BarMode, DockMode};
use crate::state::NovaState;
use crate::windows::desk_slide::Look;
use nova_core::{layout::LAYOUTS, Params, Tiling};
use nova_settings::{DeskTile, LayoutName, SectionModel};
use nova_shell_ui::settings::{DockAction, DockModel};

pub(super) struct Dock;

impl Page for Dock {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        DockModel {
            dock: state.settings.dock().index(),
            bar: state.settings.bar().index(),
            music_bar: state.settings.music_bar(),
            autotile: state.settings.autotile(),
            claude_shared_sessions: state.settings.claude_shared_sessions(),
            magnify: state.settings.magnify().on,
            magnify_size: state.settings.magnify().size,
            desk_look: Look::ALL.iter().position(|&l| l == state.settings.desk_look()).unwrap_or(0),
            layouts: layouts(),
            desks: desks(state.wm.desktop()),
            menu: state.shell.tile_menu(),
        }
        .into()
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.shell.set_tile_menu(None);
    }
}

/// Every layout NovaOS knows, as the page names them.
fn layouts() -> Vec<LayoutName> {
    LAYOUTS.iter().map(|l| LayoutName { id: l.id().into(), title: l.title().into(), masters: l.reads().masters, ratio: l.reads().ratio }).collect()
}

/// How each desktop of the monitor the user works on tiles.
fn desks(d: &nova_core::Desktop) -> Vec<DeskTile> {
    let Some(o) = d.output(d.active_output()) else { return Vec::new() };
    (0..d.workspace_count())
        .map(|i| {
            let t = o.tiling(i);
            DeskTile {
                layout: LAYOUTS.iter().position(|l| l.id() == t.layout.id()).unwrap_or(0),
                masters: t.params.masters,
                ratio: (t.params.ratio * 100.0).round().clamp(0.0, 100.0) as u8,
                tiled: o.tiled_on(i),
            }
        })
        .collect()
}

/// Desktop `desk` (on every monitor) tiles as `change` makes its tiling now.
fn retile(state: &mut NovaState, desk: usize, change: impl FnOnce(&mut Tiling)) {
    let d = state.wm.desktop();
    let Some(o) = d.output(d.active_output()) else { return };
    let mut t = o.tiling(desk);
    change(&mut t);
    let fx = state.wm.desktop_mut().retile(desk, t);
    state.run_effects(fx);
}

pub(super) fn act(state: &mut NovaState, a: DockAction) {
    // A choice closes the menu it was made in.
    if !matches!(a, DockAction::Menu(..)) {
        state.shell.set_tile_menu(None);
    }
    match a {
        DockAction::Dock(i) => state.set_dock(DockMode::at(i)),
        DockAction::Bar(i) => state.set_bar(BarMode::at(i)),
        DockAction::Menu(desk, menu) => {
            let open = state.shell.tile_menu() != Some((desk, menu));
            state.shell.set_tile_menu(open.then_some((desk, menu)));
        }
        DockAction::CloseMenu => {}
        DockAction::Layout(desk, i) => {
            if let Some(&layout) = LAYOUTS.get(i) {
                retile(state, desk, |t| t.layout = layout);
            }
        }
        DockAction::Masters(desk, n) => retile(state, desk, |t| t.params.masters = n.min(Params::MAX_MASTERS)),
        DockAction::Ratio(desk, r) => retile(state, desk, |t| t.params.ratio = f32::from(r) / 100.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::{LayoutConfig, Rect};

    #[test]
    fn the_page_names_every_layout_and_each_desktop_as_it_tiles() {
        let names = layouts();
        assert_eq!(names.len(), LAYOUTS.len());
        assert!(names.iter().any(|l| l.id == "master" && l.masters && l.ratio));
        assert!(names.iter().any(|l| l.id == "monocle" && !l.masters && !l.ratio));
        let a = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let mut d = nova_core::Desktop::new(LayoutConfig { work_area: a, screen: a, gap: 10.0, min_size: (320.0, 200.0) }, 3);
        d.retile(1, Tiling::named("centered", Params { masters: 2, ratio: 0.6 }).unwrap());
        let desks = desks(&d);
        assert_eq!(desks.len(), 3);
        assert_eq!(desks[1], DeskTile { layout: LAYOUTS.iter().position(|l| l.id() == "centered").unwrap(), masters: 2, ratio: 60, tiled: false });
        assert_eq!(desks[0].layout, 0, "the default: columns");
    }
}
