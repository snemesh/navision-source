// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The parts of the interface the client draws itself, so that they answer
//! the person's pointer on the next frame instead of a round trip later
//! (`nova_remote_protocol::scene::local`): the dock, laid out here by the
//! shell's own code and grown under this pointer on this clock ([`dock`]),
//! the window the pointer drags, moved by how far this pointer went
//! since the server last placed it ([`drag`]), and every later part on one
//! path ([`parts`]): the toast ([`toast`]), the top bar ([`bar`]), the
//! windows ([`windows`]), the menus and popovers ([`menus`]), the control
//! centre ([`control`]), the command bar ([`command`]), the screenshot
//! overlay ([`shot`]), the Wi‑Fi password window ([`password`]), the
//! dictation orb ([`orb`]) and the lock screen ([`lock`]). The live layer
//! of NovaOS's compositor (`chrome/dock_bar`, `pointer/grabs.rs`,
//! `nova_shell_live`) is their model.

pub mod bar;
pub mod command;
pub mod control;
pub mod dock;
pub mod drag;
pub mod hud;
pub mod lock;
pub mod notice;
pub mod orb;
pub mod password;
pub mod menus;
pub mod parts;
pub mod press;
pub mod shot;
pub mod toast;
pub mod wall;
pub mod windows;

pub use dock::LocalDock;
pub use drag::Trail;
pub use parts::{layer, Drawing, Drawn};

#[cfg(test)]
pub(crate) mod testkit {
    use nova_paint::Measure;

    /// Text as wide as its letters, as the shell's tests measure it.
    pub struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.5
        }
    }
}
