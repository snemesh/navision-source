// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window screenshot can be clicked as soon as the compositor and the
//! client agree where its input goes. Content-only redraws do not move it.

use nova_core::WindowId;
use nova_ipc::{Frame, Message};
use std::time::{Duration, Instant};

pub(super) struct Wait {
    pub client: u64,
    pub deadline: Instant,
    timeout_ms: u64,
    id: WindowId,
}

impl Wait {
    pub fn new(client: u64, id: WindowId, timeout_ms: u64, now: Instant) -> Option<Self> {
        let deadline = now.checked_add(Duration::from_millis(timeout_ms))?;
        Some(Self { client, id, deadline, timeout_ms })
    }

    pub fn poll(&self, now: Instant, frame: impl FnOnce(WindowId) -> Result<Option<Frame>, String>) -> Option<Message> {
        if now >= self.deadline {
            let message = format!(
                "window {} did not present its current input geometry within {} ms. Take a fresh screenshot and retry",
                self.id.0, self.timeout_ms
            );
            return Some(Message::Error { message });
        }
        answer(self.id, frame(self.id))
    }
}

pub(super) fn answer(id: WindowId, frame: Result<Option<Frame>, String>) -> Option<Message> {
    match frame {
        Ok(Some(frame)) => Some(Message::WindowReady { id: id.0, frame }),
        Ok(None) => None,
        Err(message) => Some(Message::Error { message }),
    }
}
