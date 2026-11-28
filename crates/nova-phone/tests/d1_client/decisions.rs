// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! decide(): the proof of a decision is the decision key's, bound to the card and the answer; refusals change nothing.
use super::*;

fn card() -> Card {
    Card { target: target(), kind: CardKind::Approval, item: "item-1".into(), revision: 2, prompt: "Разрешить?".into(),
        tool: Some("Bash".into()), input: Some("ls".into()), options: vec![] }
}
/// The card as the client gets it: an item of a verified `Decisions` answer.
fn offered() -> Offered {
    let mut open = || -> std::io::Result<Box<dyn Connection>> {
        Ok(Box::new(Owner::new(Box::new(|_, c, p| {
            vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::Decisions { project: target().project, cards: vec![card()],
                page: PageInfo { snapshot: id(50), next: None, complete: true } } })]
        }))))
    };
    let first = Intent::Decisions { project: target().project, page: Page { limit: 16, cursor: None } };
    let Walk::Complete(Items::Cards(mut cards)) = walk(&device(), &Keys, &mut Counter(0), &mut open, first).unwrap() else { panic!() };
    assert_eq!(cards.len(), 1);
    cards.remove(0)
}
fn receipt(outcome: Outcome) -> Respond {
    Box::new(move |intent, context, proof| {
        vec![owner_doc(context, Payload::Receipt { proof, delivery: intent.delivery_digest(&context.binding).unwrap(), outcome })]
    })
}
fn run(signer: &dyn Signer, respond: Respond, answer: Answer) -> (Done<Decided>, Owner) {
    let mut o = Owner::new(respond);
    (decide(&device(), signer, &mut Counter(0), &mut o, &offered(), answer, [9; 16]), o)
}

#[test]
fn a_decision_is_proven_by_the_decision_key_and_answered_by_a_receipt() {
    for outcome in [Outcome::Accepted, Outcome::Conflict, Outcome::Uncertain] {
        let (done, o) = run(&Keys, receipt(outcome), Answer::Allow);
        assert_eq!(done.unwrap(), Decided::Receipt(outcome));
        assert!(o.ended && o.decisions == 1 && o.proofs == 0, "one decision proof, no ordinary proof");
    }
}

#[test]
fn an_owner_that_does_not_take_decisions_says_so_and_nothing_is_assumed() {
    let unsupported: Respond = Box::new(|_, c, p| vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::Error(nova_phone::ErrorCode::Unsupported) })]);
    assert_eq!(run(&Keys, unsupported, Answer::Deny).0.unwrap(), Decided::Owner(nova_phone::ErrorCode::Unsupported));
}

#[test]
fn an_answer_the_card_does_not_take_never_leaves_the_device() {
    let (done, o) = run(&Keys, receipt(Outcome::Accepted), Answer::Replies(vec!["да".into()]));
    assert!(matches!(done, Err(Error::Rejected("this card does not take that answer"))));
    assert_eq!((o.decisions, o.proofs), (0, 0));
}

#[test]
fn the_request_key_cannot_prove_a_decision() {
    /// A device whose signer uses the request key for every purpose (a wrong build, or a stolen request key).
    struct OneKey;
    fn request_key(d: Document) -> Result<Signed> {
        let role = d.payload.role();
        let bytes = preimage(&d, role.algorithm(), key_of(role).id())?;
        Ok(Signed { algorithm: role.algorithm(), key: key_of(role).id(), document: d, signature: raw_sign_as(Role::Device, &bytes) })
    }
    impl Signer for OneKey {
        fn sign(&self, d: Document) -> Result<Signed> { request_key(d) }
        fn decide(&self, d: Document, _: &Card, _: &Answer) -> Result<Signed> { request_key(d) }
    }
    let (done, o) = run(&OneKey, receipt(Outcome::Accepted), Answer::Allow);
    assert!(matches!(done, Err(Error::Transport { after_proof: true, .. })), "{done:?}");
    assert_eq!(o.decisions, 0, "the owner applied nothing");
}

