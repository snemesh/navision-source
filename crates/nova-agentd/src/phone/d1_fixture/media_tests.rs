// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! M1 media over actual TLS into the actual Hub, driven by the nova-phone client helper (test plan b2-media-test-plan.md).
use super::*;
use super::client_port::{Keys, Rng, Tls, device};
use crate::phone::serve::media_store::{FILE_MAX, LIFETIME};
use super::tests::Runtime;
use nova_agent::wire::Item;
use nova_phone::app::client::{self, media::{Answer, Media, Sink, Source, Uploaded}};
use nova_phone::app::media::*;
use std::thread;
use tls::{adapter::{self, Channel}, sockets};

/// Actual TLS end to end over one socket pair: media chunks exceed the capturing relay's 128 KiB evidence budget.
fn connect(r: &Runtime, fault: Fault) -> io::Result<Box<dyn client::Connection>> {
    let (config, server) = adapter::configs(); let (a, b) = sockets::pair(); let gateway = r.gateway.clone();
    thread::spawn(move || { let _ = gateway.serve_any(b, server, fault); });
    Ok(Box::new(Tls::open(Channel::client(a, config).map_err(error)?)?))
}
/// Run `f` with a client media helper whose connections inject `fault` for the next `faulty` connections.
fn with<T>(r: &Runtime, faulty: usize, fault: Fault, f: impl FnOnce(&mut Media) -> T) -> T {
    let mut left = faulty; let mut open = || { let fault = if left > 0 { left -= 1; fault } else { Fault::None }; connect(r, fault) };
    let device = device(r.gateway.grant()); let mut rng = Rng;
    f(&mut Media { device: &device, signer: &Keys, fresh: &mut rng, open: &mut open })
}
fn ask(r: &Runtime, intent: MediaIntent) -> client::Done<Answer> { with(r, 0, Fault::None, |m| m.ask(intent)) }
fn media(answer: client::Done<Answer>) -> MediaBody { match answer { Ok(Answer::Media(b)) => b, other => panic!("{other:?}") } }
struct Bytes<'a>(&'a [u8]);
impl Source for Bytes<'_> {
    fn read(&mut self, offset: u64, out: &mut [u8]) -> io::Result<usize> {
        let at = (offset as usize).min(self.0.len()); let n = out.len().min(self.0.len() - at); out[..n].copy_from_slice(&self.0[at..at + n]); Ok(n)
    }
}
struct Collect(Vec<u8>);
impl Sink for Collect { fn write(&mut self, b: &[u8]) -> io::Result<()> { self.0.extend_from_slice(b); Ok(()) } }
fn data(n: usize, seed: u8) -> Vec<u8> { (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect() }
fn manifest(name: &str, bytes: &[u8]) -> Manifest { Manifest { name: name.into(), kind: MediaKind::Image, size: bytes.len() as u64, sha256: digest(bytes) } }
fn target(r: &Runtime, n: usize) -> Target { r.gateway.target(r.sessions[n], r.project_of(n)) }
fn file(r: &Runtime, upload: Id, m: &Manifest) -> std::path::PathBuf { r.dir.join("d1-media").join(keys::hex(&upload)).join(&m.name) }
fn complete(u: client::Done<Uploaded>) -> Id { match u { Ok(Uploaded::Complete { blob }) => blob, other => panic!("{other:?}") } }

#[test]
fn chunked_upload_lost_ack_resume_say_with_dedup_status_and_verified_download() {
    let r = Runtime::new(); let t = target(&r, 0); let bytes = data(700 * 1024, 7); let man = manifest("photo.jpg", &bytes);
    let MediaBody::Limits(limits) = media(ask(&r, MediaIntent::Limits { target: t.clone() })) else { panic!() };
    assert_eq!((limits.max_chunk as usize, limits.max_blob, limits.lifetime), (MAX_CHUNK, FILE_MAX, LIFETIME), "M1: the Hub's limits");
    let message = [9; 16];
    assert!(matches!(media(ask(&r, MediaIntent::Status { target: t.clone(), message })), MediaBody::Status { status: DeliveryStatus::Absent, .. }));
    let upload = upload_id(&keys::binding(), &t, &man).unwrap();
    for _ in 0..2 { // M2: idempotent prepare by manifest identity
        assert_eq!(media(ask(&r, MediaIntent::Prepare { target: t.clone(), manifest: man.clone() })),
            MediaBody::Upload { upload, manifest: man.clone(), offset: 0, state: UploadState::Open });
    }
    let chunk = |offset: usize| MediaIntent::Append { target: t.clone(), upload, offset: offset as u64, chunk: bytes[offset..offset + MAX_CHUNK].to_vec() };
    assert!(matches!(media(ask(&r, chunk(0))), MediaBody::Upload { offset, .. } if offset == MAX_CHUNK as u64), "M3");
    // M5: the owner applied the second chunk durably and its answer was lost.
    assert!(with(&r, 1, Fault::LostAck, |m| m.ask(chunk(MAX_CHUNK))).is_err());
    assert_eq!(std::fs::metadata(file(&r, upload, &man)).unwrap().len(), 2 * MAX_CHUNK as u64, "applied before the lost ACK");
    // M4: a retry at the old offset changes nothing and names the durable offset.
    let before = std::fs::read(file(&r, upload, &man)).unwrap();
    assert_eq!(media(ask(&r, chunk(MAX_CHUNK))), MediaBody::Refused(MediaError::OffsetMismatch { offset: 2 * MAX_CHUNK as u64 }));
    assert_eq!(std::fs::read(file(&r, upload, &man)).unwrap(), before, "conflict leaves the blob unchanged");
    let blob = complete(with(&r, 0, Fault::None, |m| m.upload(&t, &man, &mut Bytes(&bytes), MAX_CHUNK))); // M17 resumes from Prepare
    let files = |n: usize| match media(ask(&r, MediaIntent::Files { target: target(&r, n) })) { MediaBody::Files { files } => files, o => panic!("{o:?}") };
    assert_eq!(files(0), [FileRef { blob, manifest: man.clone() }]);
    // M12: one atomic message through the Hub's own file path.
    let say = |text: &str, blobs: Vec<Id>| with(&r, 0, Fault::None, |m| m.say(t.clone(), message, text.into(), blobs));
    assert_eq!(say("вот фото", vec![blob]).unwrap(), Ok(Outcome::Accepted));
    let copy = r.dir.join(r.sessions[0].to_string()).join("files/photo.jpg");
    assert_eq!(std::fs::read(&copy).unwrap(), bytes, "the Hub's copy in the session's files folder");
    let admitted = || crate::journal::read(&r.dir.join(format!("{}.jsonl", r.sessions[0]))).iter().filter(|e| matches!(&e.item,
        Item::User { delivery: Some(d), attachments, .. } if d.client_msg_id == keys::hex(&message) && attachments.len() == 1)).count();
    assert_eq!(admitted(), 1);
    // Admitted is not yet heard: the session's first message starts its agent, and the words reach it when the start does.
    assert!(r.heard(|s| s.contains("вот фото")).contains("photo.jpg"), "the agent got comment and file");
    // M13: same id is the same message; a changed comment or blob list under it is a conflict.
    assert_eq!(say("вот фото", vec![blob]).unwrap(), Ok(Outcome::Accepted)); assert_eq!(admitted(), 1);
    assert_eq!(say("другое", vec![blob]).unwrap(), Ok(Outcome::Conflict)); assert_eq!(admitted(), 1);
    assert!(matches!(media(ask(&r, MediaIntent::Status { target: t.clone(), message })), MediaBody::Status { status: DeliveryStatus::Accepted, .. }));
    assert!(!file(&r, upload, &man).exists(), "staged bytes released after delivery");
    // M15: verified download of the delivered copy, in bounded ranges; out of range refused.
    let mut sink = Collect(vec![]);
    assert_eq!(with(&r, 0, Fault::None, |m| m.download(&t, &files(0)[0], &mut sink, 100 * 1024)).unwrap(), Ok(()));
    assert_eq!(sink.0, bytes);
    assert!(matches!(media(ask(&r, MediaIntent::Download { target: t.clone(), blob, offset: man.size + 1, length: 1 })),
        MediaBody::Refused(MediaError::OffsetMismatch { .. })));
    assert!(matches!(media(ask(&r, MediaIntent::Prepare { target: t, manifest: man })), MediaBody::Upload { state: UploadState::Complete { .. }, .. }),
        "the same file again is already complete: no second upload");
}

#[test]
fn wrong_offset_hash_mismatch_cancel_expiry_and_oversize() {
    let r = Runtime::new(); let t = target(&r, 0); let bytes = data(1000, 1);
    let mut bad = manifest("a.bin", &bytes); bad.sha256 = digest(b"other");
    let upload = upload_id(&keys::binding(), &t, &bad).unwrap();
    media(ask(&r, MediaIntent::Prepare { target: t.clone(), manifest: bad.clone() }));
    assert_eq!(media(ask(&r, MediaIntent::Append { target: t.clone(), upload, offset: 5, chunk: vec![1] })),
        MediaBody::Refused(MediaError::OffsetMismatch { offset: 0 }), "M4");
    assert_eq!(media(ask(&r, MediaIntent::Finish { target: t.clone(), upload })), MediaBody::Refused(MediaError::OffsetMismatch { offset: 0 }));
    assert_eq!(with(&r, 0, Fault::None, |m| m.upload(&t, &bad, &mut Bytes(&bytes), 300)).unwrap(), Uploaded::Refused(MediaError::HashMismatch), "M7");
    assert!(matches!(media(ask(&r, MediaIntent::Prepare { target: t.clone(), manifest: bad.clone() })), MediaBody::Upload { offset: 0, .. }));
    assert!(matches!(media(ask(&r, MediaIntent::Cancel { target: t.clone(), upload })), MediaBody::Upload { state: UploadState::Cancelled, .. }), "M8");
    assert_eq!(media(ask(&r, MediaIntent::Append { target: t.clone(), upload, offset: 0, chunk: vec![1] })), MediaBody::Refused(MediaError::Cancelled));
    assert!(!file(&r, upload, &bad).exists());
    let good = manifest("b.bin", &bytes); let second = upload_id(&keys::binding(), &t, &good).unwrap();
    media(ask(&r, MediaIntent::Prepare { target: t.clone(), manifest: good.clone() }));
    r.gateway.age(LIFETIME + 1).unwrap();
    assert_eq!(media(ask(&r, MediaIntent::Append { target: t.clone(), upload: second, offset: 0, chunk: vec![1] })), MediaBody::Refused(MediaError::Expired));
    assert!(matches!(media(ask(&r, MediaIntent::Prepare { target: t.clone(), manifest: good })), MediaBody::Upload { state: UploadState::Expired, .. }),
        "an expired upload never silently restarts");
    let mut huge = manifest("big.mov", b"x"); huge.size = FILE_MAX + 1;
    assert_eq!(media(ask(&r, MediaIntent::Prepare { target: t, manifest: huge })), MediaBody::Refused(MediaError::TooLarge), "M9");
}

#[test]
fn restart_keeps_the_durable_offset_and_cuts_an_unacknowledged_tail() {
    let r = Runtime::new(); let t = target(&r, 0); let bytes = data(3000, 3); let man = manifest("c.bin", &bytes);
    let upload = upload_id(&keys::binding(), &t, &man).unwrap();
    media(ask(&r, MediaIntent::Prepare { target: t.clone(), manifest: man.clone() }));
    media(ask(&r, MediaIntent::Append { target: t.clone(), upload, offset: 0, chunk: bytes[..1000].to_vec() }));
    // Bytes written past the answered offset (a crash between data and snapshot) are not acknowledged.
    let mut tail = std::fs::OpenOptions::new().append(true).open(file(&r, upload, &man)).unwrap();
    std::io::Write::write_all(&mut tail, &[0xEE; 500]).unwrap(); drop(tail);
    let r = r.restart(); let t = target(&r, 0);
    assert!(matches!(media(ask(&r, MediaIntent::Prepare { target: t.clone(), manifest: man.clone() })), MediaBody::Upload { offset: 1000, .. }), "M6");
    assert_eq!(std::fs::metadata(file(&r, upload, &man)).unwrap().len(), 1000);
    complete(with(&r, 0, Fault::None, |m| m.upload(&t, &man, &mut Bytes(&bytes), 700)));
}

#[test]
fn foreign_target_other_session_capability_publish_and_revoke_cutoff() {
    let r = Runtime::new(); let t = target(&r, 0); let bytes = data(500, 5); let man = manifest("d.txt", &bytes);
    let foreign = r.gateway.target(r.sessions[4], "signed-project-X");
    assert!(matches!(ask(&r, MediaIntent::Prepare { target: foreign, manifest: man.clone() }), Err(client::Error::Transport { .. })), "M10");
    let blob = complete(with(&r, 0, Fault::None, |m| m.upload(&t, &man, &mut Bytes(&bytes), 4096)));
    let other = target(&r, 3);
    assert_eq!(with(&r, 0, Fault::None, |m| m.ask(MediaIntent::SayWith { target: other.clone(), message: [3; 16], text: String::new(), blobs: vec![blob] }))
        .unwrap(), Answer::Media(MediaBody::Refused(MediaError::NotFound)), "a capability is scoped to its target");
    assert_eq!(media(ask(&r, MediaIntent::Download { target: other.clone(), blob, offset: 0, length: 10 })), MediaBody::Refused(MediaError::NotFound));
    // Owner → phone: an agent's file offered to session 3 only.
    let published = r.dir.join("agent-report.txt"); std::fs::write(&published, b"report").unwrap();
    let report = Manifest { name: "agent-report.txt".into(), kind: MediaKind::File, size: 6, sha256: digest(b"report") };
    r.gateway.media.publish(super::media::scope(&keys::binding(), &other), [77; 32], published, &report).unwrap();
    let mut sink = Collect(vec![]);
    assert_eq!(with(&r, 0, Fault::None, |m| m.download(&other, &FileRef { blob: [77; 32], manifest: report }, &mut sink, 4)).unwrap(), Ok(()));
    assert_eq!(sink.0, b"report");
    r.gateway.advance_grant().unwrap();
    let (stale, mut rng, mut open) = (device(1), Rng, || connect(&r, Fault::None));
    assert!(matches!(Media { device: &stale, signer: &Keys, fresh: &mut rng, open: &mut open }.ask(MediaIntent::Files { target: t.clone() }),
        Err(client::Error::Transport { .. })), "M11: old grant refused");
    r.gateway.revoke().unwrap();
    for intent in [MediaIntent::Limits { target: t.clone() }, MediaIntent::Download { target: t.clone(), blob, offset: 0, length: 10 }] {
        assert!(matches!(ask(&r, intent), Err(client::Error::Transport { .. })), "M11: revoked");
    }
}

#[test]
fn uncertain_say_with_reads_unknown_and_retries_never_admit_twice() {
    let r = Runtime::new(); let t = target(&r, 1); let bytes = data(64, 9); let man = manifest("e.png", &bytes);
    let blob = complete(with(&r, 0, Fault::None, |m| m.upload(&t, &man, &mut Bytes(&bytes), 64)));
    let message = [4; 16];
    let said = with(&r, 1, Fault::AfterIntent, |m| m.say(t.clone(), message, "x".into(), vec![blob]));
    assert_eq!(said.unwrap(), Ok(Outcome::Uncertain));
    assert!(matches!(media(ask(&r, MediaIntent::Status { target: t.clone(), message })), MediaBody::Status { status: DeliveryStatus::Unknown, .. }), "M14");
    assert_eq!(with(&r, 0, Fault::None, |m| m.say(t.clone(), message, "x".into(), vec![blob])).unwrap(), Ok(Outcome::Uncertain),
        "an uncertain reservation is never replayed automatically");
    assert!(!r.dir.join(r.sessions[1].to_string()).join("files/e.png").exists(), "no copy left behind");
}
