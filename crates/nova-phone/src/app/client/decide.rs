// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The person's answer to one card: the one client step whose proof the decision key signs.
use super::*;

/// How a decision ended without a transport failure.
#[derive(Debug, PartialEq, Eq)]
pub enum Decided {
    /// The owner's signed receipt: `Accepted`, `Conflict` (answered elsewhere, changed or gone) or `Uncertain`.
    Receipt(Outcome),
    /// The owner refused to take decisions at all (profile 1: `Unsupported`) or this one (`Forbidden`, …).
    Owner(crate::ErrorCode),
}

/// A card the owner signed: it exists only as an item of a verified `Decisions` answer ([`walk`]), never built by
/// the caller (review 570, medium 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered(pub(super) Card);

impl Offered {
    pub fn card(&self) -> &Card { &self.0 }
}

/// Answers an offered card on one fresh connection.
///
/// The signer is asked twice: the request key for the intent ([`Signer::sign`]), then the decision key for the
/// proof ([`Signer::decide`]) with this very card and answer — on the phone, the prompt to the person. A transport
/// failure after the proof leaves the outcome unknown: call again with the SAME `message`, never a new one.
pub fn decide(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, offered: &Offered, answer: Answer,
    message: [u8; 16]) -> Done<Decided> {
    let card = offered.card();
    if !card.accepts(&answer) { return Err(Error::Rejected("this card does not take that answer")); }
    let intent = Intent::Decide { target: card.target.clone(), card: card.digest()?, answer: answer.clone(), message };
    match answered(device, signer, fresh, conn, &intent, Some((card, &answer)))?.document.payload {
        Payload::Receipt { outcome, .. } => Ok(Decided::Receipt(outcome)),
        Payload::Result { body: ResultBody::Error(code), .. } => Ok(Decided::Owner(code)),
        _ => Err(Error::Rejected("not an answer to a decision")),
    }
}
