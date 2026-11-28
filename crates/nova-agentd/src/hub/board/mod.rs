// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's board in the service ([`nova_agent::board`],
//! `docs/system-brain/project-board.md`): the boards held in memory, who
//! asks of which and what they may write, and keeping each on the disk.
//!
//! Whose board: the user names the project; a project's dispatcher and a
//! session of a project ask of their own, found by the one rule of
//! [`super::scope`]. The system's dispatcher and a session of no project
//! have none. A session writes notes and settles its own; the plan is the
//! dispatcher's and the user's (the doors say so first, [`super::door`],
//! [`super::task_door`]; the hub checks again, since which project a
//! request is about is known only here).
//!
//! The boards are read once, as the service starts ([`Hub::set_boards`]).
//! A change is made in memory and answered at once; the board then goes to
//! a thread that writes it ([`Hub::save_boards`]), one at a time, the
//! latest state of each: the actor never waits for the disk, and nothing
//! runs while no board changes.

use super::{now_ms, Hub};
use crate::{actor::Msg, doors::Door, server::Client};
use nova_agent::{
    board::{
        digest::{Place, Reader},
        stand::Facts,
        store::{BoardStore, MemoryStore},
        view::{Ask, NoteChange, PlanChange, Tally, View},
        Author, Board, Note,
    },
    wire::{Message, State},
};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, PoisonError,
    },
};

mod told;
#[cfg(test)]
mod tests;

/// The boards the service holds and where they are kept.
pub(super) struct Boards {
    store: Arc<Mutex<Box<dyn BoardStore>>>,
    held: HashMap<String, Board>,
    /// The projects whose board changed since it was last given to the writer.
    unsaved: VecDeque<String>,
    /// The project whose board is being written now.
    writing: Option<String>,
    /// The planned works of each project that could start when last looked at ([`told`]).
    ready: HashMap<String, Vec<String>>,
    /// How many times the service's stop wrote the boards itself ([`Hub::keep_boards`]), counted under the store's
    /// lock: a writer's thread started before a stop holds an older board and writes nothing after it ([`write()`]).
    stops: Arc<AtomicU64>,
}

impl Boards {
    pub(super) fn note(&self, project: &str, id: u64) -> Option<&Note> {
        self.held.get(project)?.notes.iter().find(|n| n.id == id)
    }
}

/// A writer's thread writes `board`, the state as the stop count stood at `started`, unless the service's stop has
/// written the boards since: the stop wrote a later state of it, and this one over it would lose what came between.
fn write(store: &Mutex<Box<dyn BoardStore>>, board: &Board, stops: &AtomicU64, started: u64) -> Option<String> {
    let store = store.lock().unwrap_or_else(PoisonError::into_inner);
    if stops.load(Ordering::SeqCst) != started {
        return None;
    }
    store.save(board).err().map(|e| e.to_string())
}

impl Default for Boards {
    fn default() -> Self {
        let store: Box<dyn BoardStore> = Box::new(MemoryStore::default());
        let (store, held) = (Arc::new(Mutex::new(store)), HashMap::new());
        Boards { store, held, unsaved: VecDeque::new(), writing: None, ready: HashMap::new(), stops: Arc::default() }
    }
}

/// Who asks of a board, and of which project's.
struct Asker {
    project: String,
    author: Author,
    /// A session by a task's door: it settles only its own notes.
    task: Option<u64>,
}

impl Asker {
    fn reader(&self) -> Reader<'_> {
        Reader { session: self.author.session, profile: self.author.profile.as_deref() }
    }
}

impl Hub {
    /// Where the boards are kept from now on; those of the projects known
    /// now are read at once. Called as the service starts, before its
    /// actor runs: this reads the disk.
    pub fn set_boards(&mut self, store: Box<dyn BoardStore>) {
        let mut held = HashMap::new();
        for project in &self.catalog {
            match store.load(&project.id) {
                Ok(board) => drop(held.insert(project.id.clone(), board)),
                // Not held: the first write starts an empty one, and the store moves the unreadable file aside.
                Err(err) => tracing::warn!(project = %project.id, %err, "a project's board cannot be read"),
            }
        }
        // Sessions and their ledger goals have already been restored by Hub::new.
        for board in held.values_mut() {
            board.next_note = board.next_note.max(self.last_board_note(&board.project));
        }
        let ready = held.iter().map(|(project, board)| {
            let items = board.ready(&|s| self.board_facts(s)).into_iter().map(|item| item.id.clone()).collect();
            (project.clone(), items)
        }).collect();
        self.boards = Boards { store: Arc::new(Mutex::new(store)), held, unsaved: VecDeque::new(), writing: None, ready, stops: Arc::default() };
    }

