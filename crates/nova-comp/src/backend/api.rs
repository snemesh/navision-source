// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the core asks of the active output backend: draw a due frame,
//! finish captures, plug virtual monitors in and out, and tell and change
//! its monitors. Each backend implements it as an adapter beside itself.

use crate::{ipc::Plug, outputs::control::Monitor, render::Chrome, state::NovaState};
use nova_core::OutputId;
use smithay::{
    backend::renderer::gles::GlesRenderer,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Physical, Size},
};

/// Where a read-back goes ([`Backend::read_back`]): the picture's size
/// and RGBA rows, or why there is none.
pub type ReadBack = Box<dyn FnOnce(&mut NovaState, Result<(Size<i32, Physical>, Vec<u8>), String>)>;

/// The active output backend, as the core sees it ([`NovaState::backend`]).
/// What a backend does not have, it leaves to the defaults: no frames to
/// pace, nothing to finish, no virtual monitors, no monitors to change.
/// The udev backend drives real monitors, the headless one virtual monitors
/// for checks; the nested one (winit) only draws its frames at its own pace
/// and finishes captures.
pub trait Backend {
    /// Draw a frame on every monitor that has one due. Called after every
    /// dispatch, so a client commit, an input event or a worker's answer
    /// reaches the screen without waiting for a timer; backends that pace
    /// their own frames leave it empty.
    fn draw(&self, _state: &mut NovaState) {}

    /// Copy what the GPU has read back into the clients' buffers, on the
    /// backend's renderer ([`crate::screen::capture::finish`]): called when a
    /// capture's fence says the GPU is done.
    fn finish_captures(&self, _state: &mut NovaState) {}

    /// Plug a virtual monitor in or out (tests of several outputs and
    /// hotplug).
    fn plug(&self, _state: &mut NovaState, _plug: Plug) -> Result<(), String> {
        Err("only the headless backend has virtual monitors".into())
    }

    /// Whether the control socket may drive a virtual pointer and keyboard;
    /// they go together with virtual monitors.
    fn virtual_input(&self) -> bool {
        false
    }

    /// The lit monitors: what they are and can do.
    fn monitors(&self) -> Vec<Monitor> {
        Vec::new()
    }

    /// Bring a monitor to its settings now: mode, scale, variable refresh.
    /// An error says why it could not; the monitor then runs what it can.
    fn reconfigure(&self, _state: &mut NovaState, _output: &str) -> Result<(), String> {
        Err("this backend has no monitors to change".into())
    }

    /// Lend `draw` the renderer, the canvas of `output` (of the first
    /// monitor where it has none) and its scale, outside of a frame: a
    /// picture taken at once, as a window closes. Nothing is lent while the
    /// backend cannot draw (another VT has the GPU) or is drawing.
    fn offscreen(&self, _output: OutputId, _draw: &mut dyn FnMut(&mut GlesRenderer, &mut Chrome, f64)) {}

    /// Read back what `output` shows as the display composed its planes:
    /// a test monitor's writeback (`backend/udev/test_monitor.rs`), a
    /// virtual monitor's buffer (`backend/headless/read_back.rs`). `done`
    /// gets the picture — its size and RGBA rows — once read, after the
    /// frame on its way, if one is.
    fn read_back(&self, _state: &mut NovaState, _output: OutputId, _done: ReadBack) -> Result<(), String> {
        Err("only a test monitor (nova-comp --drm on vkms) or a headless one reads back what it shows".into())
    }

    /// NovaOS restarts: what the monitors show may stay on screen for the
    /// next compositor (`backend/udev/takeover.rs`). Called once, before
    /// the backend is dropped.
    fn leave_on_screen(&self) {}

    /// A surface committed, after the compositor took the commit: the
    /// remote backend sends a window's new pixels to its client
    /// (`backend/remote/`). Other backends draw it with their frames.
    fn committed(&self, _state: &mut NovaState, _surface: &WlSurface) {}

    /// Whether a Remote Navision client draws the dock itself and grows it
    /// under its own pointer (`backend/remote/local/`): the shell's dock
    /// then stays at rest here, where the client's clicks land.
    fn client_draws_dock(&self) -> bool {
        false
    }

