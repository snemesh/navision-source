// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Putting the CLIs' own sessions away from the sidebar ([`crate::history`])
//! and bringing them back: a row's «Убрать в архив», a group's «Скрыть
//! неактивные сессии» ([`sweep`]), «Показать скрытые» and «Вернуть из архива».
//!
//! A session put away is archived as its app archives it — Claude Desktop's
//! `isArchived` in every profile's file of it ([`hands::Hands::archive`],
//! [`nova_agent::history::shelve`]) — so it goes from that app's sidebar
//! too. The Помощник does not rely on that alone: a Claude Desktop that is
//! running keeps its sessions in memory and writes its own state back when
//! it next saves one, and a terminal's or Codex's session has no app
//! archive at all. So the window keeps its own list ([`store`]): the
//! session's id and its time then. Worked on again later (a newer time),
//! it is shown again, as Claude Desktop unarchives a session that runs.
//! Nothing is deleted: no session file, no worktree.
//!
//! The apps' files are touched on a thread that tells them press after
//! press ([`tell`]), which ends with its work and wakes the window; nothing
//! runs while nobody presses anything.

pub mod hands;
pub mod store;
pub mod sweep;
mod tell;

use crate::history::Past;
use crate::tree::GroupId;
use crate::BrainApp;
use crate::words::shelf as w;
use hands::Hands;
use nova_agent::Provider;
use std::{
    collections::HashSet,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
};
use store::{ShelfStore, Shelved};

/// A session's time as its app says it and as its CLI's file says it are
/// a moment apart (the file is written just after the turn the app counts):
/// within this, a session put away has not been worked on since.
const SLACK_MS: i64 = 60_000;

/// What a thread of the shelf brings back.
pub(crate) enum Done {
    /// The apps were told: the first error, if one failed.
    Told(Option<String>),
}

/// The sessions put away, and what the window does with them now.
pub struct Shelf {
    shelved: Shelved,
    store: Box<dyn ShelfStore>,
    hands: Arc<dyn Hands>,
    /// Groups whose put-away sessions are shown, in their «История».
    showing: HashSet<GroupId>,
    /// The last sessions put away and the note that said so: its «Вернуть»
    /// brings them back while that note is shown.
    pub(crate) undo: Option<(String, Vec<String>)>,
    done: (Sender<Done>, Receiver<Done>),
    teller: tell::Teller,
}

impl Default for Shelf {
    fn default() -> Self {
        Shelf {
            shelved: Shelved::new(),
            store: Box::new(store::MemoryStore::default()),
            hands: Arc::new(hands::Away),
            showing: HashSet::new(),
            undo: None,
            done: channel(),
            teller: tell::Teller::default(),
        }
    }
}

impl std::fmt::Debug for Shelf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shelf").field("shelved", &self.shelved).field("showing", &self.showing).finish()
    }
}

impl Shelf {
    /// `p` is put away and has not been worked on since.
    pub fn hides(&self, p: &Past) -> bool {
        self.shelved.get(&p.id).is_some_and(|at| p.updated <= at + SLACK_MS)
    }

    /// The put-away sessions of `group` are shown.
    pub fn shows(&self, group: &GroupId) -> bool {
        self.showing.contains(group)
    }
}

impl BrainApp {
    /// Keep what is put away in `store` from now on, and do the outside
    /// work with `hands` — the window: a file of its state and this
    /// computer ([`hands::Local`]); until then nothing outside is touched.
    pub fn keep_shelf(&mut self, store: Box<dyn ShelfStore>, hands: Arc<dyn Hands>) {
        self.shelf.shelved = store.load();
        self.shelf.store = store;
        self.shelf.hands = hands;
    }

    pub fn shelf(&self) -> &Shelf {
        &self.shelf
    }

    /// The CLI session `id` of the list, as the list has it now.
    pub fn past(&self, id: &str) -> Option<&Past> {
        self.pasts.list.iter().find(|p| p.id == id)
    }

    /// Put CLI session `id` away (a row's «Убрать в архив»): gone from the sidebar, and from its app's.
    pub fn put_away(&mut self, id: &str) {
        let Some(p) = self.past(id).cloned() else { return };
        self.put_away_all(std::slice::from_ref(&p));
        self.note = Some(w::one_put_away(&shown_title(&p.title)));
        self.shelf.undo = Some((self.note.clone().unwrap_or_default(), vec![p.id]));
    }