    /// Board and promise files have separate writers. If a crash kept a note's
    /// delivery before its board snapshot, the next write must still use a fresh
    /// number. Saved receipts reserve the gap; they do not recreate a missing note.
    fn last_board_note(&self, project: &str) -> u64 {
        self.sessions.values().map(|s| s.updates.last_board_note(project)).max().unwrap_or_default()
    }

    /// Who `client` is to a board and whose board it asks of; `named`: the
    /// project the request names.
    fn board_asker(&self, client: &Client, named: Option<String>) -> Result<Asker, String> {
        let of_session = |id: u64| self.sessions.get(&id).map(|s| Author { session: Some(id), profile: s.info.profile.clone() });
        let (project, author, task) = match client.door {
            Door::Full => (named.clone().ok_or("name the project whose board it is")?, Author::default(), None),
            Door::Dispatcher => {
                let me = self.asking_dispatcher(client).ok_or("no dispatcher of this service asks")?;
                let project = self.project_of_dispatcher(me).ok_or("the system's dispatcher has no project, and so no board")?;
                (project.to_string(), of_session(me).unwrap_or_default(), None)
            }
            Door::Task => {
                let me = self.asking_task(client).ok_or("no task of this service asks")?;
                let info = self.sessions.get(&me).map(|s| &s.info).ok_or("no task of this service asks")?;
                let project = self.project_of(info).ok_or("this session is of no project, and so has no board")?;
                (project.to_string(), of_session(me).unwrap_or_default(), Some(me))
            }
        };
        if named.is_some_and(|named| named != project) {
            return Err("that is another project's board".into());
        }
        match self.catalog.iter().any(|p| p.id == project) {
            true => Ok(Asker { project, author, task }),
            false => Err(format!("no project {project}")),
        }
    }

    /// What the board says of a work's session.
    pub(super) fn board_facts(&self, session: u64) -> Option<Facts> {
        let info = &self.sessions.get(&session)?.info;
        Some(Facts { at_work: info.state == State::Working, waits: info.waits_for_user(), goal: info.goal.as_ref().map(|g| g.status) })
    }

    /// Project `project`'s board as it is held now, if it has one.
    pub(super) fn board_held(&self, project: &str) -> Option<&Board> {
        self.boards.held.get(project)
    }

    /// Every board the service holds in a line, for the windows that follow
    /// the session list ([`super::listing`]), by project.
    pub(super) fn board_tallies(&self) -> Vec<Tally> {
        let mut all: Vec<Tally> = self.boards.held.values().map(|board| Tally::of(board, &|s| self.board_facts(s))).collect();
        all.sort_by(|a, b| a.project.cmp(&b.project));
        all
    }

    /// Where a work's session is: its folder, and its branch when the folder is a worktree of its own.
    pub(super) fn board_place(&self, session: u64) -> Option<Place> {
        let cwd = &self.sessions.get(&session)?.info.cwd;
        let branch = nova_agent::worktree::Tree::of(Path::new(cwd)).map(|tree| tree.branch()).unwrap_or_default();
        Some(Place { branch, folder: cwd.clone() })
    }

    /// `asker`'s project's board as it sees it, `wrote` named.
    fn board_seen(&self, asker: &Asker, wrote: String) -> Message {
        let empty = Board::of(&asker.project);
        let board = self.boards.held.get(&asker.project).unwrap_or(&empty);
        let name = self.catalog.iter().find(|p| p.id == asker.project).map_or("", |p| p.name.as_str());
        let view = View::of(board, name, asker.reader(), &|s| self.board_facts(s), &|s| self.board_place(s));
        Message::Board { board: Box::new(view), wrote }
    }

    /// [`nova_agent::wire::Request::Board`]: what `client` asks of a board.
    pub(super) fn board_asked(&mut self, client: &Client, project: Option<String>, ask: Ask) -> Result<Message, String> {
        match ask {
            Ask::Read => self.board(client, project),
            Ask::Plan(change) => self.plan(client, project, change),
            Ask::Start { item, id } => self.plan_start(client, &item, id),
            Ask::Note(note) => self.board_note(client, project, note),
            Ask::Settle { id, why, kept } => self.settle_note(client, project, id, &why, kept),
        }
    }

    /// [`Ask::Read`].
    fn board(&self, client: &Client, project: Option<String>) -> Result<Message, String> {
        let asker = self.board_asker(client, project)?;
        Ok(self.board_seen(&asker, String::new()))
    }

    /// `asker`'s project's board changed by `change`, whole or not at all: what it wrote.
    fn board_write(&mut self, asker: &Asker, change: impl FnOnce(&mut Board) -> Result<String, String>) -> Result<Message, String> {
        let mut board = self.boards.held.get(&asker.project).cloned().unwrap_or_else(|| Board {
            next_note: self.last_board_note(&asker.project), ..Board::of(&asker.project)
        });
        let wrote = change(&mut board)?;
        Ok(self.board_written(asker, board, wrote))
    }

