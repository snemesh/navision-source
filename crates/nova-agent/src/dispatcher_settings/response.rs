// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Encoded response sizing derives history page capacity from the wire line contract.
use super::{history::Page, Settings, Snapshot};
use serde::Serialize;

impl Snapshot {
    pub fn wire_bytes(&self) -> Result<usize, String> {
        #[derive(Serialize)]
        struct Envelope<'a> { kind: &'static str, snapshot: &'a Snapshot }
        serde_json::to_vec(&Envelope { kind: "dispatcher_settings", snapshot: self }).map(|v| v.len()).map_err(|e| e.to_string())
    }

    pub fn check_wire(&self) -> Result<(), String> {
        if self.wire_bytes()? > crate::wire::MAX_LINE {
            return Err("Ответ настроек превышает размер строки протокола. Уменьшите текст настройки или размер страницы.".into());
        }
        Ok(())
    }

    /// Running status is ephemeral. If it cannot fit, return an explicit unknown
    /// marker instead of making previously accepted settings/history unreadable.
    pub fn attach_running(&mut self, running: Vec<super::Running>) -> Result<(), String> {
        self.running = running;
        self.running_unavailable = false;
        if self.wire_bytes()? > crate::wire::MAX_LINE {
            self.running.clear();
            // `true` is one byte shorter than the `false` reserved by the stored projection.
            self.running_unavailable = true;
        }
        self.check_wire()
    }

    /// History responses carry their revision identity, not duplicate current prompt texts.
    pub fn history_shell(mut self) -> Self {
        self.record.settings = Settings::default();
        self.effective = Settings::default();
        self.built_in_manager.clear();
        self.running.clear();
        self
    }

    /// `empty` is the serialized page already installed in this response.
    /// Reserve exactly the rest of the wire envelope, rather than a count of edits.
    pub fn page_budget<T: Serialize>(&self, empty: &Page<T>, requested: Option<usize>) -> Result<usize, String> {
        let empty_bytes = serde_json::to_vec(empty).map_err(|e| e.to_string())?.len();
        let envelope = self.wire_bytes()?.saturating_sub(empty_bytes);
        let available = crate::wire::MAX_LINE.saturating_sub(envelope);
        Ok(requested.unwrap_or(available).min(available))
    }
}
