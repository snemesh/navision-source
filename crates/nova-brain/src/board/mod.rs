// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Доска проекта» page of the Помощник window, as a model: a project's
//! board ([`nova_agent::board`], `docs/system-brain/project-board.md`) the
//! user reads and writes in place of the chat — the project's goal, the plan
//! of works with where each stands and who does it, the notes — and the
//! panel where one work is looked at and changed. `docs/BRAIN-UI.md`,
//! «Доска проекта».
//!
//! The service holds the board and is its only writer: the page reads and
//! writes it by the user's door ([`ask`], a connection and a short thread
//! of its own per request, as «Освободить место» does), and every write is
//! answered with the board as it is now. The windows that follow the
//! session list hear each board in a line ([`Tally`]) after the whole list
//! and whenever one changes — written on, or a work's session moved — so
//! the sidebar shows the plan's progress and an open page reads its board
//! again only then. Nothing here wakes on its own.

mod form;
mod shown;
#[cfg(test)]
mod tests;

pub use form::{Field, NoteForm, Panel};
pub use nova_agent::board::{
    stand::Stand,
    view::{Tally, Told, View, Work},
    Kind,
};
pub use shown::{Line, PanelLine, Tone};

use crate::words::board as w;
use crate::{BrainApp, Draft, Effect, Key, Layout, Mods};
use nova_agent::{
    board::view::{Ask, NoteChange, PlanChange},
    client::Client,
    wire::{Message, Request},
    Waker,
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::mpsc::{channel, Receiver},
};

/// What the request with the service now is, and so what its answer closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    Read,
    Goal,
    Work,
    Drop,
    Note,
    Remove,
}

/// The page.
#[derive(Debug, Default)]
pub struct BoardPage {
    socket: PathBuf,
    pub open: bool,
    /// The project whose board it is (its id).
    pub project: String,
    /// The board as the service last told it; `None` before it came.
    pub view: Option<View>,
    /// What the service is asked now.
    pub pending: Option<Pending>,
    /// What is wrong, in the user's words; the forms stay as typed.
    pub status: Option<String>,
    /// The project's goal being written.
    pub goal: Option<Draft>,
    /// One work looked at and changed, or a new one ([`Panel`]).
    pub panel: Option<Panel>,
    pub note: NoteForm,
    /// A note being taken off: its number and why.
    pub removing: Option<(u64, Draft)>,
    /// «Показать завершённые»: works that ended are listed too.
    pub ended: bool,
    /// The field with the keys.
    pub focus: Option<Field>,
    /// How far the page is scrolled from its top.
    pub scroll: f32,
    /// Every project's board in a line, as the service told them.
    pub tallies: BTreeMap<String, Tally>,
    /// A read is wanted once the request now is answered.
    again: bool,
    /// The work whose panel the write now was made from (`None`: a new
    /// work's): its answer closes that panel, not one opened since.
    wrote: Option<Option<String>>,
    rx: Option<Receiver<Result<View, String>>>,
}

impl BoardPage {
    pub fn new(socket: PathBuf) -> BoardPage {
        BoardPage { socket, ..BoardPage::default() }
    }

    /// Whether a write is with the service: the page's buttons wait.
    pub fn busy(&self) -> bool {
        self.pending.is_some_and(|p| p != Pending::Read)
    }

    /// Whether the board shown is older than the service's line of it.
    fn behind(&self, t: &Tally) -> bool {
        let Some(v) = &self.view else { return true };
        v.revision != t.revision || v.works.iter().map(|w| w.stand).ne(t.stands.iter().copied())
    }

    /// The draft of `field`, if it is on the page now.
    pub fn draft(&self, field: Field) -> Option<&Draft> {
        match field {
            Field::Goal => self.goal.as_ref(),
            Field::Note => Some(&self.note.text),
            Field::Removal => self.removing.as_ref().map(|(_, d)| d),
            _ => self.panel.as_ref().and_then(|p| p.draft(field)),
        }
    }

    pub fn draft_mut(&mut self, field: Field) -> Option<&mut Draft> {
        match field {
            Field::Goal => self.goal.as_mut(),
            Field::Note => Some(&mut self.note.text),
            Field::Removal => self.removing.as_mut().map(|(_, d)| d),
            _ => self.panel.as_mut().and_then(|p| p.draft_mut(field)),
        }
    }