    fn board_written(&mut self, asker: &Asker, board: Board, wrote: String) -> Message {
        self.boards.held.insert(asker.project.clone(), board);
        self.board_changed(&asker.project);
        // What may start is remembered as it is now: the asker just wrote it and needs no news of it.
        self.board_ready_told(&asker.project, false);
        self.board_seen(asker, wrote)
    }

    /// [`Ask::Plan`]: the project's dispatcher and the user.
    fn plan(&mut self, client: &Client, project: Option<String>, change: PlanChange) -> Result<Message, String> {
        let asker = self.board_asker(client, project)?;
        if asker.task.is_some() {
            return Err("a project's plan is its dispatcher's".into());
        }
        if change.is_empty() {
            return Err("nothing to write: name the project's goal, a work, or a work to drop".into());
        }
        let (author, now) = (asker.author.clone(), now_ms());
        let (mut planned, new) = (None, change.item.as_ref().is_some_and(|i| i.id.is_none()));
        let seen = self.board_write(&asker, |board| {
            let mut wrote = Vec::new();
            if let Some(goal) = &change.goal {
                board.set_goal(goal)?;
                board.goal_author = Some(author.clone());
            }
            if let Some(item) = change.item.clone() {
                let id = board.plan(item, author, now)?;
                planned = Some(id.clone());
                wrote.push(id);
            }
            if let Some(id) = &change.drop {
                board.drop_item(id, &change.why, now)?;
                wrote.push(id.trim().to_string());
            }
            Ok(wrote.join(", "))
        })?;
        // The plan is the dispatcher's: what the user changed in it, it hears.
        if client.door == Door::Full {
            let goal = change.goal.is_some().then(|| self.boards.held.get(&asker.project).map(|b| b.goal.clone()).unwrap_or_default());
            let dropped = change.drop.as_deref().map(|id| (id.trim(), change.why.trim()));
            self.board_plan_told(&asker.project, goal.as_deref(), planned.as_deref().map(|id| (id, new)), dropped);
        }
        Ok(seen)
    }

    /// [`Ask::Start`]: session `id` does work
    /// `item` from now on, and the work's goal becomes the session's ledger
    /// entry. The session is of the board's project; a dispatcher names
    /// its own task only (its door says so).
    fn plan_start(&mut self, client: &Client, item: &str, id: u64) -> Result<Message, String> {
        let of = self.sessions.get(&id).map(|s| &s.info).and_then(|info| self.project_of(info)).map(String::from);
        let asker = match client.door {
            Door::Task => return Err("a project's plan is its dispatcher's".into()),
            Door::Dispatcher => self.board_asker(client, None)?,
            Door::Full => self.board_asker(client, Some(of.clone().ok_or_else(|| format!("session {id} is of no project"))?))?,
        };
        if of.as_deref() != Some(asker.project.as_str()) {
            return Err(format!("session {id} is not of this project"));
        }
        // Tried on a copy first: the goal is written only for a work that does start.
        let mut tried = self.boards.held.get(&asker.project).cloned().unwrap_or_else(|| Board::of(&asker.project));
        // A work whose task is gone with no end written is told «start it again»: it may.
        tried.release_gone(&|s| self.board_facts(s), now_ms());
        let title = tried.item(item).map(|work| work.title.clone()).unwrap_or_default();
        let (goal, done_when) = tried.start(item, id)?;
        let goal = if goal.trim().is_empty() { title } else { goal };
        self.assign_board_goal(client, id, &goal, &done_when)?;
        Ok(self.board_written(&asker, tried, item.trim().to_string()))
    }

    /// [`Ask::Note`]: a note by the asker.
    fn board_note(&mut self, client: &Client, project: Option<String>, note: NoteChange) -> Result<Message, String> {
        let asker = self.board_asker(client, project)?;
        let (author, now) = (asker.author.clone(), now_ms());
        let seen = self.board_write(&asker, |board| board.note(note.kind, &note.text, &note.about, &note.for_items, author, now).map(|id| format!("#{id}")))?;
        let written = self.boards.held.get(&asker.project).map_or(0, |board| board.next_note);
        self.board_note_told(&asker.project, written);
        Ok(seen)
    }

    /// [`Ask::Settle`]: a session its own note, the dispatcher and the user any.
    fn settle_note(&mut self, client: &Client, project: Option<String>, id: u64, why: &str, kept: Option<String>) -> Result<Message, String> {
        let asker = self.board_asker(client, project)?;
        let (only, now) = (asker.task, now_ms());
        self.board_write(&asker, |board| board.settle(id, only, why, kept, now).map(|()| format!("#{id}")))
    }

