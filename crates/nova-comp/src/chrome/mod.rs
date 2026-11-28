// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own chrome on the compositor's side — what it draws round the
//! windows and how it answers: the shell's state — theme, open panels, the
//! last scene ([`shell`]) — clicks on it ([`clicks`]), glass held down
//! ([`press`]), segment plates ([`segments`]), the dock and the top bar
//! sliding ([`dock_bar`]), the command bar ([`command_bar`]), the control
//! centre ([`control`]), menus and popovers coming and going ([`menus`]),
//! the key indicator ([`hud`]), toasts ([`toast`]), the password dialog
//! ([`password`]), the wallpaper and its ambient motion ([`wallpaper`],
//! [`ambient`]), the night layer ([`night`]), the accent and the glass
//! ([`appearance`]), a new theme opening ([`reveal`]), the light round
//! Помощник ([`spark`]), where moving parts show ([`motion_where`]) and
//! the interface sounds ([`sounds`]).
//! The scene itself is built by `nova-shell-ui`.
//!
//! A namespace, not a subsystem: each module keeps its own type and fields
//! (`state.rs`, `CLOSED`), siblings here see only each other's methods.

pub(crate) mod ambient;
pub(crate) mod appearance;
pub(crate) mod clicks;
pub(crate) mod command_bar;
pub(crate) mod control;
pub(crate) mod dock_bar;
pub(crate) mod hud;
pub(crate) mod menus;
pub(crate) mod motion_where;
pub(crate) mod night;
pub(crate) mod password;
pub(crate) mod press;
pub(crate) mod reveal;
pub(crate) mod segments;
pub(crate) mod shell;
mod scroll_ticks;
pub(crate) mod sound_library;
pub(crate) mod sounds;
pub(crate) mod typing_out;
pub(crate) mod spark;
pub(crate) mod toast;
pub(crate) mod wallpaper;
