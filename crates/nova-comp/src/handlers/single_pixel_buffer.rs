// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wp_single_pixel_buffer_v1: one-pixel buffers of a solid colour, stretched
//! with a viewport (video letterboxing, backgrounds). The renderer draws them
//! as solid rectangles without uploading anything.

use crate::state::NovaState;
use smithay::delegate_single_pixel_buffer;

delegate_single_pixel_buffer!(NovaState);
