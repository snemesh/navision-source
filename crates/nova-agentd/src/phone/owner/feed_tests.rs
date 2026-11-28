// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The registry view: strict generation order, tombstones for good, rollback and loss block admission until a snapshot.
use super::*;
use crate::phone::d1_fixture::keys;

/// Registration `n`, never the public test keys' own binding (`keys::binding`).
pub(crate) fn binding(n: u8) -> Binding { Binding { device: [0x40 + n; 32], ..keys::binding() } }

pub(crate) fn registration(n: u8) -> Registration {
    Registration { binding: binding(n), request: keys::public(false), decision: None, grant: 1, projects: vec![keys::target().project],
        say: true, decide: false }
}

pub(crate) fn snapshot(generation: u64, live: &[u8], dead: &[u8]) -> Event {
    Event::Snapshot { generation, declaration: keys::declaration(), registrations: live.iter().map(|n| registration(*n)).collect(),
        tombstones: dead.iter().map(|n| binding(*n)).collect() }
}

fn cut(of: &[u8]) -> Cut { Cut::Some(of.iter().map(|n| binding(*n)).collect()) }

fn update(generation: u64, change: Change) -> Event { Event::Update { generation, change } }

/// The registration as admission would read it once the owed cut is done (the `Streams` port confirmed it).
fn read(view: &mut View, binding: &Binding) -> Option<Registration> {
    let owed = view.owed().clone();
    view.settled(&owed);
    view.entry(binding).map(|e| e.registration)
}

#[test]
fn nothing_is_known_before_the_first_snapshot() {
    let mut view = View::default();
    assert_eq!(read(&mut view, &binding(1)), None);
    assert_eq!(view.declaration(), None);
    let applied = view.apply(update(1, Change::Live(registration(1))));
    assert_eq!(applied.stale, Some(Staleness::NoSnapshot));
    assert_eq!(read(&mut view, &binding(1)), None, "an update without a snapshot proves nothing");
    let applied = view.apply(snapshot(5, &[1, 2], &[]));
    assert_eq!((applied.generation, applied.stale), (Some(5), None));
    assert_eq!(read(&mut view, &binding(1)), Some(registration(1)));
    assert_eq!(view.declaration(), Some(keys::declaration()));
}

#[test]
fn a_revoke_is_a_tombstone_for_good_and_cuts_only_its_registration() {
    let mut view = View::default();
    view.apply(snapshot(1, &[1, 2], &[]));
    let applied = view.apply(update(2, Change::Tombstone(binding(1))));
    assert_eq!(applied, Applied { cut: cut(&[1]), generation: Some(2), stale: None });
    assert_eq!(read(&mut view, &binding(1)), None);
    assert_eq!(read(&mut view, &binding(2)), Some(registration(2)));
    // The authority itself cannot bring it back: that is a broken feed, not an update.
    let applied = view.apply(update(3, Change::Live(registration(1))));
    assert_eq!(applied.stale, Some(Staleness::Resurrected));
    assert!(!view.fresh());
    assert_eq!(read(&mut view, &binding(2)), None, "a stale view answers for no one");
}

#[test]
fn a_reduced_or_changed_grant_cuts_and_a_new_registration_does_not() {
    let mut view = View::default();
    view.apply(snapshot(1, &[1], &[]));
    let reduced = Registration { grant: 2, say: false, ..registration(1) };
    assert_eq!(view.apply(update(2, Change::Live(reduced.clone()))).cut, cut(&[1]));
    assert_eq!(read(&mut view, &binding(1)), Some(reduced.clone()));
    assert_eq!(view.apply(update(3, Change::Live(reduced))).cut, Cut::Nothing, "the same state again changes nothing");
    let fewer = Registration { grant: 3, projects: vec![], ..registration(1) };
    assert_eq!(view.apply(update(4, Change::Live(fewer))).cut, cut(&[1]));
    assert_eq!(view.apply(update(5, Change::Live(registration(2)))).cut, Cut::Nothing);
}

#[test]
fn another_declaration_cuts_everything() {
    let mut view = View::default();
    view.apply(snapshot(1, &[1, 2], &[]));
    assert_eq!(view.apply(update(2, Change::Declaration(keys::declaration()))).cut, Cut::Nothing);
    assert_eq!(view.apply(update(3, Change::Declaration([9; 32]))).cut, Cut::All);
    assert_eq!(view.declaration(), Some([9; 32]));
}

