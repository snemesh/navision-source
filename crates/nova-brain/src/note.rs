// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What just became of a chat that the user should know and is no trouble:
//! it went to the archive (and where to find it again, what stayed of its
//! worktree), or it came back from there. A line over the composer in
//! plain ink, not [`BrainApp::status`]'s red: it stays while the window
//! shows another chat (closing one shows the next), until its × or the
//! next message sent (#835: the line was red, cut short, gone with the
//! chat that was closed, and pointed at a «История» the chat is never in).

use crate::BrainApp;

impl BrainApp {
    /// Chat `id` went to the archive: the note says where it is now.
    pub(crate) fn note_archived(&mut self, id: u64) {
        let title = self.title_of(id);
        self.note = Some(crate::words::chat::archived(&title));
    }

    /// The archive kept the worktree of the chat that was closed.
    pub(crate) fn note_tree_kept(&mut self, branch: &str, why: &str) {
        self.note = Some(crate::words::chat::tree_kept(branch, why));
    }

    /// Chat `id` (`title`) came back from the archive.
    pub(crate) fn note_unarchived(&mut self, title: &str) {
        let title = if title.trim().is_empty() { crate::title::untitled().to_string() } else { crate::title::shown(title) };
        self.note = Some(crate::words::chat::unarchived(&title));
    }

    /// What «Проверить и закрыть» found and did ([`crate::tidy`]): no
    /// trouble either way, and several lines of it are worth reading.
    pub(crate) fn note_close_check(&mut self, said: String) {
        self.status = None;
        self.note = Some(said);
    }

    /// What the note says, if anything.
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// The note's ×.
    pub fn dismiss_note(&mut self) {
        self.note = None;
    }

    /// What a note calls chat `id` of the list.
    fn title_of(&self, id: u64) -> String {
        let s = self.sessions.iter().find(|s| s.id == id);
        match s.map(|s| s.title.trim()).filter(|t| !t.is_empty()) {
            Some(t) => crate::title::shown(t),
            None => crate::words::chat::new_chat().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::io::Res;
    use crate::{Autonomy, Provider, Role, SessionInfo, State};

    fn chat(id: u64, title: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(),
            state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false,
            repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None,
            legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    #[test]
    fn a_closed_chat_says_where_it_went_and_the_note_outlives_the_switch() {
        let mut a = crate::tests::app();
        a.sessions = vec![chat(1, "подсчёт файлов"), chat(2, "Другой")];
        a.select(1);
        a.close(1);
        let note = a.note.clone().unwrap_or_default();
        assert!(note.starts_with("«Подсчёт файлов» — в архиве") && note.contains("«в архиве»"), "{note}");
        assert_eq!(a.status, None, "an archive is no trouble: not the red line");
        a.select(2);
        assert_eq!(a.note.as_deref(), Some(note.as_str()), "showing the next chat keeps it");
        a.on_res(Res::Kept { branch: "nova/s12".into(), why: "1 коммит не отправлен".into() });
        let kept = a.note.clone().unwrap_or_default();
        assert!(kept.contains("ветка nova/s12: 1 коммит не отправлен") && !kept.contains("Истори"), "{kept}");
        a.dismiss_note();
        assert_eq!(a.note, None);
    }

    #[test]
    fn a_chat_back_from_the_archive_says_so_and_sending_drops_the_note() {
        let mut a = crate::tests::app();
        a.note_unarchived("");
        assert!(a.note.as_deref().is_some_and(|n| n.starts_with("«Без названия» возвращён из архива")), "{:?}", a.note);
        a.composer.draft = crate::Draft::new("дальше");
        a.send();
        assert_eq!(a.note, None, "a message sent: the note has been read");
    }
}
