// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Screenshots as the compositor takes them, free of Wayland and the GPU:
//! the rectangles of the area picker ([`geometry`]), the pixels scaled
//! down and written as PNG ([`pixels`]), the thumbnail's rounded corners
//! ([`corners`]), and where the files go, under what name, written by a
//! worker off the main thread ([`files`]). `nova-comp/src/screen/shot/` puts them
//! on `NovaState`; the markup editor is `nova-shot`.

pub mod corners;
pub mod files;
pub mod geometry;
pub mod pixels;
