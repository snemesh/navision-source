// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How NovaOS names and keeps its files, the same in every program: local
//! paths as `file://` URIs and back (`uri`), the user's XDG folders and `~`
//! (`xdg`), the standard folders by their Russian names and setting them
//! up (`user_dirs`), writing a file whole or not at all (`file`), how much a
//! folder takes (`size`), the addresses and
//! paths a text names (`link`). No I/O beyond what
//! a function says it does.

pub mod file;
pub mod link;
pub mod size;
pub mod uri;
pub mod user_dirs;
pub mod xdg;
