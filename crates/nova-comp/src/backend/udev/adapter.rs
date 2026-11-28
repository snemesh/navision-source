// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The udev backend's side of [`Backend`]: frames paced by each monitor's
//! vblank, captures finished on its renderer, real monitors told and changed.

use super::{draw, heads, test_monitor, Udev};
use crate::{backend::{Backend, ReadBack}, screen::capture, outputs::control::Monitor, render::Chrome, state::NovaState};
use nova_core::OutputId;
use smithay::backend::renderer::gles::GlesRenderer;
use std::{cell::RefCell, rc::Rc};

pub(super) struct Adapter(pub Rc<RefCell<Udev>>);

impl Backend for Adapter {
    /// A monitor whose frame is queued is skipped, so bursts cost one frame.
    fn draw(&self, state: &mut NovaState) {
        draw::render(&self.0, state);
    }

    /// Captures whose read-back the GPU finished complete as soon as its
    /// fence says so, without waiting for a frame.
    fn finish_captures(&self, state: &mut NovaState) {
        if let Ok(mut d) = self.0.try_borrow_mut() {
            capture::finish(&mut d.renderer, state);
        }
    }

    /// A test monitor's pointer and keyboard are the control socket's.
    fn virtual_input(&self) -> bool {
        self.0.try_borrow().is_ok_and(|d| d.test)
    }

    /// Read at once while no frame is queued on the monitor, else as
    /// soon as the queued one lands (its vblank, `super::init`).
    fn read_back(&self, state: &mut NovaState, output: OutputId, done: ReadBack) -> Result<(), String> {
        let mut d = self.0.try_borrow_mut().map_err(|_| "the monitors are busy drawing")?;
        if !d.test {
            return Err("only a test monitor (nova-comp --drm) reads back what its planes show: a monitor's display has no writeback".into());
        }
        let gpu = d.heads.iter().find(|h| h.id == output).ok_or("that output is not lit")?.gpu;
        let fd = d.gpu(gpu).ok_or("that output's device is gone")?.fd.clone();
        let head = d.heads.iter_mut().find(|h| h.id == output).ok_or("that output is not lit")?;
        if head.frame.pending {
            head.read_backs.push(done);
            return Ok(());
        }
        let crtc = head.crtc;
        drop(d);
        done(state, test_monitor::read_back(&fd, crtc));
        Ok(())
    }

    fn monitors(&self) -> Vec<Monitor> {
        heads::monitors(&self.0)
    }

    fn reconfigure(&self, state: &mut NovaState, output: &str) -> Result<(), String> {
        heads::reconfigure(&self.0, state, output)
    }

    fn leave_on_screen(&self) {
        if heads::leave(&self.0) {
            // Never dropped: its drop would turn the monitors off and give
            // up the GPU. The holder closes the file after the next
            // compositor opens its own, and all of it goes then.
            std::mem::forget(self.0.clone());
        }
    }

    fn offscreen(&self, output: OutputId, draw: &mut dyn FnMut(&mut GlesRenderer, &mut Chrome, f64)) {
        let Ok(mut d) = self.0.try_borrow_mut() else { return };
        let d = &mut *d;
        if !d.active {
            return;
        }
        let i = d.heads.iter().position(|h| h.id == output).unwrap_or(0);
        if let Some(head) = d.heads.get_mut(i) {
            draw(&mut d.renderer, &mut head.chrome, head.scale);
        }
    }
}