    /// The fields on the page now, in Tab order.
    pub fn fields(&self) -> Vec<Field> {
        let mut all = Vec::new();
        if self.goal.is_some() {
            all.push(Field::Goal);
        }
        if let Some(p) = &self.panel {
            all.extend(p.fields());
        }
        all.push(Field::Note);
        if self.removing.is_some() {
            all.push(Field::Removal);
        }
        all
    }
}

/// `ask` of project `project`'s board on a connection of its own to the
/// service at `socket`; the board (or why there is none) comes on the
/// receiver, and `wake` wakes the window then.
fn ask(socket: PathBuf, project: String, ask: Ask, wake: Waker) -> Receiver<Result<View, String>> {
    let (tx, rx) = channel();
    let send = tx.clone();
    let request = Request::Board { project: Some(project), ask };
    let spawned = nova_jobs::spawn("nova-brain-board", wake, move || {
        let got = Client::connect(&socket, None).and_then(|(mut client, _)| client.request(&request)).map_err(|e| e.to_string()).and_then(|m| match m {
            Message::Board { board, .. } => Ok(*board),
            // An older service cannot read the request: it names what it did not know.
            Message::Error { message } if message.contains("unknown variant") => Err(w::old_service().into()),
            Message::Error { message } => Err(message),
            other => Err(format!("unexpected reply: {other:?}")),
        });
        let _ = send.send(got);
    });
    if let Err(err) = spawned {
        let _ = tx.send(Err(err.to_string()));
    }
    rx
}

impl BrainApp {
    pub fn board(&self) -> &BoardPage {
        &self.board
    }

    pub fn board_mut(&mut self) -> &mut BoardPage {
        &mut self.board
    }

    /// Show project `project`'s board in place of the chat and the other
    /// pages; it is read at once.
    pub fn open_board(&mut self, project: &str) {
        self.close_kit();
        self.profiles.hide();
        self.projects.close();
        self.close_tasks_page();
        self.close_reclaim();
        let page = &mut self.board;
        if page.project != project {
            let (socket, tallies) = (std::mem::take(&mut page.socket), std::mem::take(&mut page.tallies));
            *page = BoardPage { socket, tallies, project: project.to_string(), ..BoardPage::default() };
        }
        page.open = true;
        page.status = None;
        self.board_read();
    }

    /// The page open on `view`, as if the service had just told it (a
    /// window's tests draw it so).
    pub fn show_board(&mut self, view: View) {
        let page = &mut self.board;
        page.open = true;
        page.project = view.project.clone();
        page.view = Some(view);
    }

    /// Back to the chat; what was typed stays for the next time the same
    /// board opens.
    pub fn close_board(&mut self) {
        self.board.open = false;
        self.board.focus = None;
    }

    /// Ask the service for the board; after the request now, if there is one.
    pub fn board_read(&mut self) {
        if self.board.pending.is_some() {
            self.board.again = true;
            return;
        }
        if self.board.view.is_none() {
            self.board.status = Some(w::reading().into());
        }
        self.board_ask(Pending::Read, Ask::Read);
    }

    fn board_ask(&mut self, pending: Pending, asked: Ask) {
        let page = &mut self.board;
        page.pending = Some(pending);
        page.rx = Some(ask(page.socket.clone(), page.project.clone(), asked, self.wake.clone()));
    }

    /// A write, unless one is with the service already.
    fn board_write(&mut self, pending: Pending, asked: Ask) {
        if self.board.busy() {
            return;
        }
        if self.board.pending == Some(Pending::Read) {
            // The write's answer is the board as it is then: the read is not needed.
            self.board.again = false;
        }
        self.board.status = None;
        self.board.wrote = matches!(pending, Pending::Work | Pending::Drop).then(|| self.board.panel.as_ref().and_then(|p| p.work.clone()));
        self.board_ask(pending, asked);
    }

