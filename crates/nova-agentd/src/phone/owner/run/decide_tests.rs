// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Profile «Decisions» end to end through the relay and TLS into the production owner and the real Hub: the pending
//! question of the Runtime read as a signed card, answered under the decision key, applied by the Hub's own `reply`;
//! a repeat with the same message answers from the ledger, an answer to a card that is gone is a `Conflict`.
use super::{harness::{Stand, GRANTED}, tests::{page, walk}};
use crate::phone::{d1_fixture::{Keys, Rng}, owner::admission::Profile};
use nova_phone::app::{client::{self, Decided, Items, Walk}, Answer, CardKind, Intent, Outcome};

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_question_is_answered_from_the_phone_once_by_the_hubs_own_reply() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let device = s.device();
    let Ok(Walk::Complete(Items::Cards(cards))) = walk(&s, &device, Intent::Decisions { project: GRANTED[0].into(), page: page(8) }) else {
        panic!("the cards")
    };
    let offered = cards.iter().find(|c| c.card().kind == CardKind::Question).expect("the Runtime's pending question");
    assert!(offered.card().prompt.contains("Continue D1?") && offered.card().options == ["Yes", "No"], "{:?}", offered.card());
    let answer = || Answer::Replies(vec!["Yes".into()]);
    let decide = |message| client::decide(&device, &Keys, &mut Rng, &mut s.open().unwrap(), offered, answer(), message);
    assert_eq!(decide([1; 16]).unwrap(), Decided::Receipt(Outcome::Accepted));
    assert_eq!(decide([1; 16]).unwrap(), Decided::Receipt(Outcome::Accepted), "a repeat answers from the ledger, never applies twice");
    assert_eq!(decide([2; 16]).unwrap(), Decided::Receipt(Outcome::Conflict), "the card is gone: answered");
    let Ok(Walk::Complete(Items::Cards(after))) = walk(&s, &device, Intent::Decisions { project: GRANTED[0].into(), page: page(8) }) else {
        panic!("the cards")
    };
    assert!(after.iter().all(|c| c.card().item != offered.card().item), "the question is no longer pending");
}
