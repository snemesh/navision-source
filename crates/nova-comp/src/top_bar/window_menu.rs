// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window menu under the top bar's app name: what it is about (the
//! focused window when it opened) and what its items do.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_core::{Command, WindowId};
use nova_shell_ui::WindowMenuItem;

pub struct WindowMenu {
    /// The window focused when it opened; none on an empty desktop.
    window: Option<WindowId>,
    /// The keycaps shown beside «Разложить окна» and Помощник.
    tile_keys: String,
    ask_keys: String,
}

impl NovaState {
    pub fn open_window_menu(&mut self) {
        self.close_control();
        self.close_pop();
        self.close_power();
        let mac = self.mac_layout();
        let keymap = self.input.keymap();
        *self.shell.window_menu_mut() = Some(WindowMenu {
            window: self.wm.desktop().focused(),
            tile_keys: keymap.caps(crate::keyboard::keymap::Action::Tile, mac),
            ask_keys: keymap.caps(crate::keyboard::keymap::Action::Assistant, mac),
        });
        self.ui_sound(nova_sound::Sound::Panel, 0);
        self.frame.redraw(Redraw::WindowMenu);
    }

    pub fn close_window_menu(&mut self) {
        if self.shell.window_menu_mut().take().is_some() {
            self.frame.redraw(Redraw::WindowMenu);
        }
    }

    /// An item was clicked: the menu closes and the item is done. A window
    /// gone since the menu opened leaves only what needs none.
    pub fn window_menu_pick(&mut self, item: WindowMenuItem) {
        let Some(menu) = self.shell.window_menu_mut().take() else { return };
        self.frame.redraw(Redraw::WindowMenu);
        let window = menu.window.filter(|&id| self.wm.desktop().window(id).is_some());
        match (item, window) {
            (WindowMenuItem::Tile, _) => self.exec(Command::ToggleTiling),
            (WindowMenuItem::Layout(i), _) => {
                if let Some(layout) = nova_core::layout::LAYOUTS.get(i) {
                    self.exec(Command::SetLayout(layout.id().into()));
                }
            }
            (WindowMenuItem::Ask, id) => {
                let about = id.map(|id| self.window_name(id)).map_or_else(|| "Помоги мне: ".to_owned(), |name| format!("Помоги с окном «{name}»: "));
                self.open_brain(&["--ask".into(), about]);
            }
            (WindowMenuItem::Maximize, Some(id)) => self.exec(Command::ToggleMaximize(id)),
            (WindowMenuItem::Close, Some(id)) => self.exec(Command::Close(id)),
            (WindowMenuItem::ToDesk(workspace), Some(id)) => self.window_to_desk(id, workspace),
            (WindowMenuItem::Pin, Some(id)) if self.window_pinned(id) => self.unpin_window(id),
            (WindowMenuItem::Pin, Some(id)) => self.pin_window(id),
            (_, None) => {}
        }
    }

    /// The window goes to another desktop of its output, and the desktop
    /// with it, as the prototype does.
    fn window_to_desk(&mut self, id: WindowId, workspace: usize) {
        if workspace >= self.wm.desktop().workspace_count() {
            return;
        }
        self.exec(Command::MoveToWorkspace { id, workspace });
        self.exec(Command::SwitchWorkspace(workspace));
        self.exec(Command::Focus(id));
        self.toast(format!("Окно перенесено на стол {}", workspace + 1));
    }

    /// «App · title», as the menu's head shows it.
    fn window_name(&self, id: WindowId) -> String {
        let app_id = self.wm.app_id(id);
        let app = nova_apps::app_name(app_id);
        let title = self.wm.desktop().window(id).map(|w| w.title.clone()).unwrap_or_default();
        match (app.is_empty(), title.is_empty() || title == app) {
            (true, true) => app_id.to_string(),
            (true, false) => title,
            (false, true) => app,
            (false, false) => format!("{app} · {title}"),
        }
    }

    /// What the shell draws of the menu.
    pub fn window_menu_view(&self) -> Option<nova_shell_ui::WindowMenuView<'_>> {
        let d = self.wm.desktop();
        self.shell.window_menu().as_ref().map(|m| nova_shell_ui::WindowMenuView {
            window: m.window,
            tile_keys: &m.tile_keys,
            ask_keys: &m.ask_keys,
            layout: d.tiling().layout.id(),
            tiled: d.is_tiled(),
            pinned: m.window.is_some_and(|id| self.window_pinned(id)),
        })
    }
}
