// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's live layer: the parts of NovaOS's shell that move on the
//! frame clock (a toast sliding in, a menu growing out of the bar, a
//! window on its spring), as pure state with no Wayland, no GPU and no
//! compositor state. NovaOS's compositor steps them through thin adapters
//! on its frame clock (`nova-comp/src/chrome/`); Remote Navision's client
//! steps the very same state on its own clock (`nova-remote-client/src/local/`),
//! so a part it draws itself moves as it does on the server, frame for
//! frame, with no round trip (`docs/REMOTE.md`, «Что клиент рисует сам»).
//!
//! Each part is one module. What it shows comes in (`new`, a target), and
//! it moves only when stepped to a time ([`Live::step`]): at rest nothing
//! here asks for a frame, and whoever draws asks for one per vblank only
//! while a part says it still moves.

pub mod ambient;
pub mod desks;
pub mod dialogs;
pub mod halo;
pub mod hud;
pub mod magnify;
pub mod notice;
pub mod menus;
pub mod orb;
pub mod quality;
pub mod reveal;
pub mod shift;
pub mod spark;
pub mod spin;
pub mod tab_drops;
pub mod toast;
pub mod wallpaper;
pub mod windows;

pub use hud::Hud;
pub use menus::Menus;
pub use toast::Toast;

use std::time::{Duration, Instant};

/// How often what moves is stepped where nothing else sets the pace: a
/// 60 Hz screen's frame (the client's picture drawn with no window,
/// `nova-remote-app/src/shot.rs`, steps a part that moves this often).
pub const FRAME: Duration = Duration::from_millis(16);

/// A part of the shell that moves on the frame clock.
pub trait Live {
    /// Move to `now`. Whether it still moves: the caller asks for the next
    /// frame only while one does.
    fn step(&mut self, now: Instant) -> bool;
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    #[test]
    fn frame_step_is_a_60_hz_screens_as_the_shot_loop_had_it() {
        // `nova-remote-app/src/shot.rs` stepped what the client draws
        // itself this often before the number was shared.
        assert_eq!(super::FRAME, Duration::from_millis(16));
    }
}
