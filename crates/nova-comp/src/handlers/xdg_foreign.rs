// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xdg_foreign v2: one app exports its window as a handle, another parents a
//! dialog to it — the file chooser xdg-desktop-portal opens for a browser,
//! for example. Smithay records the parent on the dialog's toplevel exactly
//! as `xdg_toplevel.set_parent` does, so both kinds of parent are treated the
//! same way by window management.

use crate::state::NovaState;
use smithay::{
    delegate_xdg_foreign,
    wayland::xdg_foreign::{XdgForeignHandler, XdgForeignState},
};

impl XdgForeignHandler for NovaState {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.protocols.xdg_foreign
    }
}
delegate_xdg_foreign!(NovaState);
