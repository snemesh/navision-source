// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's board («доска проекта», `docs/system-brain/project-board.md`):
//! what all of a project's sessions share — the project's goal, its works
//! with what each owns and what it comes after, and the notes that must
//! outlive one task's conversation (a decision, a contract with the
//! neighbours, a finding about another's work).
//!
//! Why: a task was told its project's name, folders and instructions and
//! nothing of the tasks beside it, and the picture of the project lived in
//! its dispatcher's conversation, which is compacted. The board is the
//! service's, so it survives that, a restart and a change of model.
//!
//! No second copy: a work's goal lives here only while the work is planned.
//! Once a session does it ([`Board::start`]), its goal, «reached when» and
//! status are the session's ledger entry ([`crate::ledger::Goal`]); where a
//! work stands is worked out from its session ([`stand`]), never kept.
//!
//! Everything here is plain data and pure changes of it: no clock (the
//! time is passed in), no disk ([`store`] keeps it) and no session.

pub mod digest;
mod provenance;
pub use provenance::{Visible, Writers};
pub mod stand;
pub mod store;
pub mod view;

use crate::ledger::{Goal, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A work's title is kept up to this many characters.
///
/// - Why: it is said in every line about the work, to every session.
/// - What it cuts: the end of a longer title, between words, marked «…».
/// - Who sees it: the dispatcher, in its tool's answer.
pub const TITLE_CHARS: usize = 120;

/// A planned work's goal and «reached when», as the ledger keeps them.
pub const GOAL_CHARS: usize = crate::ledger::GOAL_CHARS;

/// A note is kept up to this many characters, as a ledger's note is: a
/// note is its author's short word, the rest is in its conversation and
/// its pull request. Cut between words with «…»; its author sees it.
pub const NOTE_CHARS: usize = crate::ledger::NOTE_CHARS;

/// Standing notes a board holds before its dispatcher is told to sort it.
///
/// - Why: every standing note may go into a task's digest; a board nobody
///   sorts stops telling what matters.
/// - What it cuts: nothing — writing a note is never refused, since that
///   would stop a task's work; over it, [`Board::crowded`] is true.
/// - Who sees it: the dispatcher, as a line of its round.
pub const ACTIVE: usize = 48;

/// Settled notes and ended works kept; older ones go.
///
/// - Why: a board lives as long as its project.
/// - What it cuts: the oldest settled notes and ended works; every call
///   that wrote them stays in its author's journal.
/// - Who sees it: the reader of the whole board, as a count.
pub const KEPT: usize = 200;

/// Who wrote something on a board.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    /// The session; `None`: the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<u64>,
    /// The model server its words stay on (a profile's name); `None`: a
    /// subscription. Words written on one server are not told on another
    /// ([`digest::Reader::reads`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// How a work ended: dropped from the plan, or its session archived.
///
/// A session archived with its goal still open ends nothing: the end is
/// kept with that open status, the work stands [`stand::Stand::Gone`] and
/// waits for its dispatcher to start it again ([`Board::start`]) or drop
/// it ([`Board::drop_item`]). Only [`End::settled`] ends it for good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    /// [`Status::Dropped`] for a work taken off the plan, else what its
    /// session's ledger said when it was archived.
    pub status: Status,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(default)]
    pub at: i64,
}

/// A piece of the project's work.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// «w3»: short, said aloud and written by a model.
    pub id: String,
    pub title: String,
    /// What it is for, while it is only planned; empty once a session does it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub goal: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub done_when: String,
    /// The folders and files it changes, relative to the project's main folder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub owns: Vec<String>,
    /// The works that must be reached before it starts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// The session doing it; `None`: planned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
    pub author: Author,
    /// A field with another writer keeps that profile even if a different field is changed later.
    #[serde(skip_serializing_if = "Writers::empty")]
    pub writers: Writers,
    /// The latest ledger judgment as this work's session went to the archive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived_judgment: Option<crate::ledger::Note>,
    /// The profile of the archived session whose ledger supplied the goal or judgment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub returned_by: Option<Author>,
    /// When it was planned (Unix ms).
    pub at: i64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl End {
    /// The work is over for good: reached, or taken off the plan.
    pub fn settled(&self) -> bool {
        matches!(self.status, Status::Reached | Status::Dropped)
    }
}

