// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Real Hub Attach/JoinProject with queued journal replay and actual socket release denial.
use crate::{actor::{self, Msg}, hub::world::World, journal::tests::scratch, phone::{authority::Authority, Device}, server::Client};
use nova_agent::{projects::{MemoryStore, Project}, wire::{Message, Request}, Event};
use std::{io::Read, os::unix::net::UnixStream, sync::{Arc, mpsc}, time::Duration};

fn project(w: &mut World, name: &str) -> String {
    let folder = w.dir.join(name); std::fs::create_dir_all(&folder).unwrap();
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(Project {
        name: name.into(), folders: vec![folder.to_string_lossy().into()], ..Project::default()
    }) }) else { panic!() }; project.id
}
#[test]
fn staged_watch_join_project_denies_old_release_and_preserves_other_registration() {
    let mut w = World::new(scratch()); w.hub.set_projects(Box::new(MemoryStore::default()));
    let a = project(&mut w, "A"); let b = project(&mut w, "B");
    let session = w.create(); w.ask(Request::JoinProject { id: session, project: a.clone() });
    w.ask(Request::say(session, "staged fixture journal")); w.agent(Event::TurnFinished { ok: true, error: None });
    let authority = Arc::new(Authority::default());
    let (socket, mut peer) = UnixStream::pair().unwrap(); let (tx, queued) = mpsc::sync_channel(64);
    let mut client = Client::new(901, tx, Some(Arc::new(socket.try_clone().unwrap())));
    let permit = authority.register(Device { device_id: "old-scope".into(), capability: "public".into(), projects: vec![a.clone()],
        allow_say: false, revoked: false }, client.id, Arc::new(socket)).unwrap();
    client.phone = Some(permit.clone()); client.snapshots = true;
    let (other_socket, mut other_peer) = UnixStream::pair().unwrap();
    let other = authority.register(Device { device_id: "unaffected".into(), capability: "public".into(), projects: vec![b.clone()],
        allow_say: false, revoked: false }, 902, Arc::new(other_socket)).unwrap();
    let make_reader = |id, project: &str| {
        let (s, p) = UnixStream::pair().unwrap(); let (tx, _rx) = mpsc::sync_channel(64);
        let c = Client::new(id, tx, Some(Arc::new(s.try_clone().unwrap())));
        let permit = authority.register(Device { device_id: format!("reader-{id}"), capability: "public".into(),
            projects: vec![project.into()], allow_say: false, revoked: false }, id, Arc::new(s)).unwrap();
        (c, permit, p)
    };
    let (list_client, list, mut list_peer) = make_reader(903, &a);
    let (reply, staged_list) = mpsc::channel();
    actor::dispatch(&mut w.hub, Msg::PhoneList { permit: list.clone(), client: list_client, project: a.clone(),
        request: Request::List, reply }, w.now);
    let staged_list = serde_json::to_vec(&staged_list.recv().unwrap().unwrap()).unwrap();
    let (_overview_client, overview, mut overview_peer) = make_reader(904, &a);
    let (reply, staged_overview) = mpsc::channel();
    actor::dispatch(&mut w.hub, Msg::PhoneOverview { permit: overview.clone(), reply }, w.now);
    let staged_overview = serde_json::to_vec(&staged_overview.recv().unwrap()).unwrap();
    let (unaffected_client, unaffected, mut unaffected_peer) = make_reader(905, &b);
    let (reply, ready_list) = mpsc::channel();
    actor::dispatch(&mut w.hub, Msg::PhoneList { permit: unaffected.clone(), client: unaffected_client, project: b.clone(),
        request: Request::List, reply }, w.now);
    assert!(ready_list.recv().unwrap().is_ok());
    let (reply, ack) = mpsc::channel();
    actor::dispatch(&mut w.hub, Msg::Phone { permit: permit.clone(), client: client.clone(), project: a.clone(),
        req: Request::Attach { id: session, after: 0 }, reply }, w.now);
    assert!(matches!(ack.recv().unwrap(), Message::Attached { .. }));
    let staged = queued.try_recv().expect("actual replay frame staged outside release gate");
    assert!(staged.contains("staged fixture journal"));
    assert_eq!(w.ask(Request::JoinProject { id: session, project: b.clone() }), Message::Ok);
    assert!(list.write(&staged_list).is_err()); assert!(overview.write(&staged_overview).is_err());
    for peer in [&mut list_peer, &mut overview_peer] {
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap(); let mut bytes = vec![];
        peer.read_to_end(&mut bytes).unwrap(); assert!(bytes.is_empty());
    }
    unaffected.write(b"ok").unwrap(); let mut ok = [0; 2]; unaffected_peer.read_exact(&mut ok).unwrap(); assert_eq!(&ok, b"ok");
    assert!(!permit.allows(Some(&a))); assert!(permit.write(staged.as_bytes()).is_err());
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap(); let mut bytes = vec![];
    peer.read_to_end(&mut bytes).unwrap(); assert!(bytes.is_empty(), "staged old-scope frame never reached kernel");
    assert!(!w.hub.sessions[&session].subscribers.iter().any(|c| c.id == client.id));
    let (reply, denied) = mpsc::channel();
    actor::dispatch(&mut w.hub, Msg::Phone { permit, client, project: a,
        req: Request::Attach { id: session, after: 0 }, reply }, w.now);
    assert!(matches!(denied.recv().unwrap(), Message::Error { .. }));
    other.write(b"unaffected").unwrap(); let mut bytes = [0; 10]; other_peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"unaffected");
}