    /// Bring CLI session `id` back from the archive (its row's «Вернуть из архива»).
    pub fn bring_back(&mut self, id: &str) {
        let title = self.past(id).map(|p| shown_title(&p.title)).unwrap_or_default();
        if self.bring_back_all(&[id.to_string()]) > 0 {
            self.note = Some(w::one_back(&title));
        }
    }

    /// How many sessions the note's «Вернуть» brings back: those it says
    /// were put away, while it is shown.
    pub fn undo_count(&self) -> Option<usize> {
        let (said, ids) = self.shelf.undo.as_ref()?;
        (self.note.as_deref() == Some(said.as_str())).then_some(ids.len())
    }

    /// The note's «Вернуть»: what it says was put away comes back.
    pub fn undo_put_away(&mut self) {
        if self.undo_count().is_none() {
            return;
        }
        let Some((_, ids)) = self.shelf.undo.take() else { return };
        let n = self.bring_back_all(&ids);
        self.note = Some(w::back_n(&w::sessions(n)));
    }

    /// Bring `ids` back, kept at once; their apps are told on a thread. How many were put away.
    fn bring_back_all(&mut self, ids: &[String]) -> usize {
        let back: Vec<&String> = ids.iter().filter(|id| self.shelf.shelved.remove(id.as_str()).is_some()).collect();
        if back.is_empty() {
            return 0;
        }
        self.shelf.store.save(&self.shelf.shelved);
        let told = back.iter().map(|id| (self.past(id).map_or(Provider::CLAUDE, |p| p.provider), id.to_string())).collect();
        self.tell_apps(told, false);
        back.len()
    }

    /// «Показать скрытые» of `group`, or «Не показывать скрытые».
    pub fn toggle_shelved_shown(&mut self, group: &GroupId) {
        if !self.shelf.showing.remove(group) {
            self.shelf.showing.insert(group.clone());
        }
    }

    /// Put `pasts` away, kept at once; their apps are told on a thread.
    pub(crate) fn put_away_all(&mut self, pasts: &[Past]) {
        if pasts.is_empty() {
            return;
        }
        for p in pasts {
            self.shelf.shelved.insert(p.id.clone(), p.updated);
        }
        self.shelf.store.save(&self.shelf.shelved);
        self.tell_apps(pasts.iter().map(|p| (p.provider, p.id.clone())).collect(), true);
    }

    /// Put CLI `sessions` away as of `at` (Unix ms), the list having them
    /// or not (a chat erased for good: its CLI session is open there until
    /// the service closes it). Worked on after `at`, one shows again.
    pub(crate) fn put_away_sessions(&mut self, sessions: Vec<(Provider, String)>, at: i64) {
        let sessions: Vec<(Provider, String)> = sessions.into_iter().filter(|(_, id)| !id.is_empty()).collect();
        if sessions.is_empty() {
            return;
        }
        for (_, id) in &sessions {
            self.shelf.shelved.insert(id.clone(), at);
        }
        self.shelf.store.save(&self.shelf.shelved);
        self.tell_apps(sessions, true);
    }

    /// Set the apps' own archive of `sessions` to `archived`, off the
    /// window's thread and after what earlier presses asked of them.
    fn tell_apps(&self, sessions: Vec<(Provider, String)>, archived: bool) {
        let shelf = &self.shelf;
        shelf.teller.tell((sessions, archived), shelf.hands.clone(), shelf.done.0.clone(), self.wake.clone());
    }

    /// What the shelf's threads brought; true when something changed.
    pub(crate) fn take_shelf(&mut self) -> bool {
        let mut changed = false;
        while let Ok(done) = self.shelf.done.1.try_recv() {
            changed = true;
            match done {
                Done::Told(Some(err)) => self.status = Some(w::app_not_told(&err)),
                Done::Told(None) => {}
            }
        }
        changed
    }
}

/// A session's title as a line says it.
fn shown_title(title: &str) -> String {
    if title.trim().is_empty() {
        crate::title::untitled().to_string()
    } else {
        crate::title::shown(title)
    }
}

#[cfg(test)]
mod tests;
