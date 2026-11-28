// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Window-management domain of the NovaOS shell.
//!
//! Pure state machine: the compositor turns Wayland and input events into
//! [`Command`]s, applies them to a [`Desktop`] and executes the returned
//! [`Effect`]s. Nothing here knows about Wayland, GPUs or time, which keeps the
//! rules testable and lets every adapter (DRM, nested, headless) share them.

pub mod area;
mod desktop;
pub mod layout;
pub mod outputs;
mod workspace;

pub use desktop::{fit_into, Command, Desktop, Effect, Output, OutputId, Placement, Window, WindowId, WindowState};
pub use layout::{tile, Adjust, Layout, LayoutConfig, Params, Tiling};
pub use nova_anim::RectF as Rect;
