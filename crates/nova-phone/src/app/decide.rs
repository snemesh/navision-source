// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A person's decision as typed values: the owner's immutable card of one pending item and the exact answer to it.
//! Values, encoding and their rules only; who may decide and what an answer does is the owner's.
//! Design: docs/phone/b2-decisions.md. The owner of profile 1 serves none of it.
use super::{digest, Id, Result, Target, MAX_TEXT};
use crate::wire::{record, Wire, R, W};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    /// A tool call waiting for «allow once» or «deny».
    Approval,
    /// A question with options or the person's own words.
    Question,
    /// The Dispatcher's ask to archive a task.
    ArchiveAsk,
    /// Several questions asked at once (tag 4, additive): `input` holds them as JSON —
    /// `[{"question": text, "header": text, "multi": bool, "options": [label…]}…]` — and the answer is
    /// `Replies` with exactly one reply per question, in order.
    Questions,
}

/// The owner's snapshot of one pending item: everything the person must see before answering, and nothing mutable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub target: Target,
    pub kind: CardKind,
    /// The item's id in its session.
    pub item: String,
    /// The owner's durable revision of this snapshot; a changed item is another card.
    pub revision: u64,
    /// What is asked, as the computer shows it.
    pub prompt: String,
    /// The tool and its whole input, for an approval. Never shortened: an item too large for a card is not offered.
    pub tool: Option<String>,
    pub input: Option<String>,
    /// A question's options, in order.
    pub options: Vec<String>,
}

/// The exact answer. Standing permissions («always») are not an answer of this profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
    /// One reply per question asked: the option chosen or the person's own words.
    Replies(Vec<String>),
}

/// Replies of one answer at most.
pub const MAX_REPLIES: usize = 16;

record!(Card { target, kind, item, revision, prompt, tool, input, options });

impl Wire for CardKind {
    fn put(&self, w: &mut W) -> Result<()> { match self { Self::Approval => 1u8, Self::Question => 2, Self::ArchiveAsk => 3, Self::Questions => 4 }.put(w) }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? { 1 => Self::Approval, 2 => Self::Question, 3 => Self::ArchiveAsk, 4 => Self::Questions, _ => return Err("card kind") })
    }
}

impl Wire for Answer {
    fn put(&self, w: &mut W) -> Result<()> {
        match self { Self::Allow => 1u8.put(w), Self::Deny => 2u8.put(w), Self::Replies(r) => { 3u8.put(w)?; r.put(w) } }
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? { 1 => Self::Allow, 2 => Self::Deny, 3 => Self::Replies(Wire::get(r)?), _ => return Err("answer") })
    }
}

fn require(ok: bool) -> Result<()> { if ok { Ok(()) } else { Err("typed semantics") } }

fn tagged<T: Wire>(domain: &[u8], prefix: &[u8], value: &T) -> Result<Id> {
    let mut w = W(domain.to_vec());
    w.raw(prefix)?;
    value.put(&mut w)?;
    Ok(digest(&w.0))
}

impl Card {
    pub(super) fn validate(&self) -> Result<()> {
        super::validate::target(&self.target)?;
        let plain = |s: &str, limit: usize| !s.is_empty() && s.len() <= limit;
        require(plain(&self.item, 256) && !self.item.chars().any(char::is_control) && self.revision > 0 && plain(&self.prompt, MAX_TEXT))?;
        require(self.tool.as_ref().is_none_or(|t| plain(t, 256)) && self.options.len() <= 32 && self.options.iter().all(|o| plain(o, 1024)))?;
        match self.kind {
            CardKind::Question => require(self.tool.is_none() && self.input.is_none()),
            CardKind::Approval => require(self.tool.is_some() && self.options.is_empty()),
            CardKind::ArchiveAsk => require(self.tool.is_none() && self.input.is_none() && self.options.is_empty()),
            CardKind::Questions => require(self.tool.is_none() && self.input.as_ref().is_some_and(|i| plain(i, MAX_TEXT)) && self.options.is_empty()),
        }
    }
    /// What an intent and its proof name: every field of the card.
    pub fn digest(&self) -> Result<Id> {
        self.validate()?;
        tagged(b"NAVISION-CONNECT-DECISION-CARD\0", &[], self)
    }
    /// Whether `answer` is a kind of answer this card takes.
    pub fn accepts(&self, answer: &Answer) -> bool {
        answer.validate().is_ok() && match (self.kind, answer) {
            (CardKind::Question, Answer::Replies(r)) => r.len() == 1,
            (CardKind::Questions, Answer::Replies(_)) => true,
            (CardKind::Approval | CardKind::ArchiveAsk, Answer::Allow | Answer::Deny) => true,
            _ => false,
        }
    }
}

