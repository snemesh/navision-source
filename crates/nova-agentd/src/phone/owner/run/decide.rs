// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A person's decision from the phone (profile «Decisions», docs/phone/b2-decisions.md §2): admission already
//! checked the proof under the registered decision key; here, in Hub actor turns under the release guard, the
//! owner checks that the intent's card is the LIVE card of that pending item (same incarnation, item, revision,
//! every field), reserves the delivery in the ledger, then compares again and applies the answer through the
//! existing consumer in ONE turn, and accepts the ledger row only after the Hub durably journaled the answer.
//! Outcomes: `Accepted`; `Conflict` — answered elsewhere, changed, gone, or the answer does not fit the card;
//! `Uncertain` — the apply's fate is unknown. A repeat with the same message never applies twice.
use super::{consume::{failed, turn}, End, Incarnation, Owner};
use crate::{hub::phone_cards::PendingCard, phone::{owner::{admission::Admitted, delivery::Reservation, gate::Release, guard::Incarnations},
    serve::hub::answered}};
use nova_phone::app::{Card, Id, Intent, Outcome, Payload, Target};
use std::time::Instant;

/// The phone's card of one pending item.
pub(super) fn card(c: &PendingCard, project: &str, incarnation: &Incarnation) -> Card {
    Card { target: Target { project: project.into(), session: c.session, incarnation: incarnation.incarnation(c.session, c.created) }, kind: c.kind,
        item: c.item.clone(), revision: c.revision, prompt: c.prompt.clone(), tool: c.tool.clone(), input: c.input.clone(), options: c.options.clone() }
}

/// The live pending item whose card has digest `wanted`, on `target`'s session.
fn live(hub: &crate::hub::Hub, target: &Target, wanted: &Id, incarnation: &Incarnation) -> Option<PendingCard> {
    hub.phone_cards(&target.project).into_iter()
        .filter(|c| c.session == target.session)
        .find(|c| card(c, &target.project, incarnation).digest().is_ok_and(|d| d == *wanted))
}

pub(super) fn decide(owner: &Owner, admitted: &Admitted) -> Result<(Release, Payload), End> {
    let Intent::Decide { target, card: wanted, answer, .. } = &admitted.intent else { return Err(failed("not Decide")) };
    let binding = &admitted.registration.binding;
    let receipt = |release, outcome| -> Result<(Release, Payload), End> {
        Ok((release, Payload::Receipt { proof: admitted.proof, delivery: admitted.intent.delivery_digest(binding).map_err(failed)?, outcome }))
    };
    // 1. The card is live and takes this kind of answer (no effect yet).
    let (t, w, i) = (target.clone(), *wanted, owner.incarnation.clone());
    let (checked, found) = turn(owner, admitted, move |hub| live(hub, &t, &w, &i))?;
    let fits = found.as_ref().is_some_and(|c| card(c, &target.project, &owner.incarnation).accepts(answer));
    // A repeat of an applied decision answers from the ledger even though the card is gone now.
    let known = owner.ledger.lock().map_err(failed)?.status(&admitted.intent, binding).map_err(failed)?;
    if let Some(outcome) = known { return receipt(checked, outcome); }
    let Some(pending) = found.filter(|_| fits) else { return receipt(checked, Outcome::Conflict) };
    // 2. Reserved durably before anything is applied.
    match owner.ledger.lock().map_err(failed)?.reserve(&admitted.intent, binding).map_err(failed)? {
        Reservation::Known(outcome) => return receipt(checked, outcome),
        Reservation::New => {}
    }
    // 3. Compared again and applied in one turn: nothing can answer it between the comparison and the apply.
    let (t, w, i, a) = (target.clone(), *wanted, owner.incarnation.clone(), answer.clone());
    let (release, applied) = turn(owner, admitted, move |hub| match live(hub, &t, &w, &i) {
        Some(card) => hub.phone_answer(&card, &a, Instant::now()).map(|()| card).map_err(Some),
        None => Err(None),
    })?;
    let outcome = match applied {
        Ok(card) => match answered(&owner.hub, &owner.journals, card.session, &card.item, card.revision) {
            Ok(true) => { owner.ledger.lock().map_err(failed)?.accept(&admitted.intent, binding).map_err(failed)?; Outcome::Accepted }
            _ => Outcome::Uncertain,
        },
        // Gone between the reservation and the apply, or the consumer refused it (answered elsewhere): nothing applied.
        Err(why) => { tracing::info!(item = %pending.item, ?why, "phone decision not applied"); Outcome::Conflict }
    };
    receipt(release, outcome)
}