    /// The service's answer, if it came; true when it did.
    pub(crate) fn take_board(&mut self) -> bool {
        let page = &mut self.board;
        let Some(got) = page.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else { return false };
        page.rx = None;
        let done = page.pending.take();
        let wrote = page.wrote.take();
        match got {
            Ok(view) => {
                page.status = None;
                page.view = Some(view);
                match done {
                    Some(Pending::Goal) => page.goal = None,
                    // The panel of another work, opened meanwhile, stays (#2274).
                    Some(Pending::Work | Pending::Drop) if wrote == page.panel.as_ref().map(|p| p.work.clone()) => page.panel = None,
                    Some(Pending::Work | Pending::Drop) => {}
                    Some(Pending::Note) => page.note.written(),
                    Some(Pending::Remove) => page.removing = None,
                    Some(Pending::Read) | None => {}
                }
                if page.focus.is_some_and(|f| page.draft(f).is_none()) {
                    page.focus = None;
                }
            }
            Err(err) if done == Some(Pending::Read) => page.status = Some(w::not_read(&err)),
            Err(err) => page.status = Some(w::not_saved(&err)),
        }
        if std::mem::take(&mut page.again) {
            self.board_read();
        }
        true
    }

    /// What the service told of the boards: every one after the whole
    /// list, then those that changed. The board shown is read again if it
    /// changed.
    pub fn board_heard(&mut self, tallies: Vec<Tally>) {
        let page = &mut self.board;
        let mut stale = false;
        for t in tallies {
            stale |= page.open && t.project == page.project && page.behind(&t);
            page.tallies.insert(t.project.clone(), t);
        }
        if stale {
            self.board_read();
        }
    }

    /// The service was away and is back: what it tells next is every board.
    pub(crate) fn boards_relisted(&mut self) {
        self.board.tallies.clear();
    }

    /// The goal, to be written.
    pub fn board_edit_goal(&mut self) {
        let goal = self.board.view.as_ref().map(|v| v.goal.clone()).unwrap_or_default();
        let mut draft = Draft::new(&goal);
        draft.select_all();
        self.board.goal = Some(draft);
        self.board.focus = Some(Field::Goal);
    }

    pub fn board_cancel_goal(&mut self) {
        self.board.goal = None;
        self.board.focus = None;
    }

    /// «Сохранить» the goal; the same goal, or none, writes nothing.
    pub fn board_save_goal(&mut self) {
        let Some(goal) = self.board.goal.as_ref().map(|d| d.text().trim().to_string()) else { return };
        let was = self.board.view.as_ref().map(|v| v.goal.as_str()).unwrap_or_default();
        if goal.is_empty() || goal == was {
            return self.board_cancel_goal();
        }
        self.board_write(Pending::Goal, Ask::Plan(PlanChange { goal: Some(goal), ..PlanChange::default() }));
    }

    /// A work's row: its panel opens, or closes if it is open.
    pub fn board_pick(&mut self, id: &str) {
        if self.board.panel.as_ref().is_some_and(|p| p.work.as_deref() == Some(id)) {
            return self.board_close_panel();
        }
        let Some(work) = self.board.view.as_ref().and_then(|v| v.works.iter().find(|w| w.item.id == id)) else { return };
        self.board.panel = Some(Panel::of(&work.item));
        self.board.focus = None;
    }

    /// «Добавить работу»: the panel, empty.
    pub fn board_new_work(&mut self) {
        self.board.panel = Some(Panel::default());
        self.board.focus = Some(Field::Title);
    }

    pub fn board_close_panel(&mut self) {
        self.board.panel = None;
        if self.board.focus.is_some_and(Field::in_panel) {
            self.board.focus = None;
        }
    }

    /// A work's chip under «Начинать после»: in, or out.
    pub fn board_toggle_after(&mut self, id: &str) {
        if let Some(p) = self.board.panel.as_mut() {
            p.toggle_after(id);
        }
    }

    /// «Сохранить» / «Добавить в план»: what the panel changed, or the new
    /// work. A new work needs its title; nothing changed closes the panel.
    pub fn board_save_work(&mut self) {
        let Some(panel) = &self.board.panel else { return };
        let item = self.board.view.as_ref().and_then(|v| panel.work.as_deref().and_then(|id| v.works.iter().find(|w| w.item.id == id)));
        match panel.plan(item.map(|w| &w.item)) {
            Err(why) => {
                self.board.status = Some(why);
                self.board.focus = Some(Field::Title);
            }
            Ok(None) => self.board_close_panel(),
            Ok(Some(plan)) => self.board_write(Pending::Work, Ask::Plan(PlanChange { item: Some(plan), ..PlanChange::default() })),
        }
    }

