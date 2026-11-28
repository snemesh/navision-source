// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Actual syscall boundaries and actual Hub actor ordering with synthetic registration.
use super::*;
use std::{io::Read, sync::mpsc, time::Duration};
use crate::{actor::{self, Msg}, hub::world::World, journal::tests::scratch};
use nova_agent::wire::{Message, Request};

fn device(name: &str) -> Device {
    Device { device_id: name.into(), capability: "public-fixture".into(), projects: vec!["fixture".into()], revoked: false, allow_say: true }
}
fn registered(authority: &Arc<Authority>, id: u64) -> (Permit, UnixStream, UnixStream) {
    let (a, b) = UnixStream::pair().unwrap();
    let permit = authority.register(device(&format!("device-{id}")), id, Arc::new(a.try_clone().unwrap())).unwrap();
    (permit, a, b)
}
fn revoke(w: &mut World, authority: &Arc<Authority>, device: &str) {
    let (reply, rx) = mpsc::channel();
    actor::dispatch(&mut w.hub, Msg::PhoneRevoke { authority: authority.clone(), device: device.into(), reply }, w.now);
    assert_eq!(rx.recv().unwrap(), Ok(()));
}
#[test]
fn actual_idle_socket_cutoff_preserves_previously_released_bytes_and_other_device() {
    let authority = Arc::new(Authority::default());
    let (permit, socket, mut peer) = registered(&authority, 1);
    let (other, _other_socket, mut other_peer) = registered(&authority, 2);
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap(); // Test hang watchdog only.
    permit.write(b"already released").unwrap();
    let mut w = World::new(scratch());
    revoke(&mut w, &authority, "device-1");
    assert!(!permit.allows(None));
    assert!(permit.write(b"post-ACK secret").is_err());
    let mut bytes = vec![]; peer.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"already released", "ACK cannot retract kernel-buffered bytes");
    other.write(b"ok").unwrap();
    let mut bytes = [0; 2]; other_peer.read_exact(&mut bytes).unwrap(); assert_eq!(&bytes, b"ok");
    assert!(authority.register(device("device-1"), 3, Arc::new(socket)).is_err());
}
#[test]
fn saturated_actual_socket_writer_is_cancelled_without_waiting_for_peer() {
    use std::os::fd::AsRawFd;
    let authority = Arc::new(Authority::default());
    let (permit, socket, mut peer) = registered(&authority, 1);
    // Fill the actual kernel send buffer before starting the writer; no sleeps or assumed buffer sizes.
    let block = [42u8; 4096]; let mut released = 0;
    loop {
        // SAFETY: valid socket and borrowed initialized buffer.
        let n = unsafe { libc::send(socket.as_raw_fd(), block.as_ptr().cast(), block.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
        if n < 0 { assert_eq!(io::Error::last_os_error().kind(), io::ErrorKind::WouldBlock); break; }
        released += n as usize;
    }
    let (blocked, observed) = mpsc::channel();
    *authority.1.lock().unwrap() = Some(blocked);
    let writer_permit = permit.clone();
    let (done, rx) = mpsc::channel();
    let thread = std::thread::spawn(move || { done.send(writer_permit.write(b"never released").is_err()).unwrap(); });
    observed.recv_timeout(Duration::from_secs(5)).expect("writer hit actual EAGAIN");
    let mut w = World::new(scratch()); revoke(&mut w, &authority, "device-1");
    assert!(rx.recv_timeout(Duration::from_secs(5)).expect("shutdown must wake blocked writer"));
    thread.join().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut bytes = vec![]; peer.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes.len(), released); assert!(bytes.iter().all(|b| *b == 42));
}
#[test]
fn actual_actor_rejects_staged_phone_request_after_revoke() {
    let authority = Arc::new(Authority::default()); let (permit, _socket, _peer) = registered(&authority, 1);
    let mut w = World::new(scratch()); let session = w.create();
    let (reply, rx) = mpsc::channel();
    let mut client = w.client.clone(); client.id = 1;
    let staged = Msg::Phone { permit, client, project: "fixture".into(), req: Request::say(session, "must not run"), reply };
    revoke(&mut w, &authority, "device-1"); actor::dispatch(&mut w.hub, staged, w.now);
    assert!(matches!(rx.recv().unwrap(), Message::Error { .. }));
    assert!(w.fakes.lock().unwrap().said.is_empty());
}

#[test]
fn queued_frame_and_concurrent_release_revoke_cannot_write_after_ack() {
    for _ in 0..32 {
        let authority = Arc::new(Authority::default());
        let (permit, _socket, mut peer) = registered(&authority, 1);
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let ready = barrier.clone(); let writer = permit.clone();
        let thread = std::thread::spawn(move || {
            // This is a frame staged outside the gate, exactly like serialization/queued replay.
            let frame = vec![7; 1024 * 1024]; ready.wait(); writer.write(&frame)
        });
        barrier.wait();
        let mut w = World::new(scratch()); revoke(&mut w, &authority, "device-1");
        assert!(permit.write(b"post-cutoff-marker").is_err());
        let _ = thread.join().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut bytes = vec![]; peer.read_to_end(&mut bytes).unwrap();
        assert!(bytes.iter().all(|byte| *byte == 7));
        assert!(bytes.len() < 1024 * 1024, "nonreading peer cannot receive the whole staged frame");
    }
}

#[test]
fn durable_reduction_cuts_blocked_socket_and_preserves_other_registration() {
    let root = scratch(); std::fs::create_dir_all(&root).unwrap();
    let store = Arc::new(crate::phone::store::Store::open(root.join("authority"), true, None).unwrap());
    let authority = Arc::new(Authority::with_store(store).unwrap());
    let (permit, socket, mut peer) = registered(&authority, 1);
    let (other, _other_socket, mut other_peer) = registered(&authority, 2);
    let block = [42u8; 4096]; let mut released = 0;
    loop {
        // SAFETY: borrowed initialized block and live kernel socket, nonblocking call only.
        let count = unsafe { libc::send(socket.as_raw_fd(), block.as_ptr().cast(), block.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
        if count < 0 { assert_eq!(io::Error::last_os_error().kind(), io::ErrorKind::WouldBlock); break; }
        released += count as usize;
    }
    let (blocked, observed) = mpsc::channel(); *authority.1.lock().unwrap() = Some(blocked);
    let writer = permit.clone(); let thread = std::thread::spawn(move || writer.write(b"must not release after reduction"));
    observed.recv_timeout(Duration::from_secs(5)).unwrap();
    let narrowed = authority.persist_reduce("device-1", vec![], false).unwrap(); // Actual fsync, off Hub/release gate.
    let mut w = World::new(scratch()); let (reply, ack) = mpsc::channel();
    actor::dispatch(&mut w.hub, Msg::PhoneReduce { authority: authority.clone(), device: narrowed, reply }, w.now);
    assert_eq!(ack.recv().unwrap(), Ok(())); assert!(thread.join().unwrap().is_err());
    assert!(permit.write(b"late").is_err());
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap(); let mut bytes = vec![];
    peer.read_to_end(&mut bytes).unwrap(); assert_eq!(bytes, vec![42; released]);
    let (a, _b) = UnixStream::pair().unwrap();
    let new = authority.register(device("device-1"), 3, Arc::new(a)).unwrap();
    assert!(!new.say_allowed()); assert!(!new.allows(Some("fixture")));
    other.write(b"ok").unwrap(); let mut bytes = [0; 2]; other_peer.read_exact(&mut bytes).unwrap(); assert_eq!(&bytes, b"ok");
}
