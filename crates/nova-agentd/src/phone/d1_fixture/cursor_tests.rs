// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Signed Tasks continuation over actual TLS/Hub: bounded owner captures, authenticated cursors, resync refusals.
use super::*;
use super::cursor::{Stale, MAX_SNAPSHOTS, SNAPSHOT_TTL};
use super::gateway::Fault;
use super::tests::Runtime;
use crate::{actor::Msg, server::Client};
use nova_agent::wire::{Message, Request};
use std::sync::mpsc;

fn tasks(r: &Runtime, project: &str, limit: u16, cursor: Option<Vec<u8>>) -> std::io::Result<ResultBody> {
    let (answer, _) = r.exchange(Intent::Tasks { project: project.into(), page: Page { limit, cursor } }, Fault::None);
    let Payload::Result { body, .. } = answer?.document.payload else { panic!("not a Result") };
    Ok(body)
}
fn page(body: ResultBody) -> (Vec<u64>, Option<Vec<u8>>) {
    let ResultBody::Tasks { tasks, page, .. } = body else { panic!("expected Tasks, got {body:?}") };
    assert_eq!(page.complete, page.next.is_none()); (tasks.iter().map(|t| t.id).collect(), page.next)
}
fn stale(r: &Runtime, body: ResultBody, why: Stale) {
    assert_eq!(body, ResultBody::Error(nova_phone::ErrorCode::Unavailable)); assert_eq!(r.gateway.state.lock().unwrap().stale, Some(why));
}
fn first(r: &Runtime) -> Vec<u8> { let (ids, next) = page(tasks(r, &r.project, 1, None).unwrap()); assert_eq!(ids.len(), 1); next.unwrap() }

#[test]
fn signed_cursor_walks_one_bounded_capture_to_completion() {
    let r = Runtime::new(); let mut expected = vec![r.sessions[0], r.sessions[2], r.sessions[3]]; expected.sort();
    let (mut ids, mut next) = page(tasks(&r, &r.project, 1, None).unwrap());
    while let Some(token) = next { let (more, after) = page(tasks(&r, &r.project, 1, Some(token)).unwrap()); ids.extend(more); next = after; }
    assert_eq!(ids, expected);
    let (all, next) = page(tasks(&r, &r.project, 128, None).unwrap()); assert_eq!((all, next), (expected, None));
}

#[test]
fn tampered_transplanted_or_reselected_cursor_is_refused_before_any_page() {
    let r = Runtime::new(); let token = first(&r);
    let mut tampered = token.clone(); let n = tampered.len() - 10; tampered[n] ^= 1;
    assert!(tasks(&r, &r.project, 1, Some(tampered)).is_err());
    assert!(tasks(&r, "signed-project-B", 1, Some(token.clone())).is_err(), "cursor scope is signed");
    assert!(tasks(&r, &r.project, 2, Some(token.clone())).is_err(), "limit is part of the signed selection");
    page(tasks(&r, &r.project, 1, Some(token)).unwrap());
}

#[test]
fn revision_expiry_eviction_and_membership_move_answer_signed_resync() {
    // A grant revision purges captures in the same actor turn; the old cursor finds nothing to resume.
    let r = Runtime::new(); let token = first(&r); r.gateway.advance_grant().unwrap();
    assert_eq!(r.gateway.state.lock().unwrap().snapshots.len(), 0);
    stale(&r, tasks(&r, &r.project, 1, Some(token)).unwrap(), Stale::Lost);

    let token = first(&r); r.gateway.age(SNAPSHOT_TTL + 1).unwrap();
    stale(&r, tasks(&r, &r.project, 1, Some(token)).unwrap(), Stale::Expired);

    let oldest = first(&r); for _ in 0..MAX_SNAPSHOTS { first(&r); }
    assert_eq!(r.gateway.state.lock().unwrap().snapshots.len(), MAX_SNAPSHOTS);
    stale(&r, tasks(&r, &r.project, 1, Some(oldest)).unwrap(), Stale::Lost);

    // The captured second item leaves the project after capture: it is not released from the old snapshot.
    let token = first(&r); let mut sorted = [r.sessions[0], r.sessions[2], r.sessions[3]]; sorted.sort();
    let (tx, _events) = mpsc::sync_channel(16); let (reply, rx) = mpsc::channel();
    r.gateway.hub.send(Msg::Request { client: Client::new(9_000_001, tx, None),
        req: Request::JoinProject { id: sorted[1], project: "signed-project-B".into() }, reply }).unwrap();
    assert!(matches!(rx.recv().unwrap(), Message::Ok));
    stale(&r, tasks(&r, &r.project, 1, Some(token)).unwrap(), Stale::Moved);
    let (ids, _) = page(tasks(&r, &r.project, 128, None).unwrap()); assert!(!ids.contains(&sorted[1]));
}

#[test]
fn revoked_device_cannot_continue_a_cursor() {
    let r = Runtime::new(); let token = first(&r); r.gateway.revoke().unwrap();
    assert!(tasks(&r, &r.project, 1, Some(token)).is_err());
}
