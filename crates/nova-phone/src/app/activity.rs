// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The activity of a conversation (docs/phone/b2-activity.md): the encoding of its values (content tags 6–11), the card
//! with the time it was asked (`Dated`, the answer of `DecisionsAt`), and their bounds. Which answers may carry
//! activity is `validate`'s: only those of `Activity` (30) and `WatchActivity` (31).
use super::{Card, Result};
use crate::activity::{AskKind, NoteKind, Settlement, StepKind, MAX_ID, MAX_LINE, MAX_NOTE};
use crate::wire::{record, Wire, R, W};
use crate::Content;

/// A pending card and when it was asked (Unix ms of its journal entry, whose seq is the card's revision).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dated { pub card: Card, pub at: i64 }
record!(Dated { card, at });

macro_rules! tags { ($t:ty; $($tag:literal => $v:path),+) => { impl Wire for $t {
    fn put(&self, w: &mut W) -> Result<()> { match self { $($v => $tag as u8),+ }.put(w) }
    fn get(r: &mut R<'_>) -> Result<Self> { match u8::get(r)? { $($tag => Ok($v)),+, _ => Err("unknown enum") } }
}}; }
tags!(StepKind; 1 => StepKind::Command, 2 => StepKind::Read, 3 => StepKind::Edit, 4 => StepKind::Search, 5 => StepKind::Web,
    6 => StepKind::Tasks, 7 => StepKind::NovaOs, 8 => StepKind::Subagent, 9 => StepKind::Other);
tags!(AskKind; 1 => AskKind::Approval, 2 => AskKind::Question, 3 => AskKind::ArchiveAsk, 4 => AskKind::Questions);
tags!(Settlement; 1 => Settlement::Allowed, 2 => Settlement::AllowedForSession, 3 => Settlement::Denied, 4 => Settlement::Withdrawn);
tags!(NoteKind; 1 => NoteKind::Updates);

/// Whether `content` is activity, which only the answers of `Activity` and `WatchActivity` carry.
pub(super) fn is_activity(content: &Content) -> bool {
    matches!(content, Content::Step { .. } | Content::StepEnded { .. } | Content::Asked { .. } | Content::Settled { .. } | Content::Note { .. }
        | Content::Stalled)
}

fn require(ok: bool) -> Result<()> { if ok { Ok(()) } else { Err("typed semantics") } }
fn id(s: &str) -> Result<()> { require(!s.is_empty() && s.len() <= MAX_ID && !s.chars().any(char::is_control)) }
fn text(s: &str, limit: usize) -> Result<()> { require(!s.trim().is_empty() && s.len() <= limit) }

/// The bounds of one content of activity: ids of a card's item, a line, a note. Text content is the text projection's.
pub(super) fn validate(content: &Content) -> Result<()> {
    match content {
        Content::Step { call, text: t, .. } => { id(call)?; text(t, MAX_LINE)?; require(!t.contains('\n')) }
        Content::StepEnded { call, .. } | Content::Settled { item: call, .. } => id(call),
        Content::Asked { item, text: t, .. } => { id(item)?; text(t, MAX_LINE) }
        Content::Note { text: t, .. } => text(t, MAX_NOTE),
        _ => Ok(()),
    }
}

/// The cards of a `DecisionsAt` answer: each a valid card of `project`, ordered as `Decisions` orders them.
pub(super) fn dated(project: &str, cards: &[Dated]) -> Result<()> {
    require(cards.len() <= 128 && cards.windows(2).all(|c| (c[0].card.target.session, &c[0].card.item) < (c[1].card.target.session, &c[1].card.item)))?;
    for c in cards { c.card.validate()?; require(c.card.target.project == project && c.at >= 0)?; }
    Ok(())
}
