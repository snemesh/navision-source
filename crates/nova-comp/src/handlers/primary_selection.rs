// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! zwp_primary_selection_v1: selecting text makes it the primary selection,
//! a middle click pastes it — between terminals and apps, as on X11. It
//! follows keyboard focus like the clipboard (`SeatHandler::focus_changed`).

use crate::state::NovaState;
use smithay::{
    delegate_primary_selection,
    wayland::selection::primary_selection::{PrimarySelectionHandler, PrimarySelectionState},
};

impl PrimarySelectionHandler for NovaState {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.protocols.primary_selection
    }
}
delegate_primary_selection!(NovaState);