impl Item {
    /// Planned and not ended: no session does it yet.
    pub fn planned(&self) -> bool {
        self.session.is_none() && self.end.is_none()
    }

    /// Its session went to the archive with its goal open: its dispatcher
    /// starts it again or drops it.
    pub fn unsettled(&self) -> bool {
        self.end.as_ref().is_some_and(|end| !end.settled())
    }

    /// Ended for good ([`End::settled`]): nothing on it changes any more.
    pub fn over(&self) -> bool {
        self.end.as_ref().is_some_and(End::settled)
    }
}

/// A work its session took back from the archive ([`Board::reopen_with_goal`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reopened {
    /// Its goal and «reached when», written anew on the board while the work
    /// waited: the session's ledger entry takes them. `None`: its entry holds the goal as it is.
    pub replanned: Option<(String, String)>,
}

/// What a note is.
// serde: open — a newer service may name a kind this build does not know
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// What was decided and why.
    #[default]
    Decision,
    /// What is promised to the neighbours: an interface, a format, a name, an order.
    Contract,
    /// Something found that concerns another's work.
    Finding,
    #[serde(other)]
    Unknown,
}

impl Kind {
    /// The word for it in the tools.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Decision | Kind::Unknown => "decision",
            Kind::Contract => "contract",
            Kind::Finding => "finding",
        }
    }

    /// The kind named `word` by a tool.
    pub fn named(word: &str) -> Option<Kind> {
        [Kind::Decision, Kind::Contract, Kind::Finding].into_iter().find(|k| k.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// Why a note stands no more.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settled {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// Where in the project's knowledge base it was written down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    #[serde(default)]
    pub at: i64,
}

/// What must outlive one task's conversation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub id: u64,
    pub kind: Kind,
    pub text: String,
    /// The folders and files it is about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub about: Vec<String>,
    /// The works it is written for.
    #[serde(rename = "for", skip_serializing_if = "Vec::is_empty")]
    pub for_items: Vec<String>,
    pub author: Author,
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled: Option<Settled>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What the dispatcher writes of a work: what it names changes, the rest stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    /// The work to change; `None`: a new one.
    pub id: Option<String>,
    pub title: Option<String>,
    pub goal: Option<String>,
    pub done_when: Option<String>,
    pub owns: Option<Vec<String>>,
    pub after: Option<Vec<String>>,
}

/// A project's board.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub project: String,
    /// Grows with every change: a writer that read an older one is told.
    pub revision: u64,
    pub goal: String,
    /// Who last set the project goal. Boards written before authors were kept have no provenance for that text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_author: Option<Author>,
    pub items: Vec<Item>,
    pub notes: Vec<Note>,
    /// The numbers the next work and note take: an id is never given twice.
    pub next_item: u32,
    pub next_note: u64,
    /// Settled notes and ended works dropped over [`KEPT`].
    #[serde(skip_serializing_if = "is_zero")]
    pub earlier: u32,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn text(t: &str, max: usize) -> String {
    crate::cut(t.trim(), max)
}

