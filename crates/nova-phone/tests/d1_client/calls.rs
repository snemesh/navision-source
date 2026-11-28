// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! call(): challenge and answer substitutions; walk(): one capture or a discarded resync, never mixed pages.
use super::*;

fn tasks_intent(limit: u16) -> Intent { Intent::Tasks { project: target().project, page: Page { limit, cursor: None } } }
fn cursor(context: &Context, intent: &Intent, snapshot: Id, next: u32) -> Vec<u8> {
    let mut c = context.clone(); c.channel = [0; 32]; c.attempt = [0; 32]; c.client_nonce = [0; 32]; c.server_nonce = [0; 32];
    c.challenge = [0; 32]; c.deadline = 0;
    let doc = Document { context: c, payload: Payload::Cursor(Cursor { operation: ReadKind::Tasks, scope: intent.scope(), snapshot,
        selection: intent.selection().unwrap(), next, expires: 60 }) };
    encode(&sign(doc)).unwrap()
}
/// A three-task owner capture paged one by one; `fault` mutates page n's result before signing.
fn paged(fault: fn(usize, &mut ResultBody)) -> Respond {
    let mut n = 0;
    Box::new(move |intent, context, proof| {
        let Intent::Tasks { page, .. } = intent else { panic!() };
        let start = page.cursor.as_ref().map_or(0, |_| n);
        let next = (start + 1 < 3).then(|| cursor(context, intent, id(50), start as u32 + 1));
        let mut body = ResultBody::Tasks { project: target().project, tasks: vec![task(start as u64 + 1)],
            page: PageInfo { snapshot: id(50), complete: next.is_none(), next } };
        fault(start, &mut body); n = start + 1;
        vec![owner_doc(context, Payload::Result { proof, body })]
    })
}
fn run_walk(respond: Respond) -> Done<Walk> {
    let owner = std::rc::Rc::new(std::cell::RefCell::new(Some(respond)));
    struct Shared(std::rc::Rc<std::cell::RefCell<Option<Respond>>>);
    let mut open = move || -> std::io::Result<Box<dyn Connection>> {
        let shared = Shared(owner.clone());
        Ok(Box::new(Owner::new(Box::new(move |i, c, p| (shared.0.borrow_mut().as_mut().unwrap())(i, c, p)))))
    };
    walk(&device(), &Keys, &mut Counter(0), &mut open, tasks_intent(1))
}

#[test]
fn verified_tasks_answer_and_every_challenge_substitution_is_rejected_before_proof() {
    let ok = |respond: Respond| { let mut o = Owner::new(respond); (call(&device(), &Keys, &mut Counter(0), &mut o, &tasks_intent(128)), o) };
    let (answer, o) = ok(paged(|_, b| { let ResultBody::Tasks { tasks, page, .. } = b else { panic!() };
        tasks.extend([task(2), task(3)]); *page = PageInfo { snapshot: id(50), next: None, complete: true }; }));
    assert!(answer.is_ok() && o.ended && o.proofs == 1);
    let substitutions: Vec<fn(&mut Document)> = vec![
        |d| d.context.channel = id(90), |d| d.context.attempt = id(90), |d| d.context.client_nonce = id(90),
        |d| d.context.grant = 2, |d| d.context.binding.epoch = id(90), |d| d.payload = Payload::Challenge { intent: id(90) },
        |d| d.context.deadline = 0, // device-key signature in an owner purpose
    ];
    for (n, change) in substitutions.into_iter().enumerate() {
        let mut o = Owner::new(paged(|_, _| {})); o.challenge = Box::new(change);
        let result = call(&device(), &Keys, &mut Counter(0), &mut o, &tasks_intent(128));
        assert!(matches!(result, Err(Error::Rejected(_))), "substitution {n}: {result:?}"); assert_eq!(o.proofs, 0, "substitution {n} got a proof");
    }
}

#[test]
fn answer_bound_to_another_proof_operation_or_page_limit_is_rejected() {
    let cases: Vec<Respond> = vec![
        Box::new(|_, c, _| vec![owner_doc(c, Payload::Result { proof: id(91), body: ResultBody::Tasks { project: target().project,
            tasks: vec![], page: PageInfo { snapshot: id(50), next: None, complete: true } } })]),
        Box::new(|_, c, p| vec![owner_doc(c, Payload::Result { proof: p, body: ResultBody::Questions { project: target().project,
            questions: vec![], page: PageInfo { snapshot: id(50), next: None, complete: true } } })]),
        Box::new(|_, c, p| vec![owner_doc(c, Payload::Receipt { proof: p, delivery: id(1), outcome: Outcome::Accepted })]),
        Box::new(|_, c, p| { let mut s = owner_doc(c, Payload::Result { proof: p, body: ResultBody::Error(nova_phone::ErrorCode::Forbidden) });
            s.signature[0] ^= 1; vec![s] }),
    ];
    for (n, respond) in cases.into_iter().enumerate() {
        let r = call(&device(), &Keys, &mut Counter(0), &mut Owner::new(respond), &tasks_intent(1));
        assert!(matches!(r, Err(Error::Rejected(_))), "case {n}: {r:?}");
    }
    let mut o = Owner::new(paged(|_, b| { let ResultBody::Tasks { tasks, .. } = b else { panic!() }; tasks.push(task(9)); }));
    assert!(matches!(call(&device(), &Keys, &mut Counter(0), &mut o, &tasks_intent(1)), Err(Error::Rejected(_))), "over page limit");
    let lost: Respond = Box::new(|_, _, _| vec![]);
    assert!(matches!(call(&device(), &Keys, &mut Counter(0), &mut Owner::new(lost), &tasks_intent(1)),
        Err(Error::Transport { after_proof: true, .. })), "lost answer after proof is an unknown outcome");
}

#[test]
fn walk_joins_one_capture_and_discards_resync_or_switched_snapshot() {
    assert_eq!(run_walk(paged(|_, _| {})).unwrap(), Walk::Complete(Items::Tasks(vec![task(1), task(2), task(3)])));
    let resync = run_walk(paged(|n, b| if n == 1 { *b = ResultBody::Error(nova_phone::ErrorCode::Unavailable) }));
    assert_eq!(resync.unwrap(), Walk::Resync(nova_phone::ErrorCode::Unavailable), "partial page 1 is not returned");
    let switched = run_walk(paged(|n, b| if n == 1 { let ResultBody::Tasks { page, .. } = b else { panic!() }; page.snapshot = id(51);
        if page.next.is_some() { page.next = None; page.complete = true; } }));
    assert!(matches!(switched, Err(Error::Rejected(_))), "{switched:?}");
    let skipped = run_walk(paged(|n, b| if n == 0 { let ResultBody::Tasks { tasks, .. } = b else { panic!() }; tasks.clear(); }));
    assert!(matches!(skipped, Err(Error::Rejected(_))), "a cursor that does not advance by the page count: {skipped:?}");
}