    /// Session `info` went to the archive: the work it did ends as its
    /// ledger said — or, with its goal open, waits for the project's
    /// dispatcher, who hears of it at once ([`Board::close`]).
    pub(super) fn board_session_closed(&mut self, info: &nova_agent::wire::SessionInfo) {
        let Some(project) = self.project_of(info).map(String::from) else { return };
        let Some(board) = self.boards.held.get_mut(&project) else { return };
        let author = Author { session: Some(info.id), profile: info.profile.clone() };
        if !board.close_from(info.id, info.goal.as_ref(), Some(author), now_ms()) {
            return;
        }
        let unsettled = board.items.iter().find(|i| i.session == Some(info.id) && i.unsettled()).map(|i| format!("{} «{}»", i.id, i.title));
        self.board_changed(&project);
        if let Some(work) = unsettled {
            self.board_unsettled_told(&project, &work, info.id);
        }
        self.board_ready_told(&project, true);
    }

    /// Session `id` is back from the archive ([`super::archive`]): the work
    /// it left with its goal open is its own again ([`Board::reopen`]), with
    /// the goal its dispatcher wrote on the board meanwhile, if it did.
    pub(super) fn board_session_back(&mut self, id: u64) {
        let Some(project) = self.sessions.get(&id).and_then(|s| self.project_of(&s.info)).map(String::from) else { return };
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let Some(back) = self.boards.held.get_mut(&project).and_then(|b| b.reopen_with_goal(id)) else { return };
        if let Some((goal, done_when)) = back.replanned {
            // Repeating an unchanged plan must keep the entry's judgment, notes and history.
            if !slot.info.goal.as_ref().is_some_and(|old| old.goal == goal && old.done_when == done_when) {
                slot.assign_board_goal(&goal, &done_when);
                self.store.save(&slot.info, false);
            }
        }
        self.board_changed(&project);
    }

    /// Project `project`'s board changed in memory: it is owed to the disk.
    fn board_changed(&mut self, project: &str) {
        if !self.boards.unsaved.iter().any(|p| p == project) {
            self.boards.unsaved.push_back(project.to_string());
        }
        self.save_boards();
    }

    /// Gives the next changed board to a thread that writes it; one at a
    /// time, so a later state is never written before an earlier one.
    fn save_boards(&mut self) {
        if self.boards.writing.is_some() {
            return;
        }
        let Some(project) = self.boards.unsaved.pop_front() else { return };
        let Some(board) = self.boards.held.get(&project).cloned() else { return self.save_boards() };
        let (store, inbox) = (self.boards.store.clone(), self.inbox.clone());
        let name = project.clone();
        let (stops, started) = (self.boards.stops.clone(), self.boards.stops.load(Ordering::SeqCst));
        let spawned = nova_panic::spawn("nova-board", move || {
            let error = write(&store, &board, &stops, started);
            let _ = inbox.send(Msg::BoardSaved { project: name, error });
        });
        match spawned {
            Ok(_) => self.boards.writing = Some(project),
            // Kept in memory; written with its next change.
            Err(err) => tracing::warn!(%project, %err, "no thread to write a project's board"),
        }
    }

    /// A board was written, or could not be: the next one goes.
    pub(crate) fn on_board_saved(&mut self, project: String, error: Option<String>) {
        if let Some(err) = error {
            // Kept in memory and written again with its next change: a full disk must not spin here.
            tracing::warn!(%project, %err, "a project's board is not written");
        }
        self.boards.writing = None;
        self.save_boards();
    }

    /// The service stops ([`Hub::shutdown`]): every board not written yet is
    /// written here, on the actor, as the journals are — the writer's thread
    /// would die with the process. The store's lock waits for a write that
    /// is going; the board it writes is written again, in case its thread
    /// had not come to the lock yet — and that thread, coming to the lock
    /// after this, writes nothing ([`write()`]): its board is the older one.
    /// Bounded by the stop's own wait (`main`).
    pub(super) fn keep_boards(&mut self) {
        let owed: Vec<String> = self.boards.writing.take().into_iter().chain(self.boards.unsaved.drain(..)).collect();
        if owed.is_empty() {
            return;
        }
        let store = self.boards.store.lock().unwrap_or_else(PoisonError::into_inner);
        self.boards.stops.fetch_add(1, Ordering::SeqCst);
        for board in owed.iter().filter_map(|project| self.boards.held.get(project)) {
            if let Err(err) = store.save(board) {
                tracing::warn!(project = %board.project, %err, "a project's board is not written as the service stops");
            }
        }
    }
}
