// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a restart stops that NovaOS cannot wait for: Claude Desktop's
//! local sessions ([`nova_agent::local`]). Counted once each time the
//! power menu opens, on a thread of its own (it reads `/proc`); the
//! menu warns with the count when it comes
//! (`nova_shell_ui::local_claude_warning`).

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use smithay::reexports::calloop::channel;

impl NovaState {
    /// Count the local Claude sessions for the power menu just opened.
    pub fn count_local_claude(&mut self) {
        let (tx, rx) = channel::channel::<usize>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(n) = event {
                if let Some(menu) = state.shell.power_mut() {
                    menu.set_local_claude(n);
                    state.frame.redraw(Redraw::Power);
                }
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot count local Claude sessions");
            return;
        }
        if let Err(err) = nova_panic::spawn("local-claude", move || {
            let _ = tx.send(nova_agent::local::count());
        }) {
            tracing::warn!(%err, "no thread to count local Claude sessions");
        }
    }
}
