// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Task actions end to end through the relay and TLS into the production owner and the real Hub: rename, snooze, stop,
//! archive and restore of a task of the target's project, each applied once and stored before it is accepted; an
//! archive of work answers who works and goes once asked again with the work; another project's task, a session that
//! is no task and a device without the right to write are refused; an archive takes that right alone, as one click on
//! the desktop.
use super::{harness::{registration, Stand, GRANTED}, tests::{call, page, walk}, End};
use crate::phone::{d1_fixture::{keys, Keys, Rng}, owner::{admission::{Profile, Refusal}, feed::Change, ports::Registration}};
use nova_phone::app::{client::{self, Acted, Action, Device, Items, Walk}, ArchivedTask, Intent, Outcome, Payload, ResultBody, Target, TaskRow,
    WorkReason};

fn act(s: &Stand, device: &Device, target: &Target, action: Action, message: [u8; 16]) -> client::Done<Acted> {
    client::act(device, &Keys, &mut Rng, &mut s.open().unwrap(), target, action, message)
}
fn accepted(s: &Stand, target: &Target, action: Action, message: [u8; 16]) {
    assert_eq!(act(s, &s.device(), target, action.clone(), message).unwrap(), Acted::Receipt(Outcome::Accepted), "{action:?}");
    assert_eq!(s.ended(), End::Answered("task"));
}
fn stored(s: &Stand, session: u64) -> crate::journal::Meta {
    serde_json::from_slice(&std::fs::read(s.r.dir.join(format!("{session}.json"))).unwrap()).unwrap()
}
fn archived(s: &Stand, project: &str) -> Vec<ArchivedTask> {
    let answer = call(s, &s.device(), &Intent::Archived { project: project.into() }).unwrap();
    assert_eq!(s.ended(), End::Answered("archived"));
    let Payload::Result { body: ResultBody::Archived { tasks, .. }, .. } = answer.document.payload else { panic!("the archive") };
    tasks
}
fn rows(s: &Stand, project: &str) -> Vec<TaskRow> {
    let Ok(Walk::Complete(Items::TaskRows(rows))) = walk(s, &s.device(), Intent::TaskList { project: project.into(), page: page(1) }) else {
        panic!("the task list")
    };
    // One row a page: each page is its own connection, proof and signed cursor of the same capture.
    for _ in 0..rows.len().max(1) { assert_eq!(s.ended(), End::Answered("read")); }
    rows
}
/// Unix ms `hours` from now.
fn ahead(hours: u64) -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64 + hours * 3_600_000
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_projects_task_is_renamed_snoozed_stopped_archived_and_restored_from_the_phone_once_each() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let t = s.target(3);
    accepted(&s, &t, Action::Rename { title: "Из телефона".into() }, [0x61; 16]);
    assert_eq!(stored(&s, t.session).info.title, "Из телефона", "accepted once the store holds it");
    accepted(&s, &t, Action::Rename { title: "Второе имя".into() }, [0x62; 16]);
    accepted(&s, &t, Action::Rename { title: "Из телефона".into() }, [0x61; 16]);
    assert_eq!(stored(&s, t.session).info.title, "Второе имя", "a repeat answers from the ledger and renames nothing again");
    // The task list says until when it is put off; one page a connection, as any paged read.
    let until = ahead(3);
    accepted(&s, &t, Action::Snooze { until: Some(until) }, [0x63; 16]);
    let listed = rows(&s, GRANTED[0]);
    assert!(listed.iter().any(|r| r.task.session == t.session && r.snoozed == Some(until)), "{listed:?}");
    assert!(listed.iter().filter(|r| r.task.session != t.session).all(|r| r.snoozed.is_none()));
    accepted(&s, &t, Action::Snooze { until: None }, [0x64; 16]);
    assert!(rows(&s, GRANTED[0]).iter().all(|r| r.snoozed.is_none()), "back in the lists");
    accepted(&s, &t, Action::Stop, [0x65; 16]);
    // Nothing works under it: archived at once, and its repeat is answered though the task is gone.
    accepted(&s, &t, Action::Archive { with_work: false }, [0x66; 16]);
    assert!(stored(&s, t.session).closed);
    accepted(&s, &t, Action::Archive { with_work: false }, [0x66; 16]);
    let shelf = archived(&s, GRANTED[0]);
    let back = shelf.iter().find(|a| a.target.session == t.session).expect("in its project's archive").target.clone();
    assert_eq!((back.incarnation, &back.project), (t.incarnation, &t.project), "named as Targets named it");
    assert!(archived(&s, GRANTED[1]).iter().all(|a| a.target.session != t.session), "not in another project's archive");
    accepted(&s, &back, Action::Restore, [0x67; 16]);
    assert!(!stored(&s, t.session).closed);
    accepted(&s, &back, Action::Restore, [0x67; 16]);
    assert!(rows(&s, GRANTED[0]).iter().any(|r| r.task.session == t.session), "open again in its project");
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn an_archive_of_work_asks_who_works_and_goes_when_sent_again_with_the_work() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    // Session 2 waits for the Runtime's question: work an archive does not cut short unasked.
    let t = s.target(2);
    let asked = act(&s, &s.device(), &t, Action::Archive { with_work: false }, [0x71; 16]).unwrap();
    let Acted::AtWork { going, working } = asked else { panic!("asked first: {asked:?}") };
    assert_eq!((going, working.iter().map(|w| (w.session, w.why)).collect::<Vec<_>>()), (1, vec![(t.session, WorkReason::Waits)]));
    assert_eq!(s.ended(), End::Answered("task"));
    assert!(!stored(&s, t.session).closed, "nothing was archived");
    // The person said «with the work»: the same message id, nothing was reserved for it.
    accepted(&s, &t, Action::Archive { with_work: true }, [0x71; 16]);
    assert!(stored(&s, t.session).closed);
    accepted(&s, &t, Action::Archive { with_work: true }, [0x71; 16]);
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn another_projects_task_a_session_that_is_no_task_and_a_device_without_the_right_are_refused() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let rename = || Action::Rename { title: "чужое".into() };
    // A task of a project the device is not granted: refused before any challenge.
    let sent = act(&s, &s.device(), &s.target(4), rename(), [0x81; 16]);
    assert!(matches!(sent, Err(client::Error::Transport { after_proof: false, .. })), "{sent:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    // Project B's task named as project A's: the release guard refuses after the proof; an archive is refused too.
    let elsewhere = s.target_of(s.r.sessions[1], GRANTED[0]);
    for action in [rename(), Action::Archive { with_work: true }] {
        let sent = act(&s, &s.device(), &elsewhere, action, [0x82; 16]);
        assert!(matches!(sent, Err(client::Error::Transport { after_proof: true, .. })), "{sent:?}");
        assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    }
    assert!(!stored(&s, s.r.sessions[1]).closed && stored(&s, s.r.sessions[1]).info.title != "чужое", "nothing done to it");
    // Project A's dispatcher is no task: a signed refusal.
    let d = s.target_of(s.r.dispatcher(GRANTED[0]).unwrap(), GRANTED[0]);
    for action in [rename(), Action::Archive { with_work: true }, Action::Stop] {
        assert_eq!(act(&s, &s.device(), &d, action, [0x83; 16]).unwrap(), Acted::Owner(nova_phone::ErrorCode::Forbidden));
        s.ended();
    }
    // Project B's archived task brought back into project A: refused, it stays in B's archive.
    let b = s.target(1);
    accepted(&s, &b, Action::Archive { with_work: true }, [0x84; 16]);
    let shelf = archived(&s, GRANTED[1]);
    let named = Target { project: GRANTED[0].into(), ..shelf.iter().find(|a| a.target.session == b.session).unwrap().target.clone() };
    assert_eq!(act(&s, &s.device(), &named, Action::Restore, [0x85; 16]).unwrap(), Acted::Owner(nova_phone::ErrorCode::Forbidden));
    s.ended();
    assert!(stored(&s, b.session).closed);
    // A device that may only read: every action refused before its challenge, the reads served.
    s.update(Change::Live(Registration { grant: 2, say: false, decide: false, ..registration(2) }));
    let reader = keys::pinned(2);
    let t = s.target(3);
    for action in [rename(), Action::Snooze { until: None }, Action::Stop, Action::Restore, Action::Archive { with_work: true }] {
        let sent = act(&s, &reader, &t, action.clone(), [0x86; 16]);
        assert!(matches!(sent, Err(client::Error::Transport { after_proof: false, .. })), "{action:?}: {sent:?}");
        assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    }
    assert!(!stored(&s, t.session).closed);
    // Writing without the right or the key of decisions: a rename goes, and an archive too.
    s.update(Change::Live(Registration { grant: 3, say: true, decide: false, decision: None, ..registration(3) }));
    let writer = keys::pinned(3);
    assert_eq!(act(&s, &writer, &t, rename(), [0x87; 16]).unwrap(), Acted::Receipt(Outcome::Accepted));
    s.ended();
    assert_eq!(act(&s, &writer, &t, Action::Archive { with_work: true }, [0x88; 16]).unwrap(), Acted::Receipt(Outcome::Accepted));
    assert_eq!(s.ended(), End::Answered("task"));
    assert!(stored(&s, t.session).closed);
}
