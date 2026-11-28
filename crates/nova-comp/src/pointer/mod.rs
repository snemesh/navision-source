// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who the pointer belongs to and what it does past delivery: the surface
//! or chrome under it ([`focus`]), interactive move and resize
//! ([`grabs`]), how far a window takes it past its geometry ([`reach`]),
//! and a client's drag icon ([`dnd_icon`]).
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod dnd_icon;
pub(crate) mod focus;
pub(crate) mod grabs;
pub(crate) mod reach;
