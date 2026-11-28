// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A terminal an app draws itself (Помощник's «Терминал»). Three parts,
//! each replaceable:
//!
//! - [`screen`]: the contract of a terminal's screen — rows of styled runs,
//!   the cursor, the modes, history, text between two spots — and
//!   [`alacritty`], its adapter over `alacritty_terminal`;
//! - [`keys`]: what keys, the mouse and pastes send, after xterm;
//! - [`session`]: a `nova-keeper` session shown here, read and parsed on a
//!   thread of its own, so the programs outlive the window and NovaOS.
//!
//! Nothing here draws: the app turns a [`View`] into its own primitives.

pub mod alacritty;
pub mod keys;
pub mod screen;
pub mod session;

pub use screen::{Color, Cursor, CursorShape, Modes, Mouse, Row, Run, Screen, Spot, Style, View};
pub use session::{Ending, Session, Source, State, Wake};
