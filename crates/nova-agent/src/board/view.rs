// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The board as it goes over the wire: what a door asks to be written
//! ([`PlanChange`], [`NoteChange`]) and the board as its asker sees it
//! ([`View`]) — every work with where it stands and where its session is,
//! the notes that stand, and the digest. Words the asker may not be told
//! (written on another model server, [`Reader::reads`]) are left out here,
//! so no door can hand them on by mistake.

use super::digest::{digest, Place, Reader};
use super::stand::{Facts, Stand};
use super::{Board, Item, Kind, Note, Plan};
use serde::{Deserialize, Serialize};

/// What is written on a board's plan: what it names changes, the rest stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanChange {
    /// The project's goal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// A work new or changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<Plan>,
    /// The work taken off the plan, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
}

impl PlanChange {
    /// Whether it writes nothing.
    pub fn is_empty(&self) -> bool {
        self.goal.is_none() && self.item.is_none() && self.drop.is_none()
    }
}

/// A note to write on a board.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteChange {
    pub kind: Kind,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub about: Vec<String>,
    #[serde(rename = "for", skip_serializing_if = "Vec::is_empty")]
    pub for_items: Vec<String>,
}

/// What is asked of a project's board ([`crate::wire::Request::Board`]).
// serde: closed — the service reads it: one it does not know is answered with an error
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Ask {
    /// The board as the asker sees it.
    #[default]
    Read,
    /// Write the plan: the project's goal, a work new or changed, a work
    /// dropped. The project's dispatcher and the user.
    Plan(PlanChange),
    /// Session `id`, a task the asking dispatcher started, does work `item`
    /// from now on: the work's goal goes to the session's ledger entry.
    Start { item: String, id: u64 },
    /// A note written by the asker.
    Note(NoteChange),
    /// Note `id` stands no more: `why`, or `kept` — where in the knowledge
    /// base it was written down. A session settles its own notes only; the
    /// project's dispatcher and the user any.
    Settle {
        id: u64,
        #[serde(default)]
        why: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<String>,
    },
}

/// A work as its asker sees it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    pub item: Item,
    pub stand: Stand,
    /// Its session's branch and folder, while work is owed on it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub branch: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// Its title and goal are not told: written on another model server.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// A standing note as its asker sees it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    pub note: Note,
    /// Its text is not told: written on another model server.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// A project's board as its asker sees it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub project: String,
    /// The project's name.
    pub name: String,
    pub revision: u64,
    pub goal: String,
    pub works: Vec<Work>,
    /// The notes that stand, oldest first.
    pub notes: Vec<Told>,
    /// More notes stand than a board should hold unsorted ([`super::ACTIVE`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub crowded: bool,
    /// Settled notes and ended works the board no longer keeps.
    pub earlier: u32,
    /// The digest as the asker reads it ([`digest`]).
    pub digest: String,
}

impl View {
    /// `board` (project `name`) as `me` sees it; `facts` and `place` tell of a work's session.
    pub fn of(board: &Board, name: &str, me: Reader, facts: &impl Fn(u64) -> Option<Facts>, place: &impl Fn(u64) -> Option<Place>) -> View {
        let work = |item: &Item| {
            let stand = board.stand(item, facts);
            let at = item.session.filter(|_| stand.open()).and_then(place).unwrap_or_default();
            let show = item.visible(me.session.is_none(), |author| me.reads(author));
            let hidden = !show.title || !show.goal && !item.goal.is_empty() || !show.done_when && !item.done_when.is_empty();
            let mut item = item.clone();
            if !show.title { item.title.clear(); }
            if !show.goal { item.goal.clear(); }
            if !show.done_when { item.done_when.clear(); }
            if !show.judgment { item.archived_judgment = None; }
            // The board has always shared ownership paths as structural data. An explicitly re-authored path stays with its writer.
            if item.writers.owns.is_some() && !show.owns { item.owns.clear(); }
            Work { item, stand, branch: at.branch, folder: at.folder, hidden }
        };
        let told = |note: &Note| {
            let hidden = !me.reads(&note.author);
            let mut note = note.clone();
            if hidden {
                note.text.clear();
            }
            Told { note, hidden }
        };
        View {
            project: board.project.clone(),
            name: name.into(),
            revision: board.revision,
            goal: if board.goal_author.as_ref().is_none_or(|a| me.reads(a)) { board.goal.clone() } else { String::new() },
            works: board.items.iter().map(work).collect(),
            notes: board.standing().map(told).collect(),
            crowded: board.crowded(),
            earlier: board.earlier,
            digest: digest(board, name, me, facts, place),
        }
    }
}

/// A board in a line, as the windows that follow the session list hear it
/// ([`crate::wire::Message::Boards`]): how far its plan has come and where
/// each work stands, so a window shows the progress beside the project and
/// reads a board it shows again only when this changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tally {
    pub project: String,
    pub revision: u64,
    /// The works of the plan, dropped ones left out.
    pub works: u32,
    /// Of them, those reached.
    pub reached: u32,
    /// Where each work stands, in the board's order: a work's session
    /// moves without the board's revision moving.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stands: Vec<Stand>,
    /// Nothing is written on it: no goal, no work, no standing note.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub empty: bool,
}