#[test]
fn replay_and_omission_block_until_a_fresh_snapshot() {
    for generation in [1, 2, 4, 0] {
        let mut view = View::default();
        view.apply(snapshot(2, &[1], &[]));
        let applied = view.apply(update(generation, Change::Tombstone(binding(1))));
        assert_eq!(applied, Applied { cut: Cut::All, generation: None, stale: Some(Staleness::Order) }, "generation {generation}");
        assert_eq!(read(&mut view, &binding(1)), None);
        // Even the right next generation is refused now: only a snapshot restores the view.
        assert_eq!(view.apply(update(3, Change::Tombstone(binding(1)))).stale, Some(Staleness::NoSnapshot));
        // A snapshot must reach the highest generation the feed named, even in a refused update.
        assert_eq!(view.apply(snapshot(generation.max(2) + 2, &[], &[1])).stale, None);
        assert!(view.fresh());
        assert_eq!(read(&mut view, &binding(1)), None);
    }
}

#[test]
fn a_lost_feed_blocks_and_the_same_registry_again_restores() {
    let mut view = View::default();
    view.apply(snapshot(7, &[1], &[2]));
    assert_eq!(view.apply(Event::Lost), Applied { cut: Cut::All, generation: None, stale: Some(Staleness::Lost) });
    assert_eq!(read(&mut view, &binding(1)), None);
    // A resync at the same generation is accepted only if it is the same registry.
    assert_eq!(view.apply(snapshot(7, &[1, 3], &[2])).stale, Some(Staleness::Rollback));
    let applied = view.apply(snapshot(7, &[1], &[2]));
    assert_eq!(applied.stale, None);
    assert_eq!(applied.cut, Cut::All, "after staleness nothing old is assumed still running");
    assert_eq!(read(&mut view, &binding(1)), Some(registration(1)));
}

#[test]
fn a_rollback_snapshot_is_refused_after_a_restart_of_the_feed() {
    let mut view = View::default();
    view.apply(snapshot(3, &[1, 2], &[]));
    view.apply(update(4, Change::Tombstone(binding(1))));
    // An older generation, or a newer one that forgot the tombstone, is the old registry played back.
    assert_eq!(view.apply(snapshot(3, &[1, 2], &[])).stale, Some(Staleness::Rollback));
    assert_eq!(view.apply(snapshot(9, &[1, 2], &[])).stale, Some(Staleness::Rollback));
    assert_eq!(view.apply(snapshot(9, &[1, 2], &[1])).stale, Some(Staleness::Resurrected));
    let applied = view.apply(snapshot(9, &[2], &[1]));
    assert_eq!((applied.generation, applied.stale), (Some(9), None));
    assert_eq!(read(&mut view, &binding(2)), Some(registration(2)));
}

#[test]
fn a_fresh_snapshot_cuts_what_it_changed() {
    let mut view = View::default();
    view.apply(snapshot(1, &[1, 2, 3], &[]));
    let mut registrations = vec![registration(1), Registration { grant: 2, ..registration(2) }];
    registrations.push(registration(4));
    let applied = view.apply(Event::Snapshot { generation: 5, declaration: keys::declaration(), registrations, tombstones: vec![binding(3)] });
    assert_eq!(applied.cut, cut(&[2, 3]));
}

#[test]
fn the_shared_view_answers_through_its_lock() {
    let view = Arc::new(Mutex::new(View::default()));
    view.lock().unwrap().apply(snapshot(1, &[1], &[]));
    assert_eq!(view.entry(&binding(1)).map(|e| e.registration), Some(registration(1)), "the first snapshot owes no cut");
    view.lock().unwrap().apply(Event::Lost);
    assert_eq!(view.entry(&binding(1)), None);
    assert_eq!(view.lock().unwrap().declaration(), None);
}

#[test]
fn a_resync_below_the_high_water_mark_stays_stale() {
    // Review 578, finding 1: g2 → update g4 (a gap: refused, but it proves the registry reached g4) → g2 again.
    let mut view = View::default();
    view.apply(snapshot(2, &[1], &[]));
    assert_eq!(view.apply(update(4, Change::Tombstone(binding(1)))).stale, Some(Staleness::Order));
    assert_eq!(view.apply(snapshot(2, &[1], &[])).stale, Some(Staleness::Rollback), "the same g2 is now older than g4");
    assert_eq!(read(&mut view, &binding(1)), None);
    assert_eq!(view.apply(snapshot(3, &[1], &[])).stale, Some(Staleness::Rollback));
    assert_eq!(view.apply(snapshot(4, &[1], &[])).stale, None, "g4 is the newest the feed named");
    assert_eq!(read(&mut view, &binding(1)), Some(registration(1)));
    // A refused update before any snapshot raises the mark too.
    let mut view = View::default();
    view.apply(update(7, Change::Tombstone(binding(1))));
    assert_eq!(view.apply(snapshot(6, &[1], &[])).stale, Some(Staleness::Rollback));
    assert_eq!(view.apply(snapshot(7, &[1], &[])).stale, None);
}

