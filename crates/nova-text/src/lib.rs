// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's text engine, for the editor and anything else that edits
//! whole documents: a rope buffer (`ropey`, as Helix and Lapce have it)
//! with a caret and a selection, undo by edits, motions and keys by the
//! rules of `nova-edit`'s fields — so a document edits exactly as every
//! NovaOS text field does — and an edit log for what keeps up with the
//! text; brackets' pairs and finding text (`search`). No drawing, no
//! Wayland.

mod buffer;
pub mod grapheme;
mod history;
mod motion;
mod pairs;
mod search;

pub use buffer::{Buffer, Edit, Point};
pub use history::Kind;
pub use motion::{floor, row_of};
pub use pairs::{matching, BRACKETS};
pub use search::{Query, Search};
pub use ropey::Rope;
