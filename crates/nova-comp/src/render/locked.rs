// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The locked screen of an output: the locker's surface for it, or
//! NovaOS's own lock screen ([`crate::lock`]) — the lock screen's own
//! wallpaper (the glass hills, whatever the desktop's) under the glass of
//! `nova_shell_ui::build_lock`, nothing of the desktop.

use super::{glass_blur, wallpaper::WallOf, wallpaper_elements, Chrome, Marks, NovaElement, SceneFrame};
use crate::state::NovaState;
use nova_core::{OutputId, Rect};
use nova_shell_ui::{LockButton, LockUser, LockView, Prim, Scene, ShellInput};
use std::time::Instant;
use smithay::{
    backend::renderer::{
        element::{surface::render_elements_from_surface_tree, Kind},
        gles::GlesRenderer,
    },
    utils::Scale,
};

/// The buttons of the lock and login screens.
const BUTTONS: [LockButton; 3] = [LockButton::Sleep, LockButton::Reboot, LockButton::PowerOff];

/// The frame of `output` while the session is locked.
pub(super) fn locked_frame(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64) -> SceneFrame {
    chrome.glass.begin(false, false, false);
    if !state.own_lock_shown() {
        // The locker's surface on the clear color, black — all black where it made none.
        let surface = state.wm.head(output).and_then(|h| state.lock.surface_on(&h.output));
        let elements = match surface {
            Some(surface) => render_elements_from_surface_tree(renderer, surface, (0, 0), Scale::from(scale), 1.0, Kind::Unspecified),
            None => Vec::new(),
        };
        return SceneFrame { elements, scene: Scene::default(), marks: Marks::default() };
    }
    let screen = state.wm.screen(output);
    let bare = ShellInput::bare((screen.w, screen.h), Rect::new(0.0, 0.0, screen.w, screen.h), state.shell.theme(), state.shell.mode(), state.settings.solid());
    let input = ShellInput { blur: glass_blur(state), ..bare };
    let scene = state.with_lock_view(Instant::now(), |view| nova_shell_ui::build_lock(&input, view, &mut chrome.text));
    let wallpaper = wallpaper_elements(renderer, chrome, state, output, scale, WallOf::Lock);
    let wall = wallpaper.as_ref().map_or(&[][..], |w| w.under_glass());
    let mut back: Vec<NovaElement> = Vec::new();
    let Chrome { canvas, glass, .. } = &mut *chrome;
    canvas.draw(renderer, &scene.prims, scale, &mut back, &mut |renderer, _painter, prim, back| {
        if let Prim::Backdrop { id, rect, style } = prim {
            back.extend(glass.pane(renderer, wall, back, id, (Rect::new(0.0, 0.0, screen.w, screen.h), *rect), style, scale));
        }
    });
    let drawn = back.len();
    back.reverse();
    chrome.glass.settle(drawn, 0);
    back.extend(wallpaper.into_iter().flat_map(|w| w.elements));
    SceneFrame { elements: back, scene, marks: Marks::default() }
}

impl NovaState {
    /// Calls `with` with NovaOS's own lock screen as it shows at `now`:
    /// what this screen draws, and what a client that draws it is told.
    pub fn with_lock_view<R>(&self, now: Instant, with: impl FnOnce(&LockView<'_>) -> R) -> R {
        let entry = self.lock.entry();
        let users: Vec<LockUser> = entry.people().iter().map(|p| LockUser { name: &p.name, initial: &p.initial }).collect();
        let (clock, date) = crate::top_bar::clock::now_long();
        let (shake, fade) = self.lock_field(now);
        let caps = self.seat.get_keyboard().is_some_and(|k| k.modifier_state().caps_lock);
        with(&LockView {
            users: &users,
            selected: entry.selected(),
            typed: entry.typed(),
            checking: entry.checking(),
            message: entry.message(),
            clock: &clock,
            date: &date,
            buttons: &BUTTONS,
            layout: self.shell.layout_label(),
            caps,
            caret: self.lock_caret(now),
            shake,
            fade,
            awake: self.lock_awake(now),
        })
    }
}
