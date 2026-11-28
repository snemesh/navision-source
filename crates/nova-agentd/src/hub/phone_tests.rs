// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Regression: identical local text cannot stand in for a phone delivery.
use crate::phone::{admitted, Receipt};
use crate::{hub::world::World, journal::tests::scratch};
use nova_agent::{follow::Delivery, wire::{Item, Message, Request}, Event};

fn receipt(session: u64) -> Receipt {
    Receipt {
        device: "synthetic-phone".into(), project: "test-project".into(), session,
        client_msg_id: "unique-phone-message".into(), text: "identical text".into(),
        after_seq: 0, after_queue: 0, accepted: false, bound: false,
    }
}

#[test]
fn interleaved_local_text_does_not_ack_a_refused_phone_say() {
    let mut w = World::new(scratch());
    let id = w.create();
    let receipt = receipt(id); // Phone intent predates the interleaved local Say.
    assert_eq!(w.ask(Request::say(id, &receipt.text)), Message::Ok);
    w.hub.store.sync();
    let mut phone = w.client.clone();
    phone.delivery = Some(receipt.identity());
    w.fakes.lock().unwrap().stuck = true;
    assert!(matches!(w.ask_as(&phone, Request::say(id, &receipt.text)), Message::Error { .. }));
    w.hub.store.sync();
    let path = w.hub.store.journal_path(id);
    let meta = w.dir.join(format!("{id}.json"));
    assert!(!admitted(&path, &meta, &receipt).unwrap(), "same text from the local client cannot prove phone admission");
}

#[test]
fn interleaved_local_text_does_not_ack_a_phone_entry_held_by_the_disk_writer() {
    let mut w = World::new(scratch());
    let id = w.create();
    let receipt = receipt(id);
    assert_eq!(w.ask(Request::say(id, &receipt.text)), Message::Ok);
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.hub.store.sync();
    let path = w.hub.store.journal_path(id);
    let saved = w.dir.join("local-journal.saved");
    std::fs::rename(&path, &saved).unwrap();
    // A directory refuses journal appends even when the tests run as root.
    std::fs::create_dir(&path).unwrap();
    let mut phone = w.client.clone();
    phone.delivery = Some(receipt.identity());
    assert_eq!(w.ask_as(&phone, Request::say(id, &receipt.text)), Message::Ok);
    w.hub.store.sync(); // The owner's retry memory holds the phone entry.
    assert!(w.hub.sessions[&id].journal.seen().iter().any(|e| {
        matches!(&e.item, Item::User { delivery: Some(d), .. } if **d == receipt.identity())
    }));
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&saved, &path).unwrap(); // Only the interleaved local text is durable.
    let meta = w.dir.join(format!("{id}.json"));
    assert!(!admitted(&path, &meta, &receipt).unwrap(), "owed phone entry is not durable admission");
    w.hub.store.sync(); // Recovery writes the exact phone identity, without another Say.
    assert!(admitted(&path, &meta, &receipt).unwrap());
    let different_device = Receipt { device: "another-device".into(), ..receipt.clone() };
    assert!(!admitted(&path, &meta, &different_device).unwrap());
}

#[test]
fn a_queue_with_identical_other_identity_does_not_prove_phone_admission() {
    let mut w = World::new(scratch());
    let id = w.create();
    let receipt = receipt(id);
    assert_eq!(w.ask(Request::say(id, "busy turn")), Message::Ok);
    let mut other = w.client.clone();
    other.delivery = Some(Delivery { device_id: "other-device".into(), client_msg_id: receipt.client_msg_id.clone() });
    let queued = || Request::Say { id, text: receipt.text.clone(), attachments: vec![],
        follow: nova_agent::follow::Follow::Queue, aside: None, reaction: None, heard: false };
    assert_eq!(w.ask_as(&other, queued()), Message::Ok);
    w.hub.store.sync();
    let path = w.hub.store.journal_path(id);
    let meta = w.dir.join(format!("{id}.json"));
    assert!(!admitted(&path, &meta, &receipt).unwrap());
    let mut phone = w.client.clone();
    phone.delivery = Some(receipt.identity());
    assert_eq!(w.ask_as(&phone, queued()), Message::Ok);
    w.hub.store.sync();
    assert!(admitted(&path, &meta, &receipt).unwrap());
    w = w.restart();
    assert!(admitted(&path, &meta, &receipt).unwrap(), "queue identity survives restart");
    w.ask(Request::ResumeQueue { id });
    w.hub.store.sync();
    // The first (other device's) queued item moves to the journal with its identity.
    assert!(crate::journal::read(&path).iter().any(|e| {
        matches!(&e.item, Item::User { delivery: Some(d), .. } if d.device_id == "other-device")
    }));
}

