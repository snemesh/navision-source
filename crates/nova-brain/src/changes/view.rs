// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pane's side of the changes: what is shown, which file is chosen,
//! and when to read again. Nothing is read while the pane is closed. The
//! pane asks ([`BrainApp::want_changes`]) each time it is drawn; a read
//! starts only when what is shown is not of the shown session, of its last
//! finished tool call or turn, and of the chosen file — so a read comes with
//! opening the pane, with each call and turn the agent ends (its journal
//! replayed on attach too) and with a choice of a file, and never on its
//! own. One read at a time, on a short thread; its answer
//! comes through a channel and wakes the window.

use super::{journal, Ask, Chain, ChangesSource, SessionChanges, Unavailable};
use crate::BrainApp;
use std::sync::{
    mpsc::{channel, Receiver, Sender},
    Arc,
};

/// What a read was for: the session, its ended calls and turns, the chosen file.
type Key = (u64, u64, Option<String>);
type Answer = (Key, Result<SessionChanges, Unavailable>);

pub struct Changes {
    /// What is shown, and the session and the ends it is of.
    shown: Option<(u64, u64, SessionChanges)>,
    /// The file whose hunks are shown (as [`SessionChanges::files`] names it).
    pub selected: Option<String>,
    /// The pane's scroll from the top.
    pub scroll: f32,
    /// Comments on its lines, to send to the agent.
    pub notes: super::notes::Notes,
    /// The chat's folder as a tree, for «Файлы» ([`super::files`]).
    pub files: super::files::Files,
    /// A file was just chosen: the pane brings its diff, under the whole
    /// list, into view at its next frame (a branch's list can be long).
    pub reveal: bool,
    /// Tool calls and turns the shown session ended since the window took
    /// it in: each may have changed files.
    turns: u64,
    /// The last read started, so a read that found nothing is not run
    /// again every frame.
    asked: Option<Key>,
    /// Why the shown session's last read failed (a host that did not
    /// answer); what was shown before stays.
    failed: Option<String>,
    busy: bool,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    source: Arc<dyn ChangesSource>,
}

impl Default for Changes {
    fn default() -> Self {
        Self::over(Arc::new(Chain::standard()))
    }
}

impl Changes {
    /// Changes read from `source`.
    pub fn over(source: Arc<dyn ChangesSource>) -> Self {
        let (tx, rx) = channel();
        let (notes, files) = Default::default();
        Changes { shown: None, selected: None, scroll: 0.0, notes, files, reveal: false, turns: 0, asked: None, failed: None, busy: false, tx, rx, source }
    }

    /// What is shown; `None` before the first read of the session.
    pub fn shown(&self) -> Option<&SessionChanges> {
        self.shown.as_ref().map(|(_, _, c)| c)
    }

