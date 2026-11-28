// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! mode(), set_mode() and act(): a mode switch, an archive and the other task actions are proven by the request key, as
//! one click on the desktop asks nothing more; a switch names only what the owner read out, and refusals send nothing.
use super::*;

fn offered() -> Vec<Mode> { vec![Mode::Reviewed, Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Auto] }
/// The Dispatcher's mode as the client gets it: a verified `Mode` answer.
fn current(mode: Mode, offered: Vec<Mode>) -> Current {
    let mut o = Owner::new(Box::new(move |_, c, p| {
        vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::Mode { target: target(), mode, offered: offered.clone() } })]
    }));
    let read = client::mode(&device(), &Keys, &mut Counter(0), &mut o, &target()).unwrap().unwrap();
    assert!(o.ended && o.proofs == 1 && o.decisions == 0, "a read is proven by the request key");
    read
}
fn receipt(outcome: Outcome) -> Respond {
    Box::new(move |intent, context, proof| {
        vec![owner_doc(context, Payload::Receipt { proof, delivery: intent.delivery_digest(&context.binding).unwrap(), outcome })]
    })
}

#[test]
fn a_mode_switch_is_proven_by_the_request_key_from_the_mode_the_owner_read() {
    let now = current(Mode::Auto, offered());
    assert_eq!((now.mode(), now.offered(), now.target()), (Mode::Auto, &offered()[..], &target()));
    for outcome in [Outcome::Accepted, Outcome::Conflict, Outcome::Uncertain] {
        let mut o = Owner::new(receipt(outcome));
        assert_eq!(client::set_mode(&device(), &Keys, &mut Counter(0), &mut o, &now, Mode::Ask, [3; 16]).unwrap(), Decided::Receipt(outcome));
        assert!(o.ended && o.proofs == 1 && o.decisions == 0, "an ordinary proof, nothing asked of the decision key");
    }
    // What was not offered, or no change at all, never leaves the device.
    let acp = current(Mode::Ask, vec![Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Auto]);
    for (from, to) in [(&acp, Mode::Reviewed), (&now, Mode::Auto)] {
        let mut o = Owner::new(receipt(Outcome::Accepted));
        assert!(matches!(client::set_mode(&device(), &Keys, &mut Counter(0), &mut o, from, to, [3; 16]), Err(Error::Rejected(_))));
        assert_eq!((o.proofs, o.decisions), (0, 0));
    }
}

#[test]
fn an_approved_intent_is_not_an_ordinary_call_and_no_signer_is_asked_to_approve() {
    let switch = Intent::SetMode { target: target(), from: Mode::Auto, to: Mode::Plan, message: [4; 16] };
    let archive = Intent::Archive { target: target(), message: [4; 16], with_work: false };
    for intent in [&switch, &archive] {
        let mut o = Owner::new(receipt(Outcome::Accepted));
        assert!(matches!(client::call(&device(), &Keys, &mut Counter(0), &mut o, intent), Err(Error::Rejected(_))), "{intent:?}");
    }
    /// A signer with the trait's refusing `approve`, as one with no decision key: it switches and archives all the same.
    struct Plain;
    impl Signer for Plain {
        fn sign(&self, d: Document) -> Result<Signed> { assert_eq!(d.payload.role(), Role::Device); Ok(sign(d)) }
        fn decide(&self, _: Document, _: &Card, _: &Answer) -> Result<Signed> { Err("no decision key") }
    }
    let mut o = Owner::new(receipt(Outcome::Accepted));
    let archived = client::act(&device(), &Plain, &mut Counter(0), &mut o, &target(), Action::Archive { with_work: false }, [5; 16]);
    assert_eq!(archived.unwrap(), Acted::Receipt(Outcome::Accepted));
    let now = current(Mode::Auto, offered());
    let mut o = Owner::new(receipt(Outcome::Accepted));
    assert_eq!(client::set_mode(&device(), &Plain, &mut Counter(0), &mut o, &now, Mode::Plan, [6; 16]).unwrap(), Decided::Receipt(Outcome::Accepted));
    assert_eq!((o.proofs, o.decisions), (1, 0), "the request key's proof, nothing approved");
}

