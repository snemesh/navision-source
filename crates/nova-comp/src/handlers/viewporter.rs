// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wp_viewporter: a client scales or crops its buffer to a surface size of
//! its choosing. With fractional-scale it is how a 1.5× buffer maps onto
//! logical pixels; the renderer already honours the viewport of each surface.

use crate::state::NovaState;
use smithay::delegate_viewporter;

delegate_viewporter!(NovaState);
