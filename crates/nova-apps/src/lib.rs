// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which app a Wayland app id names: what kind of app it is, its human
//! name, the dock entry that claims its windows and the launch command it
//! answers.
//!
//! Plain matching on app ids, without Wayland, GPU or drawing: the
//! compositor decides with it (terminal key mapping, launch tracking, icons
//! from .desktop files), the shell's drawing asks it which entry and name
//! to show.

mod dock;
mod ids;
mod name;
mod own;

pub use dock::{dock_claims, dock_looks, launched_by, DockEntry};
pub use ids::{base_app_id, is_terminal};
pub use name::app_name;
pub use own::{is_dialog, is_own_app, own_app, OwnApp};
