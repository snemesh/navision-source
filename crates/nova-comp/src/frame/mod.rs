// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Frames and what they cost: the frame clock — whether a frame is due,
//! the monitor's pace, what animates ([`clock`]) — windows wholly covered
//! hearing no frame callbacks ([`occlusion`]; desktop layers under them,
//! [`layer_cover`]), the live frame statistics ([`profile`]) and the
//! look's level the frames choose ([`quality`]). Building a frame is
//! [`crate::render`]'s, showing it the backends'.
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod clock;
pub(crate) mod layer_cover;
pub(crate) mod occlusion;
pub(crate) mod profile;
pub(crate) mod quality;