#[test]
fn an_owed_cut_refuses_its_binding_even_after_a_resync() {
    let mut view = View::default();
    view.apply(snapshot(1, &[1, 2], &[]));
    view.apply(update(2, Change::Live(Registration { grant: 2, ..registration(1) })));
    assert_eq!(view.entry(&binding(1)), None, "cut, not yet confirmed done");
    assert!(view.entry(&binding(2)).is_some(), "others are untouched");
    view.apply(Event::Lost);
    assert_eq!(view.apply(snapshot(3, &[2], &[])).stale, None);
    assert!(view.fresh());
    assert_eq!(view.entry(&binding(2)), None, "the Lost owes a cut of everything");
    let owed = view.owed().clone();
    assert_eq!(owed, Cut::All);
    view.settled(&owed);
    assert!(view.entry(&binding(2)).is_some());
}

#[test]
fn a_revoke_in_the_missed_update_keeps_the_device_out() {
    // Requested with review 578: the update refused for its gap carried this device's tombstone.
    let mut view = View::default();
    view.apply(snapshot(2, &[1], &[]));
    assert!(read(&mut view, &binding(1)).is_some(), "active at g2");
    assert_eq!(view.apply(update(4, Change::Tombstone(binding(1)))).stale, Some(Staleness::Order));
    assert_eq!(read(&mut view, &binding(1)), None);
    assert_eq!(view.apply(snapshot(2, &[1], &[])).stale, Some(Staleness::Rollback), "the old g2 again");
    assert!(!view.fresh());
    assert_eq!(read(&mut view, &binding(1)), None, "not admitted on the replayed snapshot");
    assert_eq!(view.apply(snapshot(4, &[], &[1])).stale, None, "g4 with the tombstone: fresh again");
    assert!(view.fresh());
    assert_eq!(read(&mut view, &binding(1)), None, "and the device stays revoked");
    assert_eq!(view.apply(snapshot(5, &[1], &[1])).stale, Some(Staleness::Resurrected), "it never comes back");
    assert_eq!(view.apply(snapshot(5, &[1], &[])).stale, Some(Staleness::Rollback), "nor by forgetting its tombstone");
    assert_eq!(read(&mut view, &binding(1)), None);
    assert_eq!(view.apply(snapshot(6, &[2], &[1])).stale, None, "only a fresh snapshot at or above the mark restores");
    assert!(view.fresh());
    assert_eq!(read(&mut view, &binding(1)), None);
    assert_eq!(read(&mut view, &binding(2)), Some(registration(2)));
}

#[test]
fn a_release_token_holds_until_its_binding_is_cut() {
    let mut view = View::default();
    view.apply(snapshot(1, &[1, 2], &[]));
    let token = view.entry(&binding(1)).unwrap().revision;
    assert!(view.holds(&binding(1), token));
    view.apply(update(2, Change::Tombstone(binding(2))));
    assert!(view.holds(&binding(1), token), "another registration's cut leaves it");
    view.apply(update(3, Change::Live(Registration { say: false, ..registration(1) })));
    assert!(!view.holds(&binding(1), token));
    let owed = view.owed().clone();
    view.settled(&owed);
    assert!(!view.holds(&binding(1), token), "settling the cut does not revive an old token");
    let fresh = view.entry(&binding(1)).unwrap().revision;
    assert!(view.holds(&binding(1), fresh));
    view.apply(Event::Lost);
    assert!(!view.holds(&binding(1), fresh), "staleness cuts every token");
}

#[test]
fn a_refused_snapshot_still_raises_the_high_water_mark() {
    // Review 582, finding 1: a trusted snapshot refused for its state still proves the registry reached its generation.
    // g2 (A live, B tombstoned) → g4 forgetting B (refused) → the old g2 again must not make A admitted.
    let mut view = View::default();
    view.apply(snapshot(2, &[1], &[2]));
    assert!(read(&mut view, &binding(1)).is_some());
    assert_eq!(view.apply(snapshot(4, &[1], &[])).stale, Some(Staleness::Rollback), "g4 forgot B's tombstone");
    assert_eq!(view.apply(snapshot(2, &[1], &[2])).stale, Some(Staleness::Rollback), "g2 is below the g4 the feed named");
    assert_eq!(read(&mut view, &binding(1)), None, "A stays out: a revoke at g3 may be lost");
    // The same for a snapshot refused for resurrecting a tombstone.
    assert_eq!(view.apply(snapshot(7, &[2], &[2])).stale, Some(Staleness::Resurrected));
    assert_eq!(view.apply(snapshot(5, &[1], &[2])).stale, Some(Staleness::Rollback), "below the refused g7");
    assert_eq!(read(&mut view, &binding(1)), None);
    assert_eq!(view.apply(snapshot(7, &[1], &[2])).stale, None, "a consistent snapshot at the mark restores");
    assert_eq!(read(&mut view, &binding(1)), Some(registration(1)));
}