    /// Whether a Remote Navision client draws `part` of the shell itself
    /// and moves it on its own clock (`backend/remote/local/`): the
    /// shell may keep its own at rest then, where the client's clicks land.
    fn client_draws(&self, _part: nova_remote_protocol::scene::local::Part) -> bool {
        false
    }

    /// What a Remote Navision client draws itself; nothing while none is attached.
    fn remote_draws(&self) -> nova_remote_protocol::scene::local::Draws {
        Default::default()
    }

    /// Whether a Remote Navision client runs the wallpaper's clock itself
    /// (`scene::Runs`): the stars twinkle and the waves drift on its ticks,
    /// so nothing here ticks for them.
    fn client_runs_wall(&self) -> bool {
        false
    }

    /// Whether a Remote Navision client draws the agent's halo itself
    /// round the agent's pointer it is told: none is drawn here for it.
    fn client_draws_halo(&self) -> bool {
        false
    }

    /// Whether quitting NovaOS starts it again
    /// for the one who connects next, with no console to quit to: the
    /// power menu's «Выйти в терминал» is «Перезапустить стол» then.
    fn quit_restarts(&self) -> bool {
        false
    }

    /// Whether the window or layer surface of root surface `surface` hears
    /// no frame callbacks now: the remote backend holds one until its
    /// client showed the last commit, or while the client does not show it.
    fn holds_frames(&self, _surface: &WlSurface) -> bool {
        false
    }
}

impl NovaState {
    /// Whether the active backend lets the control socket drive a virtual
    /// pointer and keyboard ([`Backend::virtual_input`]).
    pub fn has_virtual_input(&self) -> bool {
        self.backend.as_ref().is_some_and(|b| b.virtual_input())
    }

    /// Whether a Remote Navision client runs the wallpaper's clock
    /// ([`Backend::client_runs_wall`]).
    pub fn client_runs_wall(&self) -> bool {
        self.backend.as_ref().is_some_and(|b| b.client_runs_wall())
    }

    /// Whether a Remote Navision client draws the agent's halo
    /// ([`Backend::client_draws_halo`]).
    pub fn client_draws_halo(&self) -> bool {
        self.backend.as_ref().is_some_and(|b| b.client_draws_halo())
    }

    /// What a Remote Navision client draws itself ([`Backend::remote_draws`]).
    pub fn remote_draws(&self) -> nova_remote_protocol::scene::local::Draws {
        self.backend.as_ref().map(|b| b.remote_draws()).unwrap_or_default()
    }

    /// Whether a Remote Navision client draws `part` itself
    /// ([`Backend::client_draws`]).
    pub fn client_draws(&self, part: nova_remote_protocol::scene::local::Part) -> bool {
        self.backend.as_ref().is_some_and(|b| b.client_draws(part))
    }
}

/// What recovering from a GPU reset needs of the compositor
/// ([`super::gpu_reset::Port`]).
impl super::gpu_reset::Port for NovaState {
    /// What the core keeps drawn on the renderer goes: a theme's opening,
    /// the pictures of windows in motion, screen captures' offscreen
    /// buffers and what was being read back (those captures fail, and their
    /// clients may ask again).
    fn gpu_remade(&mut self) {
        self.reveal_let_go();
        self.window_motion.let_go_pictures();
        for done in self.capture.let_go_gpu() {
            done(self, Err(crate::screen::capture::Failure::Unknown));
        }
        self.frame.redraw(crate::frame::clock::Redraw::Gpu);
    }

    fn wake_at(&self, at: std::time::Instant) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        if let Err(err) = self.loop_handle.insert_source(Timer::from_deadline(at), |_, _, _| TimeoutAction::Drop) {
            tracing::warn!(error = %err.error, "cannot arm the next try of a renderer after the GPU reset");
        }
    }

    fn chrome(&self, renderer: &mut GlesRenderer) -> anyhow::Result<Chrome> {
        Chrome::new(renderer, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bare;
    impl Backend for Bare {}

    #[test]
    fn a_bare_backend_has_no_virtual_devices_and_no_monitors() {
        let b = Bare;
        assert!(!b.virtual_input());
        assert!(b.monitors().is_empty());
        assert!(!b.client_draws(nova_remote_protocol::scene::local::Part::Toast), "no client draws anything of a local session");
    }
}
