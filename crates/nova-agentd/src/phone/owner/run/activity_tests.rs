// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The activity of a conversation end to end (docs/phone/b2-activity.md): the real client adapter through the relay and
//! TLS into the production owner and the real Hub. A command waits for approval on a task: the phone reads it where it
//! was asked with the window's words, the steps before it in order and none of their output; the card of it carries the
//! same seq and time; answered from the phone, the watch of activity says it was settled. The text-only reads stay as
//! they were, and profile 1 serves none of it.
use super::{harness::{Stand, GRANTED, HANG}, tests::{page, walk}};
use crate::phone::{d1_fixture::{Keys, Rng}, owner::admission::Profile};
use nova_agent::{Approval, Event, Tool};
use nova_phone::{activity::{AskKind, Settlement, StepKind}, app::{client::{self, Decided, Items, Timeline, Walk}, Answer, Intent, Outcome, Target},
    Content};
use std::{sync::mpsc, thread, time::Instant};

const PUSH: &str = "git push -u origin nova/phone && gh pr create --draft --title Телефон";
const RAW: &str = "RAW-OUTPUT-c41b";
const ITEM: &str = "toolu_push";

/// The task of session 2 (project A) reads a file, then asks to run `PUSH`, as its CLI would say it.
fn ask_to_push(s: &Stand) {
    let id = s.r.sessions[2];
    s.r.gateway.on_hub(move |hub| {
        let now = Instant::now();
        hub.phone_test_event(id, Event::ToolStarted { id: "r1".into(), tool: Tool::Read { path: "/srv/p/Cargo.toml".into() } }, now);
        hub.phone_test_event(id, Event::ToolOutput { id: "r1".into(), delta: RAW.into() }, now);
        hub.phone_test_event(id, Event::ToolFinished { id: "r1".into(), ok: true, output: RAW.into() }, now);
        hub.phone_test_event(id, Event::Approval(Approval { id: ITEM.into(), tool: Tool::Command { command: PUSH.into(), cwd: None }, reason: None }), now);
        Ok(())
    }).unwrap();
}

fn activity(s: &Stand, target: &Target) -> Vec<nova_phone::Entry> {
    match walk(s, &s.device(), Intent::Activity { target: target.clone(), after: 0, page: page(4) }) {
        Ok(Walk::Complete(Items::Entries { entries, .. })) => entries,
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_command_waiting_for_approval_is_seen_where_it_was_asked_and_settled_from_the_phone() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    ask_to_push(&s);
    let target = s.target(2);
    let entries = activity(&s, &target);
    assert!(!format!("{entries:?}").contains(RAW), "no output reaches the phone");
    let at = |want: &dyn Fn(&Content) -> bool| entries.iter().position(|e| want(&e.content)).unwrap_or_else(|| panic!("{entries:#?}"));
    let read = at(&|c| matches!(c, Content::Step { call, kind: StepKind::Read, text } if call == "r1" && text == "Прочитать /srv/p/Cargo.toml"));
    let ended = at(&|c| *c == Content::StepEnded { call: "r1".into(), ok: true });
    let asked = at(&|c| *c == Content::Asked { item: ITEM.into(), kind: AskKind::Approval, text: format!("$ {PUSH}"), open: true });
    assert!(read < ended && ended < asked, "in the order they happened");
    // The card of the same item: its revision is the entry's seq, its time the entry's time.
    let Ok(Walk::Complete(Items::DatedCards(cards))) = walk(&s, &s.device(), Intent::DecisionsAt { project: GRANTED[0].into(), page: page(8) })
        else { panic!("the dated cards") };
    let (offered, when) = cards.iter().find(|(c, _)| c.card().item == ITEM).expect("the card of the command");
    assert_eq!((offered.card().revision, *when), (entries[asked].seq, entries[asked].at));
    assert!(*when > 0 && cards.iter().any(|(c, _)| c.card().prompt.contains("Continue D1?")), "the Runtime's question too");
    // A watch of activity sees it settled once the phone allowed it.
    let (seen, settled) = mpsc::channel();
    let (mut conn, device, watched) = (s.open().unwrap(), s.device(), target.clone());
    thread::spawn(move || {
        let _ = Timeline::activity(watched).watch(&device, &Keys, &mut Rng, &mut conn, 512 * 1024, &mut |e| { let _ = seen.send(e.clone()); });
    });
    let decided = client::decide(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap(), offered, Answer::Allow, [9; 16]).unwrap();
    assert_eq!(decided, Decided::Receipt(Outcome::Accepted));
    loop {
        let e = settled.recv_timeout(HANG).expect("the settlement on the watch of activity");
        if e.content == (Content::Settled { item: ITEM.into(), how: Settlement::Allowed }) { assert!(e.seq > entries[asked].seq); break; }
    }
    let again = activity(&s, &target);
    assert!(again.iter().any(|e| e.content == Content::Asked { item: ITEM.into(), kind: AskKind::Approval, text: format!("$ {PUSH}"), open: false }),
        "read back, it no longer waits");
    // The text-only read of the same journal is unchanged: the step and the ask are withheld there.
    let Ok(Walk::Complete(Items::Entries { entries: text, .. })) = walk(&s, &s.device(), Intent::Entries { target, after: 0, page: page(64) })
        else { panic!("Entries") };
    let withheld = text.iter().find(|e| e.seq == entries[asked].seq).expect("the same seq");
    assert_eq!(withheld.content, Content::Withheld);
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn profile_one_serves_no_activity() {
    let Some(s) = Stand::quiet(Profile::ONE) else { return };
    assert!(walk(&s, &s.device(), Intent::Activity { target: s.target(2), after: 0, page: page(8) }).is_err());
    assert!(walk(&s, &s.device(), Intent::DecisionsAt { project: GRANTED[0].into(), page: page(8) }).is_err());
}
