// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's reading of the disks model, without drawing: names
//! (`names`), what is chosen and shown (`select`), which actions work
//! (`actions`) and why the others are dead (`why`), attached images as
//! drives (`images`). All of it pure functions of a snapshot, tested on the
//! fake server.

pub mod actions;
pub mod images;
pub mod names;
pub mod select;
pub mod why;

pub use select::{Group, Selection, Shown, Target};
