// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wp_cursor_shape_v1: clients name a cursor ("text", "pointer",
//! "se-resize") instead of attaching an image of their own. Smithay checks
//! the serial and hands the shape to `SeatHandler::cursor_image` as
//! `CursorImageStatus::Named`, which lands in `cursor_status`. The
//! compositor draws resize arrows for the resize names and its arrow for
//! the rest (`render/cursor.rs`).

use crate::state::NovaState;
use smithay::{delegate_cursor_shape, wayland::tablet_manager::TabletSeatHandler};

/// Cursor-shape devices can also be made for tablet tools; NovaOS has no
/// tablet support, so their shapes are ignored.
impl TabletSeatHandler for NovaState {}

delegate_cursor_shape!(NovaState);
