// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the top bar holds besides the shell's own pills: programs without
//! a window from `nova-trayd` ([`tray`]), pinned windows ([`pins`]), the
//! music playing from `nova-mediad` ([`media`]), the clock ([`clock`]),
//! its popovers ([`pop`]) and the window menu under the app's name
//! ([`window_menu`]).
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod clock;
pub(crate) mod media;
pub(crate) mod pins;
pub(crate) mod pop;
pub(crate) mod tray;
pub(crate) mod window_menu;