#[test]
fn a_receipt_for_another_answer_or_a_lost_one_is_not_an_outcome() {
    // The owner (or something in between) answers about Deny while Allow was sent.
    let swapped: Respond = Box::new(|intent, context, proof| {
        let Intent::Decide { target, card, message, .. } = intent.clone() else { panic!() };
        let other = Intent::Decide { target, card, answer: Answer::Deny, message };
        vec![owner_doc(context, Payload::Receipt { proof, delivery: other.delivery_digest(&context.binding).unwrap(), outcome: Outcome::Accepted })]
    });
    assert!(matches!(run(&Keys, swapped, Answer::Allow).0, Err(Error::Rejected(_))));
    let lost: Respond = Box::new(|_, _, _| vec![]);
    assert!(matches!(run(&Keys, lost, Answer::Allow).0, Err(Error::Transport { after_proof: true, .. })), "unknown: ask again with the same id");
}

#[test]
fn the_person_is_shown_the_card_and_the_answer_that_are_signed() {
    /// A signer that records what it was asked to show and checks it against the document it signs.
    struct Shows(std::cell::RefCell<Vec<(Card, Answer)>>);
    impl Signer for Shows {
        fn sign(&self, d: Document) -> Result<Signed> { Keys.sign(d) }
        fn decide(&self, d: Document, card: &Card, answer: &Answer) -> Result<Signed> {
            let Payload::DecisionProof { card: named, answer: digest, .. } = &d.payload else { panic!("not a decision proof") };
            assert_eq!((card.digest().unwrap(), answer.digest(named).unwrap()), (*named, *digest));
            self.0.borrow_mut().push((card.clone(), answer.clone()));
            Keys.decide(d, card, answer)
        }
    }
    let shows = Shows(Default::default());
    assert_eq!(run(&shows, receipt(Outcome::Accepted), Answer::Deny).0.unwrap(), Decided::Receipt(Outcome::Accepted));
    assert_eq!(*shows.0.borrow(), vec![(card(), Answer::Deny)]);
    // A decision cannot be sent around the prompt: the ordinary call refuses the intent.
    let intent = Intent::Decide { target: target(), card: card().digest().unwrap(), answer: Answer::Allow, message: [9; 16] };
    let mut o = Owner::new(receipt(Outcome::Accepted));
    assert!(matches!(call(&device(), &Keys, &mut Counter(0), &mut o, &intent), Err(Error::Rejected("a decision is proven through decide()"))));
    assert_eq!((o.decisions, o.proofs), (0, 0));
}

#[test]
fn a_device_is_pinned_only_to_the_declaration_of_its_root_computer_and_profile() {
    use nova_phone::trust::Seen;
    let (device, seen) = Device::pinned(binding(), 1, &authority_public(), &signed_declaration(1), None).unwrap();
    assert_eq!((device.owner(), device.declaration()), (&public(true), declaration()));
    assert_eq!(seen, Seen { generation: 1, digest: declaration() });
    // Another root, another computer, a stale generation: no device, so no key to verify answers with.
    assert!(Device::pinned(binding(), 1, &[9; 32], &signed_declaration(1), None).is_err());
    let mut other = binding();
    other.computer = id(55);
    assert_eq!(Device::pinned(other, 1, &authority_public(), &signed_declaration(1), None).unwrap_err(), "declaration of another computer/profile");
    let (_, newer) = Device::pinned(binding(), 1, &authority_public(), &signed_declaration(2), Some(&seen)).unwrap();
    assert_eq!(Device::pinned(binding(), 1, &authority_public(), &signed_declaration(1), Some(&newer)).unwrap_err(), "stale declaration");
    // An owner that answers under the old declaration after the device moved on is refused before any proof.
    let (moved, _) = Device::pinned(binding(), 1, &authority_public(), &signed_declaration(2), Some(&seen)).unwrap();
    let mut o = Owner::new(receipt(Outcome::Accepted));
    o.challenge = Box::new(|d| d.context.declaration = declaration());
    let intent = Intent::Overview { page: Page { limit: 8, cursor: None } };
    assert!(matches!(call(&moved, &Keys, &mut Counter(0), &mut o, &intent), Err(Error::Rejected("challenge context substitution"))));
    assert_eq!(o.proofs, 0);
}

#[test]
fn cards_come_only_from_a_verified_answer() {
    assert_eq!(offered().card(), &card());
}
