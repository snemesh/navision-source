// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new session: its description as the Create request gives it, saved,
//! and its slot with the journal, before anything runs.

use super::{no_session, now_ms, Hub, Slot};
use nova_agent::{
    wire::{Role, SessionInfo, State},
    Autonomy, Provider,
};
use std::path::Path;

impl Hub {
    #[allow(clippy::too_many_arguments)] // a new session's settings, as the Create request carries them
    pub(super) fn create(&mut self, provider: Provider, cwd: &str, model: Option<String>, autonomy: Autonomy,
        profile: Option<String>, role: Role, parent: Option<u64>) -> Result<u64, String> {
        let account = if profile.is_some() { None } else { self.main_login(provider) };
        self.create_at(super::pick::Place { provider, profile, model, account }, cwd, autonomy, role, parent)
    }

    pub(super) fn create_at(&mut self, place: super::pick::Place, cwd: &str, autonomy: Autonomy,
        role: Role, parent: Option<u64>) -> Result<u64, String> {
        let super::pick::Place { provider, profile, model, account } = place;
        // A folder on another computer is the host's to have (`nova_agent::remote`).
        if nova_agent::remote::of(cwd).is_none() && !Path::new(cwd).is_dir() {
            return Err(format!("{cwd} is not a folder"));
        }
        // A dispatcher's task, or a subtask of a chat ([`subtask`]).
        if let Some(parent) = parent {
            if !self.sessions.contains_key(&parent) {
                return Err(no_session(parent));
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let now = now_ms();
        let info = SessionInfo { goal: None, talk: false,
            remote: None,
            account,
            id,
            provider,
            cwd: cwd.into(),
            model,
            autonomy,
            effort: None,
            profile,
            title: String::new(),
            state: State::Asleep,
            agent_session: None,
            created: now,
            updated: now,
            plan: None,
            role,
            parent,
            voice_of: None,
            project: None,
            rest: false,
            repeat: None,
            resume_at: None,
            queued: Vec::new(),
            queue_held: false, judging: 0,
            snoozed: None, person_at: None,
            legs: Vec::new(),
            handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        };
        self.store.save(&info, false);
        self.sessions.insert(id, Slot::new(info, self.store.journal(id)));
        let delegates = self.may_delegate(id);
        if let Some(s) = self.sessions.get_mut(&id) {
            s.delegates = delegates;
        }
        Ok(id)
    }
}
