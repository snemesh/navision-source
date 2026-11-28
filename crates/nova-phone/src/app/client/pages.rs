// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Continuation walk: pages of ONE owner capture are joined only while each page verifies against its cursor.
use super::*;

/// Items of one read operation, in owner order.
#[derive(Clone, Debug, PartialEq)]
pub enum Items {
    Projects(Vec<crate::Project>), Tasks(Vec<crate::Task>), Questions(Vec<crate::Question>),
    Entries { entries: Vec<crate::Entry>, last_seq: u64 },
    /// Cards of a verified `Decisions` answer: the only cards [`decide()`] takes.
    Cards(Vec<Offered>),
    /// Rows of a verified `TaskList` answer: the tasks with their snooze.
    TaskRows(Vec<TaskRow>),
    /// Cards of a verified `DecisionsAt` answer, each with when it was asked (Unix ms); [`decide()`] takes them too.
    DatedCards(Vec<(Offered, i64)>),
}
#[derive(Debug, PartialEq)]
pub enum Walk {
    /// Every page of one snapshot, verified and joined.
    Complete(Items),
    /// The owner could not continue this capture (signed error). Partial pages are DISCARDED, never mixed.
    Resync(crate::ErrorCode),
}
/// Most pages one walk may take: the artifact bounds a capture to 128 items, so 128 one-item pages.
const MAX_PAGES: usize = 128;

fn page(intent: &mut Intent) -> &mut Page {
    match intent {
        Intent::Overview { page } | Intent::Tasks { page, .. } | Intent::Questions { page, .. } | Intent::Entries { page, .. }
        | Intent::Decisions { page, .. } | Intent::TaskList { page, .. } | Intent::Activity { page, .. } | Intent::DecisionsAt { page, .. } => page,
        _ => unreachable!("walk takes paged reads only"),
    }
}

/// Read every page from a first-page intent. `open` gives one FRESH connection per page.
pub fn walk(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, open: &mut dyn FnMut() -> std::io::Result<Box<dyn Connection>>,
    first: Intent) -> Done<Walk> {
    let mut intent = first;
    if intent.selection().is_err() || page(&mut intent).cursor.is_some() { return Err(Error::Rejected("walk starts at a first page")); }
    let (mut items, mut snapshot) = (None::<Items>, None::<Id>);
    for _ in 0..MAX_PAGES {
        let mut conn = open().map_err(io(false))?;
        let answer = call(device, signer, fresh, conn.as_mut(), &intent)?;
        let Payload::Result { body, .. } = answer.document.payload else { return Err(Error::Rejected("not a read result")) };
        let (more, info) = match body {
            ResultBody::Error(code) => return Ok(Walk::Resync(code)),
            ResultBody::Overview { projects, page } => (Items::Projects(projects), page),
            ResultBody::Tasks { tasks, page, .. } => (Items::Tasks(tasks), page),
            ResultBody::Questions { questions, page, .. } => (Items::Questions(questions), page),
            // Activity is a walk of its own intent: its entries join only its own pages.
            ResultBody::Entries { entries, last_seq, page, .. } | ResultBody::Activity { entries, last_seq, page, .. } => {
                (Items::Entries { entries, last_seq }, page)
            }
            ResultBody::DecisionsAt { cards, page, .. } => (Items::DatedCards(cards.into_iter().map(|d| (Offered(d.card), d.at)).collect()), page),
            ResultBody::Decisions { cards, page, .. } => (Items::Cards(cards.into_iter().map(Offered).collect()), page),
            ResultBody::TaskList { tasks, page, .. } => (Items::TaskRows(tasks), page),
            ResultBody::Media(_) | ResultBody::Targets { .. } | ResultBody::Mode { .. } | ResultBody::Archived { .. } | ResultBody::AtWork { .. }
            | ResultBody::Companion { .. } | ResultBody::Voices { .. } => {
                return Err(Error::Rejected("not a paged read"))
            }
        };
        if snapshot.is_some_and(|s| s != info.snapshot) { return Err(Error::Rejected("continuation switched snapshot")); }
        snapshot = Some(info.snapshot);
        items = Some(match (items, more) {
            (None, more) => more,
            (Some(Items::Projects(mut a)), Items::Projects(b)) => { a.extend(b); Items::Projects(a) }
            (Some(Items::Tasks(mut a)), Items::Tasks(b)) => { a.extend(b); Items::Tasks(a) }
            (Some(Items::Questions(mut a)), Items::Questions(b)) => { a.extend(b); Items::Questions(a) }
            (Some(Items::Cards(mut a)), Items::Cards(b)) => { a.extend(b); Items::Cards(a) }
            (Some(Items::TaskRows(mut a)), Items::TaskRows(b)) => { a.extend(b); Items::TaskRows(a) }
            (Some(Items::DatedCards(mut a)), Items::DatedCards(b)) => { a.extend(b); Items::DatedCards(a) }
            (Some(Items::Entries { entries: mut a, last_seq }), Items::Entries { entries: b, last_seq: l }) => {
                if l != last_seq { return Err(Error::Rejected("continuation changed last_seq")); }
                a.extend(b); Items::Entries { entries: a, last_seq }
            }
            _ => return Err(Error::Rejected("continuation changed operation")),
        });
        match info.next {
            None => return Ok(Walk::Complete(items.unwrap_or(Items::Tasks(vec![])))),
            Some(token) => page(&mut intent).cursor = Some(token),
        }
    }
    Err(Error::Rejected("continuation exceeds capture bound"))
}