    /// «Убрать из плана…»: the panel asks why.
    pub fn board_drop_ask(&mut self) {
        if let Some(p) = self.board.panel.as_mut().filter(|p| p.work.is_some()) {
            p.dropping = Some(Draft::default());
            self.board.focus = Some(Field::DropWhy);
        }
    }

    pub fn board_drop_cancel(&mut self) {
        if let Some(p) = self.board.panel.as_mut() {
            p.dropping = None;
        }
        if self.board.focus == Some(Field::DropWhy) {
            self.board.focus = None;
        }
    }

    /// «Убрать из плана», with why.
    pub fn board_drop(&mut self) {
        let Some((id, why)) = self.board.panel.as_ref().and_then(|p| Some((p.work.clone()?, p.dropping.as_ref()?.text().trim().to_string()))) else { return };
        if why.is_empty() {
            self.board.status = Some(w::say_why().into());
            self.board.focus = Some(Field::DropWhy);
            return;
        }
        self.board_write(Pending::Drop, Ask::Plan(PlanChange { drop: Some(id), why, ..PlanChange::default() }));
    }

    /// The kind of the note being written.
    pub fn board_kind(&mut self, kind: Kind) {
        self.board.note.kind = kind;
    }

    /// The note's «для»: a work in or out, or `None` — for all, none named.
    pub fn board_for(&mut self, work: Option<&str>) {
        self.board.note.toggle_for(work);
    }

    /// «Записать»: the note goes on the board; an empty one does not.
    pub fn board_write_note(&mut self) {
        let note = &self.board.note;
        let text = note.text.text().trim().to_string();
        if text.is_empty() {
            self.board.focus = Some(Field::Note);
            return;
        }
        let change = NoteChange { kind: note.kind, text, about: Vec::new(), for_items: note.for_items.clone() };
        self.board_write(Pending::Note, Ask::Note(change));
    }

    /// A note's «Убрать»: it asks why.
    pub fn board_remove_ask(&mut self, id: u64) {
        self.board.removing = Some((id, Draft::default()));
        self.board.focus = Some(Field::Removal);
    }

    pub fn board_remove_cancel(&mut self) {
        self.board.removing = None;
        if self.board.focus == Some(Field::Removal) {
            self.board.focus = None;
        }
    }

    /// «Убрать», with why.
    pub fn board_remove(&mut self) {
        let Some((id, why)) = self.board.removing.as_ref().map(|(id, d)| (*id, d.text().trim().to_string())) else { return };
        if why.is_empty() {
            self.board.status = Some(w::say_why().into());
            self.board.focus = Some(Field::Removal);
            return;
        }
        self.board_write(Pending::Remove, Ask::Settle { id, why, kept: None });
    }

    /// «Показать завершённые» / «Скрыть завершённые».
    pub fn board_toggle_ended(&mut self) {
        self.board.ended = !self.board.ended;
    }

    /// A key for the field with the keys; `layout`: the note's lines as
    /// drawn (the others are one line). False when it is the page's: Esc,
    /// Enter in a one-line field, ⌘Enter anywhere.
    pub fn board_key(&mut self, key: Key, mods: Mods, layout: &dyn Layout) -> (bool, Option<Effect>) {
        let Some(field) = self.board.focus else { return (false, None) };
        let Some(draft) = self.board.draft_mut(field) else { return (false, None) };
        form::key(draft, field, key, mods, layout)
    }

    /// Text pasted or dictated into the field with the keys; a one-line
    /// field takes it on one line.
    pub fn board_paste(&mut self, text: &str) {
        let Some(field) = self.board.focus else { return };
        if let Some(draft) = self.board.draft_mut(field) {
            form::paste(draft, field, text);
        }
    }

    /// Tab: the next field on the page.
    pub fn board_tab(&mut self) {
        let fields = self.board.fields();
        let at = self.board.focus.and_then(|f| fields.iter().position(|&x| x == f));
        self.board.focus = fields.get(at.map_or(0, |i| (i + 1) % fields.len())).copied();
    }
}
