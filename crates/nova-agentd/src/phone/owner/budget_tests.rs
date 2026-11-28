// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Budgets before and after authentication: every boundary, overflow as a refusal, fairness, time only as an argument.
use super::*;
use crate::phone::owner::feed::{tests::binding, Cut};

fn small() -> Limits { Limits { per_registration: 2, total: 4, reserve: 0, pre_auth: 3, claims_per_registration: 2, ..Limits::default() } }

/// A connection through handshake and proof for registration `n`.
fn live(budget: &mut Budget, n: u8, now: u64) -> Result<Conn, Overflow> {
    let conn = budget.accept(now)?;
    budget.claim(conn, &binding(n), now)?;
    budget.authenticate(conn, now)?;
    Ok(conn)
}

#[test]
fn handshakes_are_admitted_at_the_rate_with_a_burst() {
    let mut budget = Budget::new(Limits { pre_auth: 100, ..Limits::default() }, 0);
    for _ in 0..32 { budget.accept(0).unwrap(); }
    assert_eq!(budget.accept(0), Err(Overflow::Rate), "burst 32");
    for conn in 1..=32 { budget.close(conn); }
    assert_eq!(budget.accept(0), Err(Overflow::Rate), "closing does not refill the bucket");
    for _ in 0..16 { budget.accept(1).unwrap(); }
    assert_eq!(budget.accept(1), Err(Overflow::Rate), "16 per second");
    for _ in 0..32 { budget.accept(100).unwrap(); }
    assert_eq!(budget.accept(100), Err(Overflow::Rate), "a long quiet refills up to the burst only");
}

#[test]
fn the_pre_auth_pool_is_bounded_and_freed_by_authentication() {
    let mut budget = Budget::new(small(), 0);
    let first = budget.accept(0).unwrap();
    budget.accept(0).unwrap();
    budget.accept(0).unwrap();
    assert_eq!(budget.accept(0), Err(Overflow::PreAuth));
    budget.claim(first, &binding(1), 0).unwrap();
    budget.authenticate(first, 0).unwrap();
    budget.accept(0).unwrap();
}

#[test]
fn one_registration_cannot_fill_the_pre_auth_pool_with_claims() {
    let mut budget = Budget::new(Limits { pre_auth: 8, ..Limits::default() }, 0);
    let conns: Vec<Conn> = (0..4).map(|_| budget.accept(0).unwrap()).collect();
    budget.claim(conns[0], &binding(1), 0).unwrap();
    budget.claim(conns[1], &binding(1), 0).unwrap();
    assert_eq!(budget.claim(conns[2], &binding(1), 0), Err(Overflow::Registration));
    assert_eq!(budget.held(), 3, "the refused connection is released");
    budget.claim(conns[3], &binding(2), 0).unwrap();
}

#[test]
fn authenticated_connections_are_bounded_per_registration_and_in_total() {
    let mut budget = Budget::new(Limits { rate: 100, burst: 100, ..small() }, 0);
    live(&mut budget, 1, 0).unwrap();
    live(&mut budget, 1, 0).unwrap();
    assert_eq!(live(&mut budget, 1, 0), Err(Overflow::Registration));
    live(&mut budget, 2, 0).unwrap();
    live(&mut budget, 2, 0).unwrap();
    assert_eq!(live(&mut budget, 3, 0), Err(Overflow::Total));
    assert_eq!(budget.held(), 4, "every refusal released its slot");
}

#[test]
fn one_registration_cannot_take_the_last_slots_of_the_pool() {
    let limits = Limits { per_registration: 32, total: 32, reserve: 8, pre_auth: 64, rate: 100, burst: 100, ..Limits::default() };
    let mut budget = Budget::new(limits, 0);
    let mut held = 0;
    while live(&mut budget, 1, 0).is_ok() { held += 1; }
    assert_eq!(held, 24, "alone it stops where the reserve begins");
    for _ in 0..8 { live(&mut budget, 2, 0).unwrap(); }
    assert_eq!(live(&mut budget, 3, 0), Err(Overflow::Total));
    // Below the reserve, a registration under its share still gets a slot; one at or above it does not.
    let mut budget = Budget::new(limits, 0);
    for _ in 0..16 { live(&mut budget, 1, 0).unwrap(); }
    for _ in 0..8 { live(&mut budget, 2, 0).unwrap(); }
    assert_eq!(live(&mut budget, 1, 0), Err(Overflow::Fair));
    live(&mut budget, 2, 0).unwrap();
    live(&mut budget, 3, 0).unwrap();
}

#[test]
fn watches_are_bounded_per_registration() {
    let mut budget = Budget::new(Limits { rate: 100, burst: 100, pre_auth: 100, ..Limits::default() }, 0);
    for _ in 0..4 { let conn = live(&mut budget, 1, 0).unwrap(); budget.watch(conn).unwrap(); }
    let fifth = live(&mut budget, 1, 0).unwrap();
    assert_eq!(budget.watch(fifth), Err(Overflow::Watches));
    let other = live(&mut budget, 2, 0).unwrap();
    budget.watch(other).unwrap();
    assert_eq!(budget.watch(other), Err(Overflow::Unknown), "a watch twice is no watch");
}

