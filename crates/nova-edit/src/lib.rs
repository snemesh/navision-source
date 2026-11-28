// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Editable text as data: a caret and a selection in a string, moved by
//! letters (as a reader sees them: grapheme clusters), words and lines,
//! edited with undo, and the keys that do it the way macOS and Linux text
//! fields do.
//!
//! No drawing and no Wayland. An app keeps a [`Field`], turns key presses
//! into [`Command`]s with [`command`] and hands the field a [`Layout`] — its
//! lines as drawn — for the motions that depend on wrapping (↑ ↓, the start
//! and end of a line). The clipboard is the app's: [`Field::apply`] says
//! what to copy or that a paste is wanted.

mod field;
mod gesture;
pub mod grapheme;
mod history;
mod keys;
pub mod layout;
mod motion;

pub use field::{Clip, Field};
pub use gesture::Gesture;
pub use keys::{command, latin, Command, Key, Mods};
pub use motion::{line_at, plain_word_at, word_at, Layout, Lines, Motion, TextStep};
