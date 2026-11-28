// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which waiting tasks an active autopilot can handle. Used by both notification
//! delivery and scheduling; this never grants permission or answers a card.

use super::super::{door, Hub};
use nova_agent::archive_ask;

fn needs_input(text: &str) -> bool {
    let text = text.to_lowercase();
    ["user input required:", "нужны данные пользователя:", "one-time code", "verification code", "2fa",
     "one-time password", "enter your password", "код из смс", "код из sms", "одноразов", "введите пароль", "код подтверждения"]
        .iter().any(|s| text.contains(s))
}

impl Hub {
    /// A protected card must remain visible even if another, ordinary card arrived later.
    pub(in crate::hub) fn personal_wait_text(&self, id: u64) -> Option<String> {
        let slot = self.sessions.get(&id)?;
        let brief = slot.brief();
        for card in &brief.pending {
            if archive_ask::is(&card.id) { continue; }
            if self.asks_person(id, &card.id) || card.tool.as_ref().is_some_and(nova_agent::outward::sends_out) || needs_input(&card.asked) {
                return Some(card.what.clone());
            }
        }
        slot.info.asks.as_ref().filter(|q| needs_input(q) || nova_agent::outward::sends(q)).cloned()
    }

    pub(in crate::hub) fn autopilot_handles_wait(&self, id: u64) -> bool {
        let Some(d) = self.overseer(id).and_then(|d| self.sessions.get(&d)) else { return false };
        let Some(s) = self.sessions.get(&id) else { return false };
        d.info.autopilot && door::words_allowed(&s.info, &d.info, self.is_task_of(id, d.info.id))
            && self.personal_wait_text(id).is_none()
    }
}
