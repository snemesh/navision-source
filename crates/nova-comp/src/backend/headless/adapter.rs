// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The headless backend's side of [`Backend`]: captures finished on its
//! renderer, virtual monitors plugged in and out and changed, and the
//! virtual pointer and keyboard, and frames drawn after every dispatch.

use super::{draw, monitors, plug_virtual, Screens};
use crate::{backend::{Backend, ReadBack}, screen::capture, ipc::Plug, outputs::control::Monitor, render::Chrome, state::NovaState};
use nova_core::OutputId;
use smithay::{
    backend::renderer::gles::GlesRenderer,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::compositor::{get_parent, is_sync_subsurface},
};
use std::{cell::RefCell, rc::Rc};

pub(super) struct Adapter {
    pub screens: Rc<RefCell<Screens>>,
    pub renderer: Rc<RefCell<GlesRenderer>>,
    pub run: Rc<RefCell<draw::Run>>,
}

impl Backend for Adapter {
    /// A monitor whose frame waits for its virtual vblank is skipped, so
    /// bursts cost one frame.
    fn draw(&self, state: &mut NovaState) {
        draw::draw(&self.screens, &self.renderer, &self.run, state);
    }

    /// Captures whose read-back the GPU finished complete as soon as its
    /// fence says so.
    fn finish_captures(&self, state: &mut NovaState) {
        if let Ok(mut renderer) = self.renderer.try_borrow_mut() {
            capture::finish(&mut renderer, state);
        }
    }

    fn plug(&self, state: &mut NovaState, plug: Plug) -> Result<(), String> {
        if let Plug::Resize { name, spec } = plug {
            return monitors::resize(&mut self.screens.borrow_mut(), &self.renderer, state, &name, &spec);
        }
        plug_virtual(&mut self.renderer.borrow_mut(), &mut self.screens.borrow_mut(), state, plug)
    }

    /// After the monitor's next frame, drawn for it when nothing else is due ([`super::read_back`]).
    fn read_back(&self, _state: &mut NovaState, output: OutputId, done: ReadBack) -> Result<(), String> {
        if !self.screens.try_borrow().map_err(|_| "the monitors are busy drawing")?.list.iter().any(|s| s.id == output) {
            return Err("that output is not a virtual monitor".into());
        }
        self.run.try_borrow_mut().map_err(|_| "the monitors are busy drawing")?.read_backs.ask(output, done);
        Ok(())
    }

    fn virtual_input(&self) -> bool {
        true
    }

    fn offscreen(&self, output: OutputId, draw: &mut dyn FnMut(&mut GlesRenderer, &mut Chrome, f64)) {
        let (Ok(mut renderer), Ok(mut screens)) = (self.renderer.try_borrow_mut(), self.screens.try_borrow_mut()) else { return };
        let i = screens.list.iter().position(|s| s.id == output).unwrap_or(0);
        if let Some(screen) = screens.list.get_mut(i) {
            draw(&mut renderer, &mut screen.chrome, screen.scale);
        }
    }

    fn monitors(&self) -> Vec<Monitor> {
        monitors::list(&self.screens.borrow())
    }

    fn reconfigure(&self, state: &mut NovaState, output: &str) -> Result<(), String> {
        monitors::reconfigure(&mut self.screens.borrow_mut(), &self.renderer, state, output)
    }

    /// A window drew a new buffer: the monitors' kept scenes let go of
    /// its old content ([`crate::render::Kept::let_go`]), so the old buffer goes
    /// back to the program now and not with the next frame of 60 Hz. The
    /// commit asked that frame already, which makes the content anew.
    /// A synchronized subsurface's commit waits for its parent's: nothing
    /// changed yet.
    fn committed(&self, state: &mut NovaState, surface: &WlSurface) {
        if is_sync_subsurface(surface) {
            return;
        }
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        let Some(id) = state.wm.window_id(&root) else { return };
        let Ok(mut screens) = self.screens.try_borrow_mut() else {
            // Not while a frame draws: that frame makes the window's content anew itself.
            tracing::debug!(window = ?id, "kept scenes busy: the old buffer goes with the next frame");
            return;
        };
        for screen in &mut screens.list {
            let Some(kept) = screen.last.as_mut() else { continue };
            if !kept.let_go(&mut screen.chrome, id) {
                screen.last = None;
            }
        }
    }
}
