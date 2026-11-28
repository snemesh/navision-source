// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Placement v1 through the relay and TLS into the production owner and the real Hub (docs/phone/b2-media-placement.md):
//! the phone's own photo and a tool's screenshot each come back at the journal entry that `Entries` carries, the
//! photo with the phone's message id (its caption is that entry's text, said once), and both draw a verified preview.
use super::{harness::Stand, tests::{page, walk}};
use crate::phone::d1_fixture::{Keys, Rng};
use crate::phone::owner::admission::Profile;
use nova_phone::app::{client::{self, media::{Media, Placed, Source, Uploaded}, Items, Walk}, digest,
    media::{Manifest, MediaKind, MAX_CHUNK}, Intent, Outcome};
use nova_phone::Content;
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

/// A real picture: `w`×`h` opaque pixels as a PNG.
fn png(w: u32, h: u32) -> Vec<u8> {
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 256) as u8, (i / 7 % 256) as u8, 90, 255]).collect();
    nova_image::encode_png(w, h, &rgba).unwrap()
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn the_phones_photo_and_a_tools_shot_stand_at_their_entries_with_previews() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let (device, target) = (s.device(), s.target(0));
    let mut open = || s.open().map(|t| Box::new(t) as Box<dyn client::Connection>);
    let mut m = Media { device: &device, signer: &Keys, fresh: &mut Rng, open: &mut open };
    // Phone → computer: one photo with its caption, one message.
    let photo = png(1600, 1200);
    let man = Manifest { name: "IMG_0001.png".into(), kind: MediaKind::Image, size: photo.len() as u64, sha256: digest(&photo) };
    let Ok(Uploaded::Complete { blob }) = m.upload(&target, &man, &mut Bytes(&photo), MAX_CHUNK) else { panic!("upload") };
    let message = [5; 16];
    assert_eq!(m.say(target.clone(), message, "вот фото".into(), vec![blob]).unwrap(), Ok(Outcome::Accepted));
    // Computer → phone: a picture a tool gave back (Event::Shots beside the journal).
    let session = s.r.sessions[0];
    let shot = s.r.dir.join(session.to_string()).join("shots/screen.png");
    std::fs::create_dir_all(shot.parent().unwrap()).unwrap();
    std::fs::write(&shot, png(900, 300)).unwrap();
    let shots = vec![nova_agent::shot::Shot { path: shot.display().to_string(), media_type: "image/png".into(), ..Default::default() }];
    let item = nova_agent::wire::Item::Agent { event: nova_agent::Event::Shots { id: "t".into(), shots } };
    let line = serde_json::to_string(&nova_agent::wire::Entry { seq: 1_000_000, at: 0, item }).unwrap();
    use std::io::Write;
    writeln!(std::fs::OpenOptions::new().append(true).open(s.r.dir.join(format!("{session}.jsonl"))).unwrap(), "{line}").unwrap();

    let Ok(Placed::Files(placed)) = m.placed(&target) else { panic!("placed") };
    assert_eq!(placed.len(), 2, "{placed:?}");
    let (shot_at, photo_at) = (&placed[0], &placed[1]);
    assert_eq!((shot_at.entry, shot_at.file.manifest.name.as_str(), shot_at.message), (1_000_000, "screen.png", None));
    assert_eq!((photo_at.file.blob, photo_at.message), (blob, Some(message)), "the capability Finish gave, and the phone's own id");

    // The entry is the one `Entries` serves: the user's message with the caption as its text — shown once, in the card.
    let Ok(Walk::Complete(Items::Entries { entries, .. })) = walk(&s, &device, Intent::Entries { target: target.clone(), after: 0, page: page(64) })
    else { panic!("entries") };
    let at = entries.iter().find(|e| e.seq == photo_at.entry).expect("the placed entry is served");
    assert_eq!(at.content, Content::User { text: "вот фото".into() }, "Entries unchanged: the old projection, the same seq");

    // Previews: fitted, hashed, decodable; a document has none.
    let p = m.preview(&target, photo_at.file.blob, 256).unwrap().unwrap().unwrap();
    assert_eq!((p.width, p.height), (256, 192));
    let p = m.preview(&target, shot_at.file.blob, 128).unwrap().unwrap().unwrap();
    assert_eq!((p.width, p.height), (128, 43));
    assert!(p.png.len() < photo.len() / 10, "a preview, not the picture");
}