#[test]
fn task_actions_answer_by_receipt_and_an_archive_of_work_asks_first() {
    let plain = [Action::Restore, Action::Snooze { until: Some(1_800_000_000_000) }, Action::Snooze { until: None }, Action::Stop,
        Action::Rename { title: "Сборка релиза".into() }];
    for action in plain {
        let mut o = Owner::new(receipt(Outcome::Accepted));
        assert_eq!(client::act(&device(), &Keys, &mut Counter(0), &mut o, &target(), action.clone(), [7; 16]).unwrap(), Acted::Receipt(Outcome::Accepted));
        assert!(o.ended && o.proofs == 1 && o.decisions == 0, "{action:?}: the request key");
    }
    let working = vec![Working { session: 8, title: "Тесты".into(), why: WorkReason::Turn }];
    let asks: Respond = Box::new(move |_, c, p| {
        vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::AtWork { target: target(), going: 2, working: working.clone() } })]
    });
    let mut o = Owner::new(asks);
    let acted = client::act(&device(), &Keys, &mut Counter(0), &mut o, &target(), Action::Archive { with_work: false }, [8; 16]).unwrap();
    assert_eq!(acted, Acted::AtWork { going: 2, working: vec![Working { session: 8, title: "Тесты".into(), why: WorkReason::Turn }] });
    assert_eq!((o.proofs, o.decisions), (1, 0), "an archive is proven by the request key, as the other actions");
    let mut o = Owner::new(receipt(Outcome::Accepted));
    let again = client::act(&device(), &Keys, &mut Counter(0), &mut o, &target(), Action::Archive { with_work: true }, [8; 16]).unwrap();
    assert_eq!(again, Acted::Receipt(Outcome::Accepted));
    // «With the work» is never answered by who works: an owner that does so is not believed.
    let wrong: Respond = Box::new(|_, c, p| {
        vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::AtWork { target: target(), going: 1,
            working: vec![Working { session: 7, title: "t".into(), why: WorkReason::Waits }] } })]
    });
    let mut o = Owner::new(wrong);
    assert!(matches!(client::act(&device(), &Keys, &mut Counter(0), &mut o, &target(), Action::Archive { with_work: true }, [9; 16]),
        Err(Error::Rejected(_))));
    // A receipt about another title is not an outcome.
    let swapped: Respond = Box::new(|intent, context, proof| {
        let Intent::Rename { target, message, .. } = intent.clone() else { panic!() };
        let other = Intent::Rename { target, message, title: "другое".into() };
        vec![owner_doc(context, Payload::Receipt { proof, delivery: other.delivery_digest(&context.binding).unwrap(), outcome: Outcome::Accepted })]
    });
    let mut o = Owner::new(swapped);
    assert!(matches!(client::act(&device(), &Keys, &mut Counter(0), &mut o, &target(), Action::Rename { title: "t".into() }, [10; 16]),
        Err(Error::Rejected(_))));
}

#[test]
fn the_task_list_and_the_archive_are_verified_reads() {
    let rows = vec![TaskRow { task: task(7), snoozed: Some(1_800_000_000_000) }, TaskRow { task: task(9), snoozed: None }];
    let given = rows.clone();
    let mut open = || -> std::io::Result<Box<dyn Connection>> {
        let rows = given.clone();
        Ok(Box::new(Owner::new(Box::new(move |_, c, p| {
            vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::TaskList { project: target().project, tasks: rows.clone(),
                page: PageInfo { snapshot: id(50), next: None, complete: true } } })]
        }))))
    };
    let first = Intent::TaskList { project: target().project, page: Page { limit: 16, cursor: None } };
    assert_eq!(walk(&device(), &Keys, &mut Counter(0), &mut open, first).unwrap(), Walk::Complete(Items::TaskRows(rows)));
    let closed = vec![ArchivedTask { target: target(), title: "Старая".into(), closed_at: 1_790_000_000_000 }];
    let archive = closed.clone();
    let mut o = Owner::new(Box::new(move |_, c, p| {
        vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::Archived { project: target().project, tasks: archive.clone() } })]
    }));
    let answer = client::call(&device(), &Keys, &mut Counter(0), &mut o, &Intent::Archived { project: target().project }).unwrap();
    assert!(matches!(answer.document.payload, Payload::Result { body: ResultBody::Archived { tasks, .. }, .. } if tasks == closed));
    // An archive of another project is not this answer.
    let mut o = Owner::new(Box::new(|_, c, p| {
        vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::Archived { project: "other-project".into(), tasks: vec![] } })]
    }));
    assert!(client::call(&device(), &Keys, &mut Counter(0), &mut o, &Intent::Archived { project: target().project }).is_err());
}
