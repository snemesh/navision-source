// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wp_content_type_v1: a surface says whether it shows a photo, a video or a
//! game. Smithay keeps the hint in the surface's state; nothing in NovaOS acts
//! on it yet (it is meant for display modes and direct scan-out).

use crate::state::NovaState;
use smithay::delegate_content_type;

delegate_content_type!(NovaState);
