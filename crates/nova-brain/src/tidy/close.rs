// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Проверить и закрыть» of a chat, one press to the archive: the window
//! asks the service ([`Req::CloseCheck`]), which looks itself, with no agent,
//! whether the chat's work is merged, installed, checked live and nothing
//! in it waits for the user (`nova-agentd`, `hub/close_check/`). Then the
//! chat goes to the archive with its tree, and the note over the composer
//! says what was found ([`crate::note`]). Otherwise one subtask on the service model of «Роли» is told
//! what is missing: its chat opens at once, so the user watches it finish
//! what an agent may and say what is left for a person. A tree at work is
//! neither archived nor handed over: the note says who works.

use crate::io::Req;
use crate::words::tidy as w;
use crate::BrainApp;
use nova_agent::finished::Closing;

impl BrainApp {
    /// «Проверить и закрыть» of chat `id`.
    pub fn close_check(&mut self, id: u64) {
        if self.sessions.iter().any(|s| s.id == id) {
            self.note_close_check(w::close_checking().to_string());
            self.ask(Req::CloseCheck(id));
        }
    }

    /// What the service found and did.
    pub(crate) fn close_checked(&mut self, reply: Result<Closing, String>) {
        match reply {
            Err(err) => {
                self.dismiss_note();
                self.status = Some(super::said(&err));
            }
            // What was found is no trouble: a note in plain ink, whole (#835).
            Ok(c) => {
                if let Some(sub) = c.subtask {
                    self.select(sub);
                }
                self.note_close_check(said(&c));
            }
        }
    }
}

/// The note of a close check.
fn said(c: &Closing) -> String {
    let join = |lines: &[String]| lines.join("; ");
    match (c.archived, c.subtask) {
        (true, _) => w::close_archived(&join(&c.facts)),
        (false, Some(_)) => w::close_finishing(&join(&c.missing)),
        (false, None) => w::close_kept(&join(&c.missing)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_words::lang::{with, Lang};

    #[test]
    fn the_status_says_what_was_found_and_done() {
        let archived = Closing { id: 1, archived: true, facts: vec!["PR #7 влит".into(), "Проверено вживую: ок".into()], ..Closing::default() };
        assert_eq!(with(Lang::Ru, || said(&archived)), "Закрыто и убрано в архив: PR #7 влит; Проверено вживую: ок");
        let handed = Closing { id: 1, subtask: Some(2), missing: vec!["Нет живой проверки".into()], ..Closing::default() };
        assert!(with(Lang::Ru, || said(&handed)).starts_with("Закрыть пока нельзя — не хватает: Нет живой проверки. Подзадача"));
        let kept = Closing { id: 1, missing: vec!["Сейчас работают: «X»".into()], ..Closing::default() };
        assert_eq!(with(Lang::Ru, || said(&kept)), "Закрыть пока нельзя: Сейчас работают: «X»");
    }
}
