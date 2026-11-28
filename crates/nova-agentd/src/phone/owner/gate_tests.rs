// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The gate itself: an effect under a release token runs only while the view has not cut its binding, and an event
//! applied under the view's lock orders every effect before or after it — none slips in between.
use super::*;
use crate::phone::owner::{feed::{tests::{binding, registration, snapshot}, Change, Event}, ports::{Registration, Registry}};
use std::sync::atomic::{AtomicU64, Ordering};

fn setup() -> (Arc<Mutex<View>>, Gate, Release) {
    let view = Arc::new(Mutex::new(View::default()));
    view.lock().unwrap().apply(snapshot(1, &[1, 2], &[]));
    let entry = view.entry(&binding(1)).unwrap();
    let gate = Gate::new(view.clone());
    (view, gate, Release::new(binding(1), entry.revision))
}

fn apply(view: &Arc<Mutex<View>>, event: Event) { view.lock().unwrap().apply(event); }

#[test]
fn a_send_after_its_binding_is_cut_is_refused_and_does_not_run() {
    let sent = AtomicU64::new(0);
    let send = || { sent.fetch_add(1, Ordering::SeqCst); };
    let (view, gate, release) = setup();
    assert_eq!(gate.send(&release, send), Ok(()));
    apply(&view, Event::Update { generation: 2, change: Change::Tombstone(binding(2)) });
    assert_eq!(gate.send(&release, send), Ok(()), "another registration's revoke");
    for change in [Change::Tombstone(binding(1)), Change::Live(Registration { say: false, ..registration(1) }), Change::Declaration([9; 32])] {
        let (view, gate, release) = setup();
        apply(&view, Event::Update { generation: 2, change });
        assert_eq!(gate.send(&release, send), Err(Refusal::Stale));
    }
    let (view, gate, release) = setup();
    apply(&view, Event::Lost);
    assert_eq!(gate.send(&release, send), Err(Refusal::Stale), "a stale view sends nothing");
    apply(&view, snapshot(1, &[1, 2], &[]));
    let owed = view.lock().unwrap().owed().clone();
    view.lock().unwrap().settled(&owed);
    assert_eq!(gate.send(&release, send), Err(Refusal::Stale), "a token from before the staleness never revives");
    assert_eq!(sent.load(Ordering::SeqCst), 2, "the refused effects never ran");
}

#[test]
fn no_send_completes_after_the_revoke_was_applied() {
    // Real threads: a writer sends under one token as fast as it can; the feed revokes. Every send that the gate let
    // through finished before `apply` returned; none after.
    for _ in 0..32 {
        let (view, gate, release) = setup();
        let sent = Arc::new(AtomicU64::new(0));
        let writer = {
            let (gate, sent) = (gate.clone(), sent.clone());
            std::thread::spawn(move || while gate.send(&release, || { sent.fetch_add(1, Ordering::SeqCst); }).is_ok() {})
        };
        while sent.load(Ordering::SeqCst) < 3 { std::thread::yield_now(); }
        apply(&view, Event::Update { generation: 2, change: Change::Tombstone(binding(1)) });
        let at_revoke = sent.load(Ordering::SeqCst);
        writer.join().unwrap();
        assert_eq!(sent.load(Ordering::SeqCst), at_revoke, "a send after the revoke");
    }
}

#[test]
fn an_effect_that_panics_poisons_the_gate_closed() {
    let (_, gate, release) = setup();
    let poisoner = gate.clone();
    let release2 = release.clone();
    let _ = std::thread::spawn(move || poisoner.send(&release2, || panic!("effect failed"))).join();
    assert_eq!(gate.send(&release, || ()), Err(Refusal::Stale));
}