    /// Why the last read failed, if it did.
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Read again what failed (the pane's «Повторить»).
    pub fn retry(&mut self) {
        if self.failed.take().is_some() {
            self.asked = None;
        }
        self.files.retry();
    }

    /// A read is under way.
    pub fn reading(&self) -> bool {
        self.busy
    }

    /// The agent ended a tool call or a turn: what is shown may be old.
    pub(crate) fn stale(&mut self) {
        self.turns += 1;
        self.files.stale();
    }

    /// Choose the file whose hunks are shown.
    pub fn select(&mut self, path: &str) {
        self.selected = Some(path.to_string());
        self.reveal = true;
    }

    /// The read is due for `session`: what is shown is of another session,
    /// of before the last call or turn ended, or lacks the chosen file's hunks.
    fn due(&self, session: u64) -> Option<Key> {
        let key = (session, self.turns, self.selected.clone());
        let fresh = self.shown.as_ref().is_some_and(|(s, t, c)| *s == session && *t == self.turns && self.selected.as_deref().is_none_or(|f| c.has_hunks(f)));
        (!fresh && !self.busy && self.asked.as_ref() != Some(&key)).then_some(key)
    }

    /// Take the answers in; true when something changed.
    pub(crate) fn take(&mut self, current: Option<u64>) -> bool {
        let mut changed = self.files.take();
        while let Ok(((session, turns, _), found)) = self.rx.try_recv() {
            self.busy = false;
            changed = true;
            let found = match found {
                Ok(found) if current == Some(session) => found,
                Ok(_) => continue,
                Err(Unavailable::Failed(why)) if current == Some(session) => {
                    self.failed = Some(why);
                    continue;
                }
                Err(why) => {
                    tracing::debug!(?why, "no source has the session's changes");
                    continue;
                }
            };
            if self.selected.as_ref().is_none_or(|f| found.file(f).is_none()) {
                self.selected = found.files.first().map(|f| f.path.clone());
            }
            self.failed = None;
            self.shown = Some((session, turns, found));
        }
        changed
    }
}

impl BrainApp {
    /// The «Изменения» pane is drawn: read the shown session's changes if
    /// what is shown is not up to date. Never waits.
    pub fn want_changes(&mut self) {
        let Some(id) = self.current else {
            self.changes.shown = None;
            return;
        };
        self.changes.notes.keep_for(id);
        if self.changes.shown.as_ref().is_some_and(|(s, _, _)| *s != id) {
            self.changes.shown = None;
            self.changes.selected = None;
            self.changes.scroll = 0.0;
        }
        let Some(cwd) = self.current_info().map(|s| s.cwd.clone()) else { return };
        let Some(key) = self.changes.due(id) else { return };
        let ask = Ask { cwd: cwd.into(), focus: key.2.clone(), edits: journal::edits(&self.transcript) };
        let (source, tx, wake) = (self.changes.source.clone(), self.changes.tx.clone(), self.wake.clone());
        self.changes.asked = Some(key.clone());
        self.changes.busy = true;
        let spawned = nova_jobs::spawn("nova-brain-changes", wake, move || {
            let _ = tx.send((key, source.read(&ask)));
        });
        if let Err(err) = spawned {
            tracing::error!(%err, "cannot read the session's changes");
            self.changes.busy = false;
        }
    }

    /// Show the hunks of the file at `path`.
    pub fn select_change(&mut self, path: &str) {
        self.changes.select(path);
        self.want_changes();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Origin, Place};
    use super::*;
    use crate::FileDiff;
    use std::sync::Mutex;

    /// Two files; only the asked one's hunks, as git gives them.
    #[derive(Default)]
    struct Fake(Mutex<Vec<Option<String>>>);
    impl ChangesSource for Fake {
        fn read(&self, ask: &Ask) -> Result<SessionChanges, Unavailable> {
            self.0.lock().unwrap().push(ask.focus.clone());
            let focus = ask.focus.clone().unwrap_or_else(|| "a".into());
            let file = |p: &str| FileDiff { path: p.into(), added: 1, hunks: if p == focus { "+x\n".into() } else { String::new() }, ..FileDiff::default() };
            Ok(SessionChanges { place: Place::Folder(ask.cwd.clone()), files: vec![file("a"), file("b")], hunks_of: Some(focus), from: Origin::Git })
        }
    }

    #[test]
    fn reads_come_with_opening_a_choice_and_a_turn_and_not_by_themselves() {
        let fake = Arc::new(Fake::default());
        let mut c = Changes::over(fake.clone());
        let key = c.due(7).expect("nothing shown: due");
        c.asked = Some(key.clone());
        c.busy = true;
        assert_eq!(c.due(7), None, "one read at a time");
        let tx = c.tx.clone();
        let src = fake.clone();
        // The read, as the window's thread would do it, done before it is taken in.
        std::thread::spawn(move || tx.send((key, src.read(&Ask { cwd: "/p".into(), ..Ask::default() }))).unwrap()).join().unwrap();
        c.take(Some(7));
        assert_eq!(c.selected.as_deref(), Some("a"), "the first file is chosen");
        assert_eq!(c.due(7), None, "up to date: no read");
        c.select("b");
        assert!(c.due(7).is_some(), "b's hunks are still to be read");
        c.select("a");
        assert_eq!(c.due(7), None, "a's are here");
        c.stale();
        assert!(c.due(7).is_some(), "an ended call or turn reads again");
        assert!(c.due(8).is_some(), "another session reads its own");
    }

    #[test]
    fn an_answer_for_a_session_no_longer_shown_is_dropped() {
        let mut c = Changes::over(Arc::new(Fake::default()));
        c.busy = true;
        let found = Fake::default().read(&Ask::default());
        c.tx.send(((3, 0, None), found)).unwrap();
        assert!(c.take(Some(4)));
        assert!(c.shown().is_none() && !c.reading());
    }
}
