// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keyboard as the shell reads it: shortcuts as data ([`keymap`]),
//! macOS behaviour for Apple keyboards ([`mackeys`]), the rest of their top
//! row ([`top_row`]), the keys that change the system — volume,
//! brightness ([`system_keys`]) — the layout switcher ([`autolayout`]),
//! Ctrl+Shift alone switching the layout on release ([`mod_switch`]),
//! text-input-v3 with the shell as the input method ([`text_input`]) and
//! the clipboard's text for the compositor's own fields ([`paste`]); how
//! key presses count — sticky, slow and bounce keys ([`access`]).
//! Delivering keys and the pointer to clients is [`crate::input`]'s.
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod access;
pub(crate) mod autolayout;
pub(crate) mod keymap;
pub(crate) mod mackeys;
pub(crate) mod mod_switch;
pub(crate) mod paste;
pub(crate) mod system_keys;
pub(crate) mod text_input;
pub(crate) mod top_row;
