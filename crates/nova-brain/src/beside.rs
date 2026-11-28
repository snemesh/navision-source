// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Two chats side by side, as Claude Code's split view: «Открыть рядом»
//! starts a second window of Помощник on a chat (`--session ID --beside`,
//! not handed to this one as a second launch is) and the compositor sets
//! the two on the halves of the monitor ([`crate::preview::place::split`]).
//! Each window is a whole Помощник of its own — its chat, composer and
//! panes — and the service keeps both up to date, as it does any client.

use crate::BrainApp;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

/// The second window's command line: this program on chat `id`.
pub fn argv(id: u64) -> Vec<String> {
    vec!["--session".into(), id.to_string(), "--beside".into()]
}

impl BrainApp {
    /// Chat `id` in a second window beside this one, on a thread of its own.
    pub fn open_beside(&mut self, id: u64) {
        let program = match std::env::current_exe() {
            Ok(p) => p,
            Err(err) => {
                self.status = Some(crate::words::chat::beside_fails(&err));
                return;
            }
        };
        let tx = self.preview_tx();
        let spawned = nova_jobs::spawn("nova-brain-beside", self.wake.clone(), move || {
            let placed = crate::preview::place::split(|| {
                let mut c = Command::new(&program);
                c.args(argv(id)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
                let child = c.spawn().map_err(|e| crate::words::chat::beside_fails(&e))?;
                let pid = child.id();
                // Reaped here when it ends; it outlives this window otherwise.
                let reaped = std::thread::Builder::new().name("nova-brain-beside-reap".into()).spawn(move || {
                    let mut child = child;
                    let _ = child.wait();
                });
                if let Err(err) = reaped {
                    tracing::warn!(%err, "beside: the second window is not reaped");
                }
                Ok(pid)
            });
            if let Err(why) = placed {
                let _ = tx.send(why);
            }
        });
        if let Err(err) = spawned {
            self.status = Some(crate::words::chat::beside_fails(&err));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_second_window_shows_its_chat_and_is_not_handed_over() {
        assert_eq!(super::argv(42), ["--session", "42", "--beside"]);
    }
}
