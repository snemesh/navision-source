// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What NovaOS knows a talk's person is waiting on now, for the quick voice
//! ([`nova_agent::quick::Context::known`]): the session's own card, and
//! the decisions that wait for the person among the sessions its dispatcher
//! looks after — the same sessions and the same waits as the list of
//! decisions ([`super::super::decisions`]), from the service's live state
//! at the moment of the phrase, not from the talk, whose lines may be out
//! of date. Before 14.11 it read the session's direct tasks by itself: a
//! wait put off and a dispatcher's ask to archive were «ждёт» to the quick
//! voice, and a chat of the user's own or a subtask that did wait was not.
//! Read when a phrase is asked; nothing is kept or watched.

use super::super::{Hub, Slot};
use crate::words::{decisions as apart, tasks as say};
use nova_agent::{decisions::Source, wire::State};

/// Lines told at most: a short phrase needs the gist, not a list.
const LINES: usize = 3;
/// Letters of a line at most.
const LINE_CHARS: usize = 200;

impl Hub {
    /// What session `id`'s person is waiting on now, a line each, the
    /// longest wait first.
    pub(super) fn known(&self, id: u64) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        if let Some((source, text, _)) = self.sessions.get(&id).and_then(Slot::wait) {
            lines.push(waits(source, &text));
        }
        // A dispatcher's: what it looks after; a chat's voice: its chat alone.
        let mut waiting = self.waiting_under(id);
        waiting.extend(self.companion_of(id).filter(|chat| self.sessions.get(chat).is_some_and(|s| s.info.snoozed.is_none())));
        let mut waiting: Vec<&Slot> = waiting.iter().filter_map(|w| self.sessions.get(w)).collect();
        waiting.sort_by_key(|s| (s.info.updated, s.info.id));
        let profile = self.sessions.get(&id).map(|s| &s.info.profile);
        for slot in waiting {
            let Some((source, text, _)) = slot.wait() else { continue };
            // A chat on another model server keeps its words there, as in the list of decisions.
            let elsewhere = profile.is_some_and(|p| *p != slot.info.profile) && !self.is_task_of(slot.info.id, id);
            lines.push(match elsewhere {
                true => apart::waits_apart().to_string(),
                false => format!("«{}» {}", slot.info.title, waits(source, &text)),
            });
        }
        let working = self.sessions.values().filter(|s| s.info.parent == Some(id) && s.info.state == State::Working).count();
        lines.truncate(LINES);
        if working > 0 {
            lines.push(format!("{}: {working}", say::working()));
        }
        lines.into_iter().map(|l| nova_agent::cut(&l, LINE_CHARS)).collect()
    }
}

/// A wait as the quick voice is told it: a permission or a question.
fn waits(source: Source, text: &str) -> String {
    match source {
        Source::Permission => say::waits_approval(text, ""),
        Source::Question | Source::Words | Source::Unknown => say::waits_answer(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permission_and_a_question_are_told_apart() {
        assert!(waits(Source::Permission, "поставить docker").contains("ждёт разрешения: поставить docker"));
        assert!(waits(Source::Words, "какую сборку брать?").contains("ждёт ответа человека: «какую сборку брать?»"));
        assert_eq!(waits(Source::Question, "да?"), waits(Source::Words, "да?"));
    }
}
