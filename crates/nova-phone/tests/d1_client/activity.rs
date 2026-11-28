// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Activity on the client (docs/phone/b2-activity.md): a timeline of activity watches with `WatchActivity` and keeps its
//! entries; a text timeline (`Watch`) and a text read (`Entries`) refuse activity an owner slipped in; the dated cards of
//! `DecisionsAt` come out as cards `decide()` takes, with their time.
use super::*;
use nova_phone::{activity::{AskKind, StepKind}, Content};

fn step(seq: u64) -> nova_phone::Entry {
    nova_phone::Entry { seq, at: 1_000 + seq as i64, content: Content::Step { call: "c1".into(), kind: StepKind::Command, text: "$ git push …".into() } }
}
fn asked(seq: u64) -> nova_phone::Entry {
    nova_phone::Entry { seq, at: 2_000, content: Content::Asked { item: "toolu_1".into(), kind: AskKind::Approval, text: "$ git push …".into(), open: true } }
}
/// An owner whose stream is `events` after an Ack, whichever watch was asked; it records the intent.
fn streaming(asked_for: std::rc::Rc<std::cell::RefCell<Option<Intent>>>, entries: Vec<nova_phone::Entry>) -> Owner {
    let mut entries = Some(entries);
    Owner::new(Box::new(move |intent, context, proof| {
        *asked_for.borrow_mut() = Some(intent.clone());
        let events = std::iter::once(StreamEvent::Ack { last_seq: 2, boundary: None }).chain(entries.take().unwrap().into_iter().map(StreamEvent::Entry));
        let mut previous = [0; 32];
        events.enumerate().map(|(n, event)| {
            let s = Stream { proof, subscription: id(60), sequence: n as u64, previous: if n == 0 { [0; 32] } else { previous }, cutoff: 1, event };
            let signed = owner_doc(context, Payload::Stream(s)); previous = signed.digest().unwrap(); signed
        }).collect()
    }))
}

#[test]
fn a_timeline_of_activity_watches_with_activity_and_a_text_one_refuses_it() {
    let asked_for = std::rc::Rc::new(std::cell::RefCell::new(None));
    let mut t = Timeline::activity(target());
    let mut seen = vec![];
    let mut o = streaming(asked_for.clone(), vec![step(1), asked(2)]);
    let ended = t.watch(&device(), &Keys, &mut Counter(0), &mut o, 512 * 1024, &mut |e| seen.push(e.content.clone())).unwrap();
    assert!(matches!(ended, Ended::Interrupted(_)) && t.watches_activity());
    assert!(matches!(asked_for.borrow().as_ref(), Some(Intent::WatchActivity { after: 0, .. })), "{:?}", asked_for.borrow());
    assert_eq!(seen, vec![step(1).content, asked(2).content]);
    // The same frames to a text timeline: the first activity entry is refused, the cache keeps none of it.
    let mut text = Timeline::new(target());
    let mut o = streaming(asked_for.clone(), vec![step(1)]);
    let ended = text.watch(&device(), &Keys, &mut Counter(0), &mut o, 512 * 1024, &mut |_| {}).unwrap();
    assert!(matches!(ended, Ended::Rejected(_)), "{ended:?}");
    assert!(matches!(asked_for.borrow().as_ref(), Some(Intent::Watch { .. })));
    assert_eq!(text.entries().count(), 0);
}

#[test]
fn activity_belongs_to_the_answers_of_activity_and_cards_come_with_their_time() {
    let (owner, ctx, proof) = (public(true), full(), id(15));
    let page = Page { limit: 8, cursor: None };
    let read = Intent::Activity { target: target(), after: 0, page: page.clone() };
    let entries = Intent::Entries { target: target(), after: 0, page: page.clone() };
    let body = |activity: bool| {
        let (entries, last_seq) = (vec![step(1), asked(2)], 2);
        let page = PageInfo { snapshot: id(11), next: None, complete: true };
        if activity { ResultBody::Activity { target: target(), entries, last_seq, page } } else { ResultBody::Entries { target: target(), entries, last_seq, page } }
    };
    let answer = |b| owner_doc(&ctx, Payload::Result { proof, body: b });
    validate_answer(&answer(body(true)), &owner, &ctx, proof, &read, 0).unwrap();
    assert!(validate_answer(&answer(body(true)), &owner, &ctx, proof, &entries, 0).is_err(), "activity is no answer to Entries");
    // An owner cannot sign activity into a text answer at all: its preimage refuses.
    assert!(preimage(&Document { context: ctx.clone(), payload: Payload::Result { proof, body: body(false) } }, Algorithm::Ed25519,
        public(true).id()).is_err());
    let card = Card { target: target(), kind: CardKind::Approval, item: "toolu_1".into(), revision: 2, prompt: "$ git push".into(), tool: Some("command".into()),
        input: Some("{}".into()), options: vec![] };
    let dated = ResultBody::DecisionsAt { project: target().project, cards: vec![Dated { card: card.clone(), at: 2_000 }],
        page: PageInfo { snapshot: id(11), next: None, complete: true } };
    let intent = Intent::DecisionsAt { project: target().project, page };
    validate_answer(&answer(dated.clone()), &owner, &ctx, proof, &intent, 0).unwrap();
    let mut o = Owner::new(Box::new(move |_, context, proof| vec![owner_doc(context, Payload::Result { proof, body: dated.clone() })]));
    let Walk::Complete(Items::DatedCards(cards)) = walk(&device(), &Keys, &mut Counter(0), &mut || Ok(Box::new(std::mem::replace(&mut o,
        Owner::new(Box::new(|_, _, _| vec![])))) as Box<dyn Connection>), intent).unwrap() else { panic!() };
    assert_eq!((cards[0].0.card(), cards[0].1), (&card, 2_000));
}
