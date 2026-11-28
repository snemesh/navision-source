// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Client windows as NovaOS manages and shows them: the domain's outputs,
//! desktops and windows ([`wm`]), a window brought forward ([`activate`]), each desktop's layout ([`tiling`]),
//! frames ([`decor`]), a window's limits at its opening ([`fixed_size`]),
//! resizing in one frame with its content ([`resize`]), minimizing
//! ([`minimize`]), windows coming, going and taking focus ([`motion`]),
//! desktops sliding ([`desk_slide`]), windows with a desktop of their own
//! ([`own_desk`]), dialogs over their parents
//! ([`dialogs`]), other programs' layer-shell panels ([`layers`]), glass
//! windows ([`see_through`]), password windows kept in front
//! ([`password_window`]) and tabs of terminal windows ([`tabs`]).
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod activate;
pub(crate) mod decor;
pub(crate) mod desk_slide;
pub(crate) mod dialogs;
pub(crate) mod fixed_size;
pub(crate) mod layers;
pub(crate) mod minimize;
pub(crate) mod motion;
pub(crate) mod own_desk;
pub(crate) mod password_window;
pub(crate) mod resize;
pub(crate) mod see_through;
pub(crate) mod tabs;
pub(crate) mod tiling;
pub(crate) mod wm;
