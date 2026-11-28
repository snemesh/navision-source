// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Timeline: replay/replace cache semantics, proven boundary on reconnect, Gap forces full replay, bad frames rejected.
use super::*;

/// A scripted stream: events become frames chained exactly as an honest owner does; `fault` may corrupt frame n.
fn stream(events: Vec<StreamEvent>, fault: fn(usize, &mut Stream)) -> Respond {
    let mut events = Some(events);
    Box::new(move |_, context, proof| {
        let (mut out, mut previous) = (vec![], [0; 32]);
        for (n, event) in events.take().unwrap().into_iter().enumerate() {
            let mut s = Stream { proof, subscription: id(60), sequence: n as u64, previous: if n == 0 { [0; 32] } else { previous }, cutoff: 1, event };
            fault(n, &mut s);
            let signed = owner_doc(context, Payload::Stream(s)); previous = signed.digest().unwrap(); out.push(signed);
        }
        out
    })
}
fn ack(last_seq: u64, boundary: Option<nova_phone::Entry>) -> StreamEvent { StreamEvent::Ack { last_seq, boundary } }
fn run(t: &mut Timeline, respond: Respond) -> (Ended, Vec<u64>, Intent) {
    let mut o = Owner::new(respond); let mut seen = vec![];
    let ended = t.watch(&device(), &Keys, &mut Counter(0), &mut o, 512 * 1024, &mut |e| seen.push(e.seq)).unwrap();
    (ended, seen, Intent::Watch { target: target(), after: 0, budget: 0 })
}
fn texts(t: &Timeline) -> Vec<(u64, String)> {
    t.entries().map(|e| (e.seq, match &e.content { nova_phone::Content::User { text } => text.clone(), _ => String::new() })).collect()
}

#[test]
fn replay_then_reconnect_proves_boundary_replaces_it_and_drops_everything_above() {
    let mut t = Timeline::new(target());
    let (end, seen, _) = run(&mut t, stream(vec![ack(3, None), StreamEvent::Entry(entry_at(1, "a")), StreamEvent::Entry(entry_at(2, "b")),
        StreamEvent::Entry(entry_at(3, "c-partial"))], |_, _| {}));
    assert!(matches!(end, Ended::Interrupted(_))); assert_eq!(seen, [1, 2, 3]); assert_eq!(t.after(), 3);
    // Reconnect: boundary 3 is the newest snapshot of mutable seq 3; 4 follows.
    let (end, _, _) = run(&mut t, stream(vec![ack(4, Some(entry_at(3, "c-final"))), StreamEvent::Entry(entry_at(4, "d"))], |_, _| {}));
    assert!(matches!(end, Ended::Interrupted(_)));
    assert_eq!(texts(&t), [(1, "a".into()), (2, "b".into()), (3, "c-final".into()), (4, "d".into())]);
}

#[test]
fn unproven_boundary_gap_and_broken_chain_never_change_the_cache_wrongly() {
    let mut t = Timeline::new(target());
    run(&mut t, stream(vec![ack(2, None), StreamEvent::Entry(entry_at(1, "a")), StreamEvent::Entry(entry_at(2, "b"))], |_, _| {}));
    let before = texts(&t);
    // after = 2 but the owner offers an Ack without the boundary: rejected, cache untouched.
    let (end, seen, _) = run(&mut t, stream(vec![ack(2, None), StreamEvent::Entry(entry_at(3, "x"))], |_, _| {}));
    assert!(matches!(end, Ended::Rejected(_)) && seen.is_empty()); assert_eq!(texts(&t), before);
    // Initial Gap: nothing applied, next watch must replay all and replace the cache.
    let (end, _, _) = run(&mut t, stream(vec![StreamEvent::Gap], |_, _| {}));
    assert!(matches!(end, Ended::Gap)); assert!(t.needs_replay() && t.after() == 0); assert_eq!(texts(&t), before);
    run(&mut t, stream(vec![ack(5, None), StreamEvent::Entry(entry_at(5, "fresh"))], |_, _| {}));
    assert_eq!(texts(&t), [(5, "fresh".into())], "full replay replaces the stale cache");
    type Fault = fn(usize, &mut Stream);
    let corrupt: Vec<(&str, Fault)> = vec![
        ("sequence gap", |n, s| if n == 2 { s.sequence = 3 }), ("previous", |n, s| if n == 2 { s.previous = id(1) }),
        ("subscription", |n, s| if n == 2 { s.subscription = id(61) }), ("cutoff", |n, s| if n == 2 { s.cutoff = 2 }),
        ("proof", |n, s| if n == 2 { s.proof = id(1) }),
    ];
    for (name, fault) in corrupt {
        let mut t = Timeline::new(target());
        let (end, seen, _) = run(&mut t, stream(vec![ack(2, None), StreamEvent::Entry(entry_at(1, "a")), StreamEvent::Entry(entry_at(2, "b"))], fault));
        assert!(matches!(end, Ended::Rejected(_)), "{name}: {end:?}"); assert_eq!(seen, [1], "{name}: only verified frames applied");
    }
    let mut t = Timeline::new(target());
    let (end, _, _) = run(&mut t, stream(vec![ack(1, None), StreamEvent::Gap, StreamEvent::Entry(entry_at(1, "late"))], |_, _| {}));
    assert!(matches!(end, Ended::Gap) && t.entries().count() == 0, "nothing after terminal");
}