#[test]
fn unauthenticated_connections_expire_and_authenticated_ones_never_idle_out() {
    let mut budget = Budget::new(Limits { rate: 100, burst: 100, ..Limits::default() }, 0);
    assert_eq!(budget.next_deadline(), None, "nothing to wake for");
    let quiet = budget.accept(0).unwrap();
    let talking = budget.accept(0).unwrap();
    let proved = live(&mut budget, 1, 0).unwrap();
    assert_eq!(budget.next_deadline(), Some(10));
    budget.frame(talking, 6).unwrap();
    assert_eq!(budget.idle(9), Vec::<Conn>::new());
    assert_eq!(budget.idle(10), vec![quiet]);
    assert_eq!(budget.next_deadline(), Some(16));
    budget.claim(talking, &binding(2), 12).unwrap();
    assert_eq!(budget.idle(21), Vec::<Conn>::new(), "a claim restarts the idle budget");
    assert_eq!(budget.idle(22), vec![talking]);
    assert_eq!(budget.idle(u64::MAX), Vec::<Conn>::new());
    assert_eq!(budget.next_deadline(), None);
    budget.frame(proved, 1000).unwrap();
    assert_eq!(budget.held(), 1);
    assert_eq!(budget.frame(quiet, 23), Err(Overflow::Unknown));
}

#[test]
fn steps_out_of_order_are_refusals() {
    let mut budget = Budget::new(Limits::default(), 0);
    let conn = budget.accept(0).unwrap();
    assert_eq!(budget.authenticate(conn, 0), Err(Overflow::Unknown), "no proof before a claim");
    let conn = budget.accept(0).unwrap();
    assert_eq!(budget.watch(conn), Err(Overflow::Unknown));
    assert_eq!(budget.claim(99, &binding(1), 0), Err(Overflow::Unknown));
}

#[test]
fn a_cut_releases_the_registrations_claims_and_streams_only() {
    let mut budget = Budget::new(Limits { rate: 100, burst: 100, ..Limits::default() }, 0);
    let anonymous = budget.accept(0).unwrap();
    let claimed = budget.accept(0).unwrap();
    budget.claim(claimed, &binding(1), 0).unwrap();
    let streaming = live(&mut budget, 1, 0).unwrap();
    let other = live(&mut budget, 2, 0).unwrap();
    assert_eq!(budget.cut(&Cut::Some([binding(1)].into())), vec![claimed, streaming]);
    assert_eq!(budget.cut(&Cut::All), vec![other]);
    assert_eq!(budget.held(), 1);
    assert_eq!(budget.next_deadline(), Some(10), "the anonymous handshake keeps only its idle budget");
    budget.close(anonymous);
    assert_eq!(budget.held(), 0);
}

#[test]
fn frames_never_extend_the_authentication_window() {
    let mut budget = Budget::new(Limits { rate: 100, burst: 100, ..Limits::default() }, 0);
    let conn = budget.accept(0).unwrap();
    // A frame every 9 s keeps the idle budget alive, but not past the window of 60 s from accept.
    for now in (9..60).step_by(9) { budget.frame(conn, now).unwrap(); }
    assert_eq!(budget.next_deadline(), Some(AUTHENTICATE_WITHIN), "the idle budget is clipped to the window");
    assert_eq!(budget.frame(conn, 59), Ok(()), "before the window ends");
    assert_eq!(budget.frame(conn, 60), Err(Overflow::Expired), "at the window's end");
    assert_eq!(budget.held(), 0, "the refusal released the slot");
    assert_eq!(budget.frame(conn, 61), Err(Overflow::Unknown), "after it");
}

#[test]
fn every_step_after_expiry_is_refused_even_before_the_sweep() {
    let mut budget = Budget::new(Limits { rate: 100, burst: 100, ..Limits::default() }, 0);
    let late_frame = budget.accept(0).unwrap();
    assert_eq!(budget.frame(late_frame, 10), Err(Overflow::Expired), "a frame at the idle deadline does not renew it");
    let late_claim = budget.accept(0).unwrap();
    assert_eq!(budget.claim(late_claim, &binding(1), 11), Err(Overflow::Expired));
    let late_proof = budget.accept(0).unwrap();
    budget.claim(late_proof, &binding(1), 5).unwrap();
    assert_eq!(budget.authenticate(late_proof, 15), Err(Overflow::Expired), "a proof after the claim's idle budget");
    let slow = budget.accept(0).unwrap();
    for now in [8, 16, 24, 32, 40, 48, 56] { budget.frame(slow, now).unwrap(); }
    budget.claim(slow, &binding(2), 58).unwrap();
    assert_eq!(budget.authenticate(slow, 60), Err(Overflow::Expired), "a proof after the window, however active");
    assert_eq!(budget.held(), 0);
    assert_eq!(budget.idle(u64::MAX), Vec::<Conn>::new(), "nothing was left for the sweep");
}
