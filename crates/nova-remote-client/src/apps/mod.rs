// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own apps' windows, drawn from their scenes rather than their
//! pixels: what the client keeps of each window's list of pieces
//! ([`scene`]) and the hints of its frames, which move the window's parts
//! on the Mac's clock ([`motion`]).

pub mod motion;
pub mod scene;

pub use motion::{At, Input, Motion, Route, Skip};
pub use scene::{Applied, Scenes, Window};
