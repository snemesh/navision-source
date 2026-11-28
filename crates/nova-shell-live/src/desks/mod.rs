// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Desktops switching on one monitor: the strip they stand on and where
//! it is ([`strip`]), and how each look draws what it shows ([`look`]).
//! Pure: the compositor steps it for its monitors
//! (`nova-comp/src/windows/desk_slide/`, with the fingers on the touchpad);
//! Remote Navision's client steps the same for a switch the server tells
//! it of (`nova-remote-client/src/local/windows/desks.rs`).

pub mod look;
pub mod slide;
pub mod strip;

pub use look::Look;
pub use strip::{Shown, Strip, BUMP};
