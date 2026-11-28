// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The file system as the compositor touches it: small state files
//! written off the main thread ([`disk`]), the user's JSON files kept
//! beside when broken ([`kept`]), a look at a path or a program
//! started from it on a short-lived thread rather than the event loop's
//! ([`offload`]), and what `/proc/<pid>/stat` tells of a client's process
//! ([`procfs`]).

pub(crate) mod disk;
pub(crate) mod kept;
pub(crate) mod offload;
pub(crate) mod procfs;
