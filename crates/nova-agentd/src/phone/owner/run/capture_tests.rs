// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Capture v1 through the relay and TLS into the production owner (docs/phone/b2-media-capture.md): the phone asks
//! what can be taken a picture of, takes the window the stand's desktop offers and gets that picture back whole, as
//! a capability of the conversation it asked from. Nothing is said to anyone.
use super::harness::Stand;
use crate::phone::d1_fixture::{Keys, Rng};
use crate::phone::owner::admission::Profile;
use crate::phone::serve::capture::Stage;
use nova_phone::app::{client::{self, media::{Media, Sink, Sources}}, media::{MediaError, MediaKind, SourceKind}};
use std::io;

struct Collect(Vec<u8>);
impl Sink for Collect { fn write(&mut self, b: &[u8]) -> io::Result<()> { self.0.extend_from_slice(b); Ok(()) } }

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn the_phone_lists_the_sources_takes_a_window_and_downloads_its_picture() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let (device, target) = (s.device(), s.target(0));
    let mut open = || s.open().map(|t| Box::new(t) as Box<dyn client::Connection>);
    let mut m = Media { device: &device, signer: &Keys, fresh: &mut Rng, open: &mut open };

    // The stand's desktop: the screen and one window, the active one; no agent's desk.
    let Ok(Sources::List(sources)) = m.sources(&target) else { panic!("sources") };
    let kinds: Vec<_> = sources.iter().map(|s| (s.kind, s.id)).collect();
    assert_eq!(kinds, [(SourceKind::Screen, 0), (SourceKind::Window, 5)]);
    let window = &sources[1];
    assert_eq!((window.title.as_str(), window.app.as_str(), window.active), ("cargo test", "nova-term", true));

    // The picture is a file of this conversation: named, hashed, downloaded whole.
    let file = m.capture(&target, SourceKind::Window, 5).unwrap().expect("captured");
    assert!(matches!(file.manifest.kind, MediaKind::Image));
    assert!(file.manifest.name.starts_with("window-") && file.manifest.name.ends_with(".png"), "{}", file.manifest.name);
    let mut sink = Collect(vec![]);
    assert_eq!(m.download(&target, &file, &mut sink, 100 * 1024).unwrap(), Ok(()), "verified by size and SHA-256");
    assert_eq!(sink.0, Stage::shown(), "the window's picture, opaque");

    // A second picture is another capability; the first one stays readable.
    let screen = m.capture(&target, SourceKind::Screen, 0).unwrap().expect("captured");
    assert_ne!(screen.blob, file.blob);
    let mut sink = Collect(vec![]);
    assert_eq!(m.download(&target, &file, &mut sink, 100 * 1024).unwrap(), Ok(()));

    // Another conversation of the same device cannot read it: the capability belongs to the target asked.
    let other = s.target(1);
    let mut sink = Collect(vec![]);
    assert_eq!(m.download(&other, &file, &mut sink, 100 * 1024).unwrap(), Err(MediaError::NotFound));
}
