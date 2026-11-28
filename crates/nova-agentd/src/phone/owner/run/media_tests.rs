// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Media through the relay and TLS into the production owner and the real Hub: a chunked upload resumed from the
//! owner's durable offset, one message with the file through the Hub's own file path (deduplicated by its id), its
//! status, and a verified download of the delivered copy.
use super::harness::Stand;
use crate::phone::d1_fixture::{Keys, Rng};
use crate::phone::owner::admission::Profile;
use nova_phone::app::{client::{self, media::{Media, Sink, Source, Uploaded}}, digest,
    media::{DeliveryStatus, Manifest, MediaBody, MediaIntent, MediaKind, MAX_CHUNK}, Outcome};
use std::io;

struct Bytes<'a>(&'a [u8]);
impl Source for Bytes<'_> {
    fn read(&mut self, offset: u64, out: &mut [u8]) -> io::Result<usize> {
        let at = (offset as usize).min(self.0.len());
        let n = out.len().min(self.0.len() - at);
        out[..n].copy_from_slice(&self.0[at..at + n]);
        Ok(n)
    }
}
struct Collect(Vec<u8>);
impl Sink for Collect { fn write(&mut self, b: &[u8]) -> io::Result<()> { self.0.extend_from_slice(b); Ok(()) } }

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_photo_goes_up_in_chunks_out_as_one_message_and_back_verified() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let (device, target) = (s.device(), s.target(0));
    let bytes: Vec<u8> = (0..(MAX_CHUNK + 1000)).map(|i| (i as u8).wrapping_mul(31)).collect();
    let man = Manifest { name: "photo.jpg".into(), kind: MediaKind::Image, size: bytes.len() as u64, sha256: digest(&bytes) };
    let mut open = || s.open().map(|t| Box::new(t) as Box<dyn client::Connection>);
    let mut m = Media { device: &device, signer: &Keys, fresh: &mut Rng, open: &mut open };
    let Ok(Uploaded::Complete { blob }) = m.upload(&target, &man, &mut Bytes(&bytes), MAX_CHUNK) else { panic!("upload") };
    let message = [5; 16];
    assert_eq!(m.say(target.clone(), message, "вот фото".into(), vec![blob]).unwrap(), Ok(Outcome::Accepted));
    assert_eq!(m.say(target.clone(), message, "вот фото".into(), vec![blob]).unwrap(), Ok(Outcome::Accepted), "same id, same message");
    assert_eq!(m.say(target.clone(), message, "другое".into(), vec![blob]).unwrap(), Ok(Outcome::Conflict));
    let copy = s.r.dir.join(s.r.sessions[0].to_string()).join("files/photo.jpg");
    assert_eq!(std::fs::read(&copy).unwrap(), bytes, "the Hub's own copy in the session's files folder");
    let Ok(client::media::Answer::Media(MediaBody::Status { status, .. })) = m.ask(MediaIntent::Status { target: target.clone(), message }) else {
        panic!("status")
    };
    assert_eq!(status, DeliveryStatus::Accepted);
    let Ok(client::media::Answer::Media(MediaBody::Files { files })) = m.ask(MediaIntent::Files { target: target.clone() }) else { panic!("files") };
    assert_eq!(files.len(), 1, "the delivered photo is offered once, not again as the message's attachment");
    let mut sink = Collect(vec![]);
    assert_eq!(m.download(&target, &files[0], &mut sink, 100 * 1024).unwrap(), Ok(()));
    assert_eq!(sink.0, bytes);
    // Computer → phone: a picture a tool gave back in this session (Event::Shots beside the journal) is offered too.
    let session = s.r.sessions[0];
    let shot = s.r.dir.join(session.to_string()).join("shots/screen.png");
    std::fs::create_dir_all(shot.parent().unwrap()).unwrap();
    let png: Vec<u8> = b"\x89PNG\r\n\x1a\n".iter().copied().chain((0..5000u32).map(|i| i as u8)).collect();
    std::fs::write(&shot, &png).unwrap();
    let shots = vec![nova_agent::shot::Shot { path: shot.display().to_string(), media_type: "image/png".into(), ..Default::default() }];
    let item = nova_agent::wire::Item::Agent { event: nova_agent::Event::Shots { id: "t".into(), shots } };
    let line = serde_json::to_string(&nova_agent::wire::Entry { seq: 1_000_000, at: 0, item }).unwrap();
    use std::io::Write;
    writeln!(std::fs::OpenOptions::new().append(true).open(s.r.dir.join(format!("{session}.jsonl"))).unwrap(), "{line}").unwrap();
    let Ok(client::media::Answer::Media(MediaBody::Files { files })) = m.ask(MediaIntent::Files { target: target.clone() }) else { panic!("files") };
    let offered = files.iter().find(|f| f.manifest.name == "screen.png").expect("the shot is offered");
    assert!(matches!(offered.manifest.kind, MediaKind::Image));
    let mut sink = Collect(vec![]);
    assert_eq!(m.download(&target, offered, &mut sink, 100 * 1024).unwrap(), Ok(()), "verified by size and SHA-256");
    assert_eq!(sink.0, png);
    assert_eq!(files.len(), 2);
}
