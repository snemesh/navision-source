// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dictation key and its orb: how a key is bound and caught
//! ([`trigger`]), its gestures — hold, tap, hands-free ([`gesture`]) — and
//! the orb that follows the dictation's life ([`orb`]). The dictation
//! itself is [`crate::voice`]'s.
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod gesture;
pub(crate) mod orb;
pub(crate) mod trigger;