/// Paths as a board keeps them: trimmed, no «./» ahead, no «/» behind, each once.
fn paths(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in list {
        let p = p.trim().trim_start_matches("./").trim_end_matches('/').to_string();
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

impl Board {
    pub fn of(project: &str) -> Board {
        Board { project: project.into(), ..Board::default() }
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id.eq_ignore_ascii_case(id.trim()))
    }

    /// The work session `session` does.
    pub fn item_of(&self, session: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.session == Some(session) && i.end.is_none())
    }

    /// The notes that stand, oldest first.
    pub fn standing(&self) -> impl Iterator<Item = &Note> {
        self.notes.iter().filter(|n| n.settled.is_none())
    }

    /// More notes stand than a board should hold unsorted ([`ACTIVE`]).
    pub fn crowded(&self) -> bool {
        self.standing().count() > ACTIVE
    }

    pub fn set_goal(&mut self, goal: &str) -> Result<(), String> {
        if goal.trim().is_empty() {
            return Err("name the project's goal".into());
        }
        self.goal = text(goal, GOAL_CHARS);
        self.goal_author = Some(Author::default());
        self.revision += 1;
        Ok(())
    }

    /// A new work, or work `plan.id` changed: its id.
    pub fn plan(&mut self, plan: Plan, author: Author, now: i64) -> Result<String, String> {
        let after = match &plan.after {
            Some(after) => Some(self.known(after, plan.id.as_deref())?),
            None => None,
        };
        let blank = |t: &Option<String>| t.as_deref().is_none_or(|t| t.trim().is_empty());
        let Some(id) = plan.id.as_deref() else {
            if blank(&plan.title) {
                return Err("a new work needs a title".into());
            }
            self.next_item += 1;
            let id = format!("w{}", self.next_item);
            self.items.push(Item {
                id: id.clone(),
                title: text(plan.title.as_deref().unwrap_or_default(), TITLE_CHARS),
                goal: text(plan.goal.as_deref().unwrap_or_default(), GOAL_CHARS),
                done_when: text(plan.done_when.as_deref().unwrap_or_default(), GOAL_CHARS),
                owns: paths(plan.owns.as_deref().unwrap_or_default()),
                after: after.unwrap_or_default(),
                author,
                at: now,
                ..Item::default()
            });
            self.revision += 1;
            return Ok(id);
        };
        let Some(at) = self.items.iter().position(|i| i.id.eq_ignore_ascii_case(id.trim())) else { return Err(format!("no work {id} on the board")) };
        if let Some(after) = &after {
            if self.loops(&self.items[at].id, after) {
                return Err(format!("work {id} would come after itself"));
            }
        }
        let item = &mut self.items[at];
        if item.over() {
            return Err(format!("work {} has ended: plan a new one", item.id));
        }
        // An unsettled work's goal came back to the board with its archived session ([`Board::close`]).
        if item.session.is_some() && item.end.is_none() && !(blank(&plan.goal) && blank(&plan.done_when)) {
            return Err(format!("work {} is started: its goal is in the ledger now (note_goal)", item.id));
        }
        if let Some(title) = plan.title.filter(|t| !t.trim().is_empty()) {
            item.title = text(&title, TITLE_CHARS);
            item.writers.title = Some(author.clone());
        }
        if let Some(goal) = plan.goal.filter(|t| !t.trim().is_empty()) {
            item.goal = text(&goal, GOAL_CHARS);
            item.writers.goal = Some(author.clone());
        }
        if let Some(done_when) = plan.done_when.filter(|t| !t.trim().is_empty()) {
            item.done_when = text(&done_when, GOAL_CHARS);
            item.writers.done_when = Some(author.clone());
        }
        if let Some(owns) = plan.owns {
            item.owns = paths(&owns);
            item.writers.owns = Some(author);
        }
        if let Some(after) = after {
            item.after = after;
        }
        let id = item.id.clone();
        self.revision += 1;
        Ok(id)
    }

    /// `ids` as the board names them; an unknown one, or `me` itself, is an error.
    fn known(&self, ids: &[String], me: Option<&str>) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for id in ids.iter().map(|i| i.trim()).filter(|i| !i.is_empty()) {
            let Some(item) = self.item(id) else { return Err(format!("no work {id} on the board")) };
            if me.is_some_and(|me| me.trim().eq_ignore_ascii_case(&item.id)) {
                return Err(format!("work {} cannot come after itself", item.id));
            }
            if !out.contains(&item.id) {
                out.push(item.id.clone());
            }
        }
        Ok(out)
    }

    /// Whether `id` coming after `after` would make it come after itself.
    fn loops(&self, id: &str, after: &[String]) -> bool {
        let mut todo: Vec<&str> = after.iter().map(String::as_str).collect();
        let mut seen: Vec<&str> = Vec::new();
        while let Some(at) = todo.pop() {
            if at == id {
                return true;
            }
            if seen.contains(&at) {
                continue;
            }
            seen.push(at);
            todo.extend(self.item(at).into_iter().flat_map(|i| i.after.iter().map(String::as_str)));
        }
        false
    }

    /// Session `session` starts work `id`: its goal and «reached when», for
    /// the session's ledger entry, where they live from now on.
    pub fn start(&mut self, id: &str, session: u64) -> Result<(String, String), String> {
        if let Some(mine) = self.item_of(session) {
            return Err(format!("session {session} already does work {}", mine.id));
        }
        let Some(item) = self.items.iter_mut().find(|i| i.id.eq_ignore_ascii_case(id.trim())) else { return Err(format!("no work {id} on the board")) };
        if !item.planned() && !item.unsettled() {
            return Err(format!("work {} is not waiting to start", item.id));
        }
        // An unsettled work starts again: its archived session's end is no more.
        item.end = None;
        (item.archived_judgment, item.returned_by, item.writers.goal, item.writers.done_when) = Default::default();
        item.session = Some(session);
        let out = (std::mem::take(&mut item.goal), std::mem::take(&mut item.done_when));
        self.revision += 1;
        Ok(out)
    }

    /// Work `id` is taken off the plan.
    pub fn drop_item(&mut self, id: &str, why: &str, now: i64) -> Result<(), String> {
        if why.trim().is_empty() {
            return Err("say why the work is dropped".into());
        }
        let Some(item) = self.items.iter_mut().find(|i| i.id.eq_ignore_ascii_case(id.trim())) else { return Err(format!("no work {id} on the board")) };
        if item.over() {
            return Err(format!("work {} has ended already", item.id));
        }
        item.end = Some(End { status: Status::Dropped, why: text(why, NOTE_CHARS), at: now });
        self.revision += 1;
        self.forget();
        Ok(())
    }

    /// Session `session` went to the archive: its work ends as its ledger
    /// entry `goal` said then. `false`: it did no work of the board.
    ///
    /// Reached or dropped, the work is over. Open (or no goal written), it
    /// is not: the session's goal and «reached when» come back to the work
    /// — the ledger entry that held them is gone with the session — and the
    /// work stands [`stand::Stand::Gone`] until its dispatcher starts it
    /// again or drops it. Before 2026-11-23 it ended as dropped, silently,
    /// and the works after it never started (review 23.11, P2 #9).
    pub fn close(&mut self, session: u64, goal: Option<&Goal>, now: i64) -> bool {
        self.close_from(session, goal, None, now)
    }

    /// Preserve the words' original session/profile when an unsettled goal returns from its ledger.
    pub fn close_from(&mut self, session: u64, goal: Option<&Goal>, author: Option<Author>, now: i64) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.session == Some(session) && i.end.is_none()) else { return false };
        let status = goal.map(|g| g.status).unwrap_or_default();
        let end = End { status, why: String::new(), at: now };
        item.returned_by = author;
        item.archived_judgment = goal.and_then(|g| g.notes.last().cloned());
        (item.writers.goal, item.writers.done_when) = Default::default();
        if !end.settled() {
            if let Some(goal) = goal {
                item.goal = text(&goal.goal, GOAL_CHARS);
                item.done_when = text(&goal.done_when, GOAL_CHARS);
            }
        }
        item.end = Some(end);
        self.revision += 1;
        self.forget();
        true
    }

    /// Session `session` is back from the archive: the work it left with
    /// its goal open, and nobody started again or dropped since, is its own
    /// again — its goal is in the session's ledger entry, which came back
    /// with it. `None`: no work waited for it.
    ///
    /// A goal or «reached when» written on the board while the work waited
    /// ([`Board::plan`]) is the newer word: it goes to the session's entry
    /// ([`Reopened::replanned`]). Before 2026-11-27 it was cleared here, and
    /// the entry kept the old goal: the dispatcher's change was lost.
    pub fn reopen_with_goal(&mut self, session: u64) -> Option<Reopened> {
        let item = self.items.iter_mut().rev().find(|i| i.session == Some(session) && i.unsettled())?;
        let rewritten = item.writers.goal.is_some() || item.writers.done_when.is_some();
        item.end = None;
        (item.archived_judgment, item.returned_by, item.writers.goal, item.writers.done_when) = Default::default();
        let goal = std::mem::take(&mut item.goal);
        let done_when = std::mem::take(&mut item.done_when);
        let replanned = rewritten.then(|| (if goal.trim().is_empty() { item.title.clone() } else { goal }, done_when));
        self.revision += 1;
        Some(Reopened { replanned })
    }

    /// Whether a work returned from the archive. The ledger owner takes any revised goal with [`Self::reopen_with_goal`].
    pub fn reopen(&mut self, session: u64) -> bool {
        self.reopen_with_goal(session).is_some()
    }

    /// A note written by `author`: its number.
    pub fn note(&mut self, kind: Kind, words: &str, about: &[String], for_items: &[String], author: Author, now: i64) -> Result<u64, String> {
        if words.trim().is_empty() {
            return Err("a note needs its text".into());
        }
        let for_items = self.known(for_items, None)?;
        self.next_note += 1;
        let id = self.next_note;
        self.notes.push(Note { id, kind, text: text(words, NOTE_CHARS), about: paths(about), for_items, author, at: now, ..Note::default() });
        self.revision += 1;
        Ok(id)
    }

    /// Note `id` stands no more. `only`: the session that may settle only
    /// its own (a task's door); `None`: any note (the dispatcher, the user).
    pub fn settle(&mut self, id: u64, only: Option<u64>, why: &str, kept: Option<String>, now: i64) -> Result<(), String> {
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else { return Err(format!("no note {id} on the board")) };
        if note.settled.is_some() {
            return Err(format!("note {id} is settled already"));
        }
        if only.is_some_and(|me| note.author.session != Some(me)) {
            return Err(format!("note {id} is not this session's to settle"));
        }
        let kept = kept.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        if why.trim().is_empty() && kept.is_none() {
            return Err("say why the note stands no more, or where it was written down".into());
        }
        note.settled = Some(Settled { why: text(why, NOTE_CHARS), kept, at: now });
        self.revision += 1;
        self.forget();
        Ok(())
    }

    /// Drops the oldest settled notes and ended works over [`KEPT`].
    fn forget(&mut self) {
        let settled = self.notes.iter().filter(|n| n.settled.is_some()).count();
        for _ in KEPT..settled {
            if let Some(at) = self.notes.iter().position(|n| n.settled.is_some()) {
                self.notes.remove(at);
                self.earlier += 1;
            }
        }
        let ended = self.items.iter().filter(|i| i.over()).count();
        for _ in KEPT..ended {
            // A work others still come after is kept: their order names it. An
            // unsettled one waits for its dispatcher's word and is never forgotten.
            let free = |i: &Item| i.over() && !self.items.iter().any(|o| !o.over() && o.after.contains(&i.id));
            match self.items.iter().position(free) {
                Some(at) => {
                    self.items.remove(at);
                    self.earlier += 1;
                }
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(title: &str) -> Plan {
        Plan { title: Some(title.into()), ..Plan::default() }
    }

    fn board() -> Board {
        let mut b = Board::of("p1");
        let owns = Some(vec!["./crates/nova-phone/".into()]);
        let first = Plan { goal: Some("Контракт готов".into()), done_when: Some("тест зелёный".into()), owns, ..plan("Контракт") };
        b.plan(first, Author::default(), 1).unwrap();
        b.plan(Plan { after: Some(vec!["W1".into()]), ..plan("Клиент") }, Author::default(), 2).unwrap();
        b
    }

    #[test]
    fn a_work_is_planned_with_an_id_of_its_own_and_tidy_paths() {
        let b = board();
        assert_eq!(b.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["w1", "w2"]);
        assert_eq!(b.item("w1").unwrap().owns, ["crates/nova-phone"]);
        assert_eq!(b.item("W2").unwrap().after, ["w1"], "an id is taken as the board names it");
        assert_eq!(b.revision, 2);
    }

    #[test]
    fn a_plan_names_known_works_and_never_makes_a_loop() {
        let mut b = board();
        assert!(b.plan(Plan { after: Some(vec!["w9".into()]), ..plan("x") }, Author::default(), 3).unwrap_err().contains("no work w9"));
        assert!(b.plan(Plan { title: None, ..Plan::default() }, Author::default(), 3).unwrap_err().contains("title"));
        let own = b.plan(Plan { id: Some("w1".into()), after: Some(vec!["w1".into()]), ..Plan::default() }, Author::default(), 3);
        assert!(own.unwrap_err().contains("after itself"));
        let round = b.plan(Plan { id: Some("w1".into()), after: Some(vec!["w2".into()]), ..Plan::default() }, Author::default(), 3);
        assert!(round.unwrap_err().contains("after itself"), "w2 comes after w1 already");
        assert_eq!(b.revision, 2, "a refused change changes nothing");
    }

    #[test]
    fn a_started_work_hands_its_goal_to_the_ledger_and_keeps_no_copy() {
        let mut b = board();
        assert_eq!(b.start("w1", 7).unwrap(), ("Контракт готов".to_string(), "тест зелёный".to_string()));
        let item = b.item("w1").unwrap();
        assert_eq!((item.session, item.goal.as_str(), item.done_when.as_str()), (Some(7), "", ""));
        assert!(b.start("w1", 8).unwrap_err().contains("not waiting"));
        assert!(b.start("w2", 7).unwrap_err().contains("already does work w1"));
        let goal = b.plan(Plan { id: Some("w1".into()), goal: Some("другое".into()), ..Plan::default() }, Author::default(), 3);
        assert!(goal.unwrap_err().contains("note_goal"));
        b.plan(Plan { id: Some("w1".into()), owns: Some(vec!["docs".into()]), ..Plan::default() }, Author::default(), 3).unwrap();
        assert_eq!(b.item("w1").unwrap().owns, ["docs"], "what it owns still changes");
    }

    #[test]
    fn a_work_ends_dropped_or_with_its_session() {
        let mut b = board();
        assert!(b.drop_item("w2", " ", 5).unwrap_err().contains("why"));
        b.drop_item("w2", "не нужно", 5).unwrap();
        assert_eq!(b.item("w2").unwrap().end.as_ref().unwrap().status, Status::Dropped);
        assert!(b.drop_item("w2", "ещё раз", 6).is_err());
        b.start("w1", 7).unwrap();
        let reached = Goal { status: Status::Reached, ..Goal::default() };
        assert!(b.close(7, Some(&reached), 9));
        assert!(!b.close(7, Some(&reached), 9), "once");
        assert!(b.item_of(7).is_none());
        assert!(b.plan(Plan { id: Some("w1".into()), title: Some("x".into()), ..Plan::default() }, Author::default(), 9).unwrap_err().contains("ended"));
    }

    #[test]
    fn a_work_archived_with_its_goal_open_keeps_its_goal_can_be_replanned_and_is_never_forgotten() {
        let mut b = board();
        b.start("w1", 7).unwrap();
        let open = Goal { goal: "Контракт готов".into(), done_when: "тест зелёный".into(), ..Goal::default() };
        assert!(b.close(7, Some(&open), 9));
        let item = b.item("w1").unwrap();
        assert_eq!((item.goal.as_str(), item.done_when.as_str(), item.end.as_ref().unwrap().status), ("Контракт готов", "тест зелёный", Status::Open));
        b.plan(Plan { id: Some("w1".into()), goal: Some("Контракт v2".into()), ..Plan::default() }, Author::default(), 10).unwrap();
        assert_eq!(b.item("w1").unwrap().goal, "Контракт v2", "its goal is the board's again");
        for n in 0..KEPT + 5 {
            let id = b.plan(plan(&format!("x{n}")), Author::default(), 11).unwrap();
            b.drop_item(&id, "старое", 12).unwrap();
        }
        assert!(b.item("w1").is_some_and(Item::unsettled), "waits for its dispatcher's word, however full the board");
        assert_eq!(b.items.iter().filter(|i| i.over()).count(), KEPT);
    }

    #[test]
    fn a_session_back_from_the_archive_takes_the_goal_written_meanwhile_and_only_that() {
        let open = Goal { goal: "Контракт готов".into(), done_when: "тест зелёный".into(), ..Goal::default() };
        let mut b = board();
        b.start("w1", 7).unwrap();
        b.close(7, Some(&open), 9);
        let mut kept = b.clone();
        b.plan(Plan { id: Some("w1".into()), done_when: Some("два теста".into()), ..Plan::default() }, Author::default(), 10).unwrap();
        let back = b.reopen_with_goal(7).unwrap();
        assert_eq!(back.replanned, Some(("Контракт готов".to_string(), "два теста".to_string())), "the board's newer word goes to the ledger");
        let item = b.item("w1").unwrap();
        assert_eq!((item.goal.as_str(), item.done_when.as_str(), item.end.is_none()), ("", "", true), "no second copy");
        assert_eq!(kept.reopen_with_goal(7), Some(Reopened::default()), "nothing written meanwhile: the ledger entry holds the goal");
        assert_eq!(kept.reopen_with_goal(7), None, "once");
    }

    #[test]
    fn notes_are_written_for_known_works_and_settled_by_who_may() {
        let mut b = board();
        let me = Author { session: Some(7), profile: None };
        assert!(b.note(Kind::Contract, "x", &[], &["w9".into()], me.clone(), 1).is_err());
        let id = b.note(Kind::Contract, &"слово ".repeat(200), &["./crates/".into()], &["w2".into()], me.clone(), 1).unwrap();
        let other = b.note(Kind::Decision, "решили так", &[], &[], Author { session: Some(8), profile: None }, 2).unwrap();
        let note = b.notes.iter().find(|n| n.id == id).unwrap();
        assert!(note.text.chars().count() <= NOTE_CHARS + 1 && note.text.ends_with('…'), "cut between words");
        assert_eq!((note.about.clone(), note.for_items.clone()), (vec!["crates".to_string()], vec!["w2".to_string()]));
        assert!(b.settle(other, Some(7), "хватит", None, 3).unwrap_err().contains("not this session's"));
        assert!(b.settle(id, Some(7), "", None, 3).unwrap_err().contains("why"));
        b.settle(id, Some(7), "", Some("docs/PHONE.md".into()), 3).unwrap();
        b.settle(other, None, "устарело", None, 4).unwrap();
        assert!(b.settle(other, None, "ещё", None, 5).unwrap_err().contains("already"));
        assert_eq!(b.standing().count(), 0);
    }

    #[test]
    fn old_settled_notes_go_and_standing_ones_never_do() {
        let mut b = Board::of("p");
        for n in 0..KEPT + 3 {
            let id = b.note(Kind::Finding, &format!("n{n}"), &[], &[], Author::default(), 1).unwrap();
            b.settle(id, None, "разобрано", None, 2).unwrap();
        }
        for n in 0..ACTIVE + 1 {
            b.note(Kind::Decision, &format!("s{n}"), &[], &[], Author::default(), 3).unwrap();
        }
        assert_eq!((b.notes.iter().filter(|n| n.settled.is_some()).count(), b.earlier), (KEPT, 3));
        assert_eq!(b.standing().count(), ACTIVE + 1);
        assert!(b.crowded());
        assert_eq!(b.notes.iter().map(|n| n.id).max(), Some(b.next_note), "a number is never given twice");
    }

    #[test]
    fn a_board_reads_back_what_it_wrote_and_keeps_what_it_does_not_know() {
        let mut b = board();
        b.set_goal("Телефон управляет компьютером").unwrap();
        b.note(Kind::Contract, "формат снимка — WebP", &[], &["w2".into()], Author { session: Some(3), profile: Some("Local".into()) }, 4).unwrap();
        let text = serde_json::to_string(&b).unwrap();
        assert_eq!(serde_json::from_str::<Board>(&text).unwrap(), b);
        assert!(text.contains(r#""for":["w2"]"#), "{text}");
        let newer = r#"{"project":"p","colour":"blue","notes":[{"id":1,"kind":"sketch","text":"x","pinned":true}]}"#;
        let read: Board = serde_json::from_str(newer).unwrap();
        assert_eq!((read.notes[0].kind, read.extra["colour"].as_str()), (Kind::Unknown, Some("blue")));
        assert!(serde_json::to_string(&read).unwrap().contains(r#""pinned":true"#));
    }
}