impl Answer {
    pub(super) fn validate(&self) -> Result<()> {
        match self {
            Self::Allow | Self::Deny => Ok(()),
            Self::Replies(r) => require((1..=MAX_REPLIES).contains(&r.len()) && r.iter().any(|a| !a.trim().is_empty())
                && r.iter().map(String::len).sum::<usize>() <= MAX_TEXT),
        }
    }
    /// The answer to exactly this card: the same words to another card are another digest.
    pub fn digest(&self, card: &Id) -> Result<Id> {
        self.validate()?;
        tagged(b"NAVISION-CONNECT-DECISION-ANSWER\0", card, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(kind: CardKind) -> Card {
        let approval = kind == CardKind::Approval;
        Card {
            target: Target { project: "p".into(), session: 7, incarnation: [1; 32] },
            kind,
            item: "toolu_1".into(),
            revision: 3,
            prompt: "Разрешить?".into(),
            tool: approval.then(|| "Bash".into()),
            input: approval.then(|| "rm -rf build".into()),
            options: if kind == CardKind::Question { vec!["PDF".into(), "PNG".into()] } else { vec![] },
        }
    }

    #[test]
    fn every_field_of_a_card_moves_its_digest() {
        let base = card(CardKind::Approval);
        let digest = base.digest().unwrap();
        type Change = fn(&mut Card);
        let changes: [Change; 7] = [
            |c| c.target.session = 8,
            |c| c.target.incarnation = [2; 32],
            |c| c.item.push('x'),
            |c| c.revision += 1,
            |c| c.prompt.push('!'),
            |c| c.tool = Some("Write".into()),
            |c| c.input = Some("rm -rf /".into()),
        ];
        for change in changes {
            let mut other = base.clone();
            change(&mut other);
            assert_ne!(other.digest().unwrap(), digest);
        }
        let mut question = card(CardKind::Question);
        let before = question.digest().unwrap();
        question.options.swap(0, 1);
        assert_ne!(question.digest().unwrap(), before, "the order of options is part of the card");
    }

    #[test]
    fn a_card_takes_only_its_kind_of_answer() {
        let (approval, question, archive) = (card(CardKind::Approval), card(CardKind::Question), card(CardKind::ArchiveAsk));
        let words = Answer::Replies(vec!["PNG".into()]);
        assert!(approval.accepts(&Answer::Allow) && approval.accepts(&Answer::Deny) && !approval.accepts(&words));
        assert!(question.accepts(&words) && !question.accepts(&Answer::Allow));
        assert!(archive.accepts(&Answer::Deny) && !archive.accepts(&words));
        assert!(!question.accepts(&Answer::Replies(vec![" ".into()])), "an empty answer is no answer");
        assert!(!question.accepts(&Answer::Replies(vec![])));
    }

    #[test]
    fn an_answer_is_bound_to_its_card() {
        let allow = Answer::Allow;
        assert_ne!(allow.digest(&[1; 32]).unwrap(), allow.digest(&[2; 32]).unwrap());
        assert_ne!(allow.digest(&[1; 32]).unwrap(), Answer::Deny.digest(&[1; 32]).unwrap());
        let (a, b) = (Answer::Replies(vec!["a".into(), "b".into()]), Answer::Replies(vec!["b".into(), "a".into()]));
        assert_ne!(a.digest(&[1; 32]).unwrap(), b.digest(&[1; 32]).unwrap());
    }

    #[test]
    fn malformed_cards_are_refused() {
        type Change = fn(&mut Card);
        let broken: [(CardKind, Change); 6] = [
            (CardKind::Approval, |c| c.tool = None),
            (CardKind::Approval, |c| c.options.push("x".into())),
            (CardKind::Question, |c| c.tool = Some("Bash".into())),
            (CardKind::ArchiveAsk, |c| c.options.push("x".into())),
            (CardKind::Question, |c| c.revision = 0),
            (CardKind::Question, |c| c.item = "a\nb".into()),
        ];
        for (kind, change) in broken {
            let mut c = card(kind);
            change(&mut c);
            assert!(c.digest().is_err(), "{kind:?}");
        }
    }
}
