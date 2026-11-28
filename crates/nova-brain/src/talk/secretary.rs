// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's secretary in «Разговор» (`docs/system-brain/secretary.md`): the voice talks with it, never with the
//! dispatcher, which runs the work and is busy with it. The window still shows the dispatcher's chat (typed words go to
//! the dispatcher itself), its tasks' cards are still read aloud off the dispatcher, and the talk with the secretary
//! is in the dispatcher's chat, as with a chat's voice (the service records it there: `Item::Voice`). An older service makes no secretary: the voice then
//! talks with the dispatcher itself, as before.

use super::target::Target;
use crate::{io::Req, BrainApp};

impl BrainApp {
    /// The dispatcher the voice talks for, if it talks for one: the desktop's or a project's.
    pub(crate) fn talk_dispatcher(&self) -> Option<u64> {
        match self.talk.target {
            Target::Dispatcher => self.dispatcher(),
            Target::Project(id) => Some(id),
            Target::Chat(_) => None,
        }
    }

    /// Whom the voice says its phrases to for dispatcher `d`: its secretary once the service named it, `d` itself when
    /// the service makes none; `None` while it is asked.
    pub(super) fn voice_of_dispatcher(&self, d: u64) -> Option<u64> {
        if self.talk.found.no_secretaries {
            return Some(d);
        }
        self.talk.found.secretaries.iter().find(|(of, _)| *of == d).map(|(_, s)| s.unwrap_or(d))
    }

    /// Follow dispatcher `d`'s voice, asking the service for its secretary when it is not known.
    pub(super) fn reach_secretary(&mut self, d: u64) {
        if let Some(id) = self.voice_of_dispatcher(d) {
            self.talk.follow.follow(id);
            // Phrases said while it was not known go now.
            if self.talk.state.on() {
                self.send_unsent(id);
            }
            return;
        }
        // Not known yet: whom the voice talked with before is no longer heard, nor told what is said.
        self.talk.follow.leave();
        if self.talk.asked.is_none() {
            self.talk.asked = Some(self.talk.target);
            self.ask(Req::Companion { of: d });
        }
    }

    /// The service answered for dispatcher `d`'s secretary: `Some(id)`, or `None` — it makes none (an older service),
    /// and the voice talks with `d` itself. `false`: `d` is no dispatcher the window knows.
    pub(super) fn secretary_found(&mut self, d: u64, id: Option<u64>) -> bool {
        let dispatcher = self.sessions.iter().any(|s| s.id == d && s.role == crate::Role::Dispatcher) || self.talk.found.dispatcher == Some(d);
        if !dispatcher {
            return false;
        }
        self.talk.found.secretaries.retain(|(of, _)| *of != d);
        self.talk.found.secretaries.push((d, id));
        self.talk.found.no_secretaries |= id.is_none();
        if self.talk_dispatcher() != Some(d) {
            return true;
        }
        self.talk.asked = None;
        let voice = id.unwrap_or(d);
        self.talk.follow.follow(voice);
        if self.talk.state.on() {
            self.send_unsent(voice);
        }
        true
    }
}
