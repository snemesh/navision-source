// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Disk images the model makes itself: the copy engine (`copy`), where an
//! image file goes and what it takes (`place`), and the operations step by
//! step over a backend's device descriptors (`flow`).

pub mod copy;
pub mod flow;
pub mod place;

pub use flow::Opener;
pub use place::{default_file, estimate, free_space, free_there, holder, on_source, today, FOLDER};
