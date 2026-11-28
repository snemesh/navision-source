// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! zwp_relative_pointer_v1: raw mouse motion for games and 3D apps, which
//! need it while the pointer is locked (see `pointer_constraints`). The
//! events come from libinput's deltas in `NovaState::relative_motion`.

use crate::state::NovaState;
use smithay::delegate_relative_pointer;

delegate_relative_pointer!(NovaState);