#[test]
fn owner_revoke_removes_real_deferred_attach_and_rejects_late_say() {
    for disconnect_first in [false, true] {
        use crate::{actor::{self, Msg}, phone::{authority::Authority, Device}};
        use nova_agent::projects::{MemoryStore, Project};
        use std::{os::unix::net::UnixStream, sync::{Arc, mpsc}};
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let Message::Project { project } = w.ask(Request::SaveProject {
            project: Box::new(Project { name: "Synthetic owner".into(), folders: vec![w.dir.to_string_lossy().into()], ..Project::default() }),
        }) else { panic!() };
        let session = w.create();
        w.ask(Request::JoinProject { id: session, project: project.id.clone() });
        let authority = Arc::new(Authority::default());
        let (socket, _peer) = UnixStream::pair().unwrap();
        let (tx, _events) = mpsc::sync_channel(64);
        let mut client = crate::server::Client::new(9001, tx, Some(Arc::new(socket.try_clone().unwrap())));
        let permit = authority.register(Device { device_id: "test".into(), capability: "public".into(),
            projects: vec![project.id.clone()], revoked: false, allow_say: true }, client.id, Arc::new(socket)).unwrap();
        client.phone = Some(permit.clone());
        let (reply, admitted) = mpsc::channel();
        actor::dispatch(&mut w.hub, Msg::Phone { permit: permit.clone(), client: client.clone(), project: project.id.clone(),
            req: Request::say(session, "seed journal"), reply }, w.now);
        w.later(std::time::Duration::ZERO);
        assert_eq!(admitted.recv().unwrap(), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said.iter().filter(|s| *s == "seed journal").count(), 1);
        w.agent(Event::TurnFinished { ok: true, error: None });
        // Force the real Attach loading path to wait, not a manually fabricated waiting record.
        let slot = w.hub.sessions.get_mut(&session).unwrap();
        slot.journal.unload(); slot.loading = Some(4242);
        let (reply, pending) = mpsc::channel();
        actor::dispatch(&mut w.hub, Msg::Phone { permit: permit.clone(), client: client.clone(), project: project.id.clone(),
            req: Request::Attach { id: session, after: 0 }, reply }, w.now);
        assert_eq!(w.hub.sessions[&session].waiting.len(), 1);
        if disconnect_first {
            actor::dispatch(&mut w.hub, Msg::PhoneGone { authority: authority.clone(), client: client.id }, w.now);
            assert!(!permit.allows(None));
            assert!(w.hub.sessions[&session].waiting.is_empty());
        }
        if !disconnect_first {
            authority.inject_shutdown_failure();
            let (reply, failed) = mpsc::channel();
            actor::dispatch(&mut w.hub, Msg::PhoneRevoke { authority: authority.clone(), device: "test".into(), reply }, w.now);
            assert!(failed.recv().unwrap().is_err());
            assert_eq!(w.hub.sessions[&session].waiting.len(), 1, "failed ACK keeps cleanup identities for retry");
            assert!(!permit.allows(None));
        }
        let (reply, ack) = mpsc::channel();
        actor::dispatch(&mut w.hub, Msg::PhoneRevoke { authority, device: "test".into(), reply }, w.now);
        assert_eq!(ack.recv().unwrap(), Ok(()));
        assert!(w.hub.sessions[&session].waiting.is_empty());
        assert!(pending.recv().is_err());
        w.hub.on_loaded(session, 4242, vec![]);
        assert!(!w.hub.sessions[&session].subscribers.iter().any(|c| c.id == client.id));
        let (reply, answer) = mpsc::channel();
        actor::dispatch(&mut w.hub, Msg::Phone { permit, client, project: project.id,
            req: Request::say(session, "must not run"), reply }, w.now);
        assert!(matches!(answer.recv().unwrap(), Message::Error { .. }));
        assert!(!w.fakes.lock().unwrap().said.iter().any(|s| s == "must not run"));
        assert_eq!(w.fakes.lock().unwrap().said.iter().filter(|s| *s == "seed journal").count(), 1,
            "ACK does not cancel or repeat already admitted Say");
    }
}