impl Tally {
    /// `board` in a line; `facts` tells of a work's session.
    pub fn of(board: &Board, facts: &impl Fn(u64) -> Option<Facts>) -> Tally {
        let stands: Vec<Stand> = board.items.iter().map(|item| board.stand(item, facts)).collect();
        let works = stands.iter().filter(|s| **s != Stand::Dropped).count() as u32;
        let reached = stands.iter().filter(|s| **s == Stand::Reached).count() as u32;
        let empty = board.goal.is_empty() && board.items.is_empty() && board.standing().next().is_none();
        Tally { project: board.project.clone(), revision: board.revision, works, reached, stands, empty }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Author;
    use super::*;

    #[test]
    fn the_asker_sees_every_work_where_it_stands_and_no_words_of_another_server() {
        let mut b = Board::of("p");
        let local = Author { session: Some(5), profile: Some("Local".into()) };
        b.plan(Plan { title: Some("контракт".into()), ..Plan::default() }, Author::default(), 1).unwrap();
        b.plan(Plan { title: Some("секрет".into()), goal: Some("тайная цель".into()), owns: Some(vec!["docs".into()]), ..Plan::default() }, local.clone(), 2).unwrap();
        b.note(Kind::Finding, "тайные слова", &[], &["w1".into()], local, 3).unwrap();
        b.start("w1", 7).unwrap();
        let facts = |s: u64| (s == 7).then_some(Facts { at_work: true, ..Facts::default() });
        let place = |s: u64| Some(Place { branch: format!("nova/s{s}"), folder: "/p".into() });
        let seen = View::of(&b, "Проект", Reader { session: Some(9), profile: None }, &facts, &place);
        assert_eq!((seen.works[0].stand, seen.works[0].branch.as_str()), (Stand::AtWork, "nova/s7"));
        let secret = &seen.works[1];
        assert!(secret.hidden && secret.item.title.is_empty() && secret.item.goal.is_empty(), "{secret:?}");
        assert_eq!((secret.item.id.as_str(), secret.item.owns.as_slice(), secret.stand), ("w2", &["docs".to_string()][..], Stand::Ready));
        assert!(seen.notes[0].hidden && seen.notes[0].note.text.is_empty() && seen.notes[0].note.for_items == ["w1"]);
        assert!(!seen.digest.contains("тайн"), "{}", seen.digest);
        let user = View::of(&b, "Проект", Reader::default(), &facts, &place);
        assert!(!user.works[1].hidden && user.works[1].item.goal == "тайная цель" && user.notes[0].note.text == "тайные слова");
        let text = serde_json::to_string(&seen).unwrap();
        assert_eq!(serde_json::from_str::<View>(&text).unwrap(), seen);
        assert!(text.contains(r#""stand":"at_work""#), "{text}");
        let newer: Work = serde_json::from_str(r#"{"stand":"paused","item":{"id":"w9"}}"#).unwrap();
        assert_eq!((newer.stand, newer.item.id.as_str()), (Stand::Unknown, "w9"));
    }

    #[test]
    fn a_change_that_names_nothing_is_empty() {
        assert!(PlanChange::default().is_empty() && PlanChange { why: "так".into(), ..PlanChange::default() }.is_empty());
        assert!(!PlanChange { drop: Some("w1".into()), ..PlanChange::default() }.is_empty());
        let note: NoteChange = serde_json::from_str(r#"{"kind":"contract","text":"x","for":["w2"]}"#).unwrap();
        assert_eq!((note.kind, note.for_items.clone()), (Kind::Contract, vec!["w2".to_string()]));
        let asked: Ask = serde_json::from_str(r#"{"what":"note","kind":"contract","text":"x","for":["w2"]}"#).unwrap();
        assert_eq!(asked, Ask::Note(note));
        let settle = Ask::Settle { id: 7, why: "устарело".into(), kept: None };
        assert_eq!(serde_json::to_string(&settle).unwrap(), r#"{"what":"settle","id":7,"why":"устарело"}"#);
        assert_eq!(serde_json::from_str::<Ask>(r#"{"what":"start","item":"w1","id":4}"#).unwrap(), Ask::Start { item: "w1".into(), id: 4 });
        assert!(serde_json::from_str::<Ask>(r#"{"what":"erase"}"#).is_err(), "an ask this build does not know is refused, never guessed");
    }

    #[test]
    fn a_tally_counts_the_plan_without_its_dropped_works() {
        let mut b = Board::of("p");
        assert!(Tally::of(&b, &|_| None).empty);
        for title in ["a", "b", "c"] {
            b.plan(Plan { title: Some(title.into()), ..Plan::default() }, Author::default(), 1).unwrap();
        }
        b.start("w1", 7).unwrap();
        b.drop_item("w3", "не нужно", 2).unwrap();
        let reached = |s: u64| (s == 7).then_some(Facts { goal: Some(crate::ledger::Status::Reached), ..Facts::default() });
        let t = Tally::of(&b, &reached);
        assert_eq!((t.works, t.reached, t.empty, t.revision), (2, 1, false, b.revision));
        assert_eq!(t.stands, [Stand::Reached, Stand::Ready, Stand::Dropped]);
        let at_work = |s: u64| (s == 7).then_some(Facts { at_work: true, ..Facts::default() });
        assert_ne!(Tally::of(&b, &at_work), t, "a session at work again is news without a new revision");
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Tally>(&text).unwrap(), t);
    }
}
