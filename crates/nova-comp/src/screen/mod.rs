// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pictures and videos of the screen: what screencopy, image-copy and
//! screen sharing ask for ([`capture`]), screenshots as a Mac takes them
//! ([`shot`]), recordings for the control socket ([`record`]) and the one
//! the user starts from ⇧⊞5 ([`screencast`]).
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod capture;
pub(crate) mod record;
pub(crate) mod screencast;
pub(crate) mod shot;
