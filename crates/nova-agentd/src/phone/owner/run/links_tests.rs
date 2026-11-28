// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File links v1 through the relay and TLS into the production owner and the real Hub (docs/phone/b2-media-links.md):
//! the agent names a file of its folder in its words, the phone learns that span is a link, opens it and downloads the
//! copy taken at `Open`, verified. A span the agent never wrote opens nothing.
use super::harness::Stand;
use crate::phone::d1_fixture::{Keys, Rng};
use crate::phone::owner::admission::Profile;
use nova_phone::app::{client::{self, media::{Links, Media, Sink}}, media::{FileLink, MediaError, MediaKind}};
use std::{io::{self, Write}, sync::mpsc};

struct Collect(Vec<u8>);
impl Sink for Collect { fn write(&mut self, b: &[u8]) -> io::Result<()> { self.0.extend_from_slice(b); Ok(()) } }

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn the_phone_opens_the_file_the_agent_named_and_downloads_it_as_it_was() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let (device, target, session) = (s.device(), s.target(0), s.r.sessions[0]);
    let mut open = || s.open().map(|t| Box::new(t) as Box<dyn client::Connection>);
    let mut m = Media { device: &device, signer: &Keys, fresh: &mut Rng, open: &mut open };

    // The agent's folder, as the Hub keeps it, holds the file its words name relative to it.
    let (tx, rx) = mpsc::channel();
    s.r.gateway.on_hub(move |hub| { let _ = tx.send(hub.phone_folders(session)); Ok(()) }).unwrap();
    let (cwd, _) = rx.recv().unwrap().expect("a session of the Runtime");
    let folder = format!("nova-phone-links-stand-{}", std::process::id());
    let doc = std::path::Path::new(&cwd).join(&folder).join("SPEC-OLD.md");
    std::fs::create_dir_all(doc.parent().unwrap()).unwrap();
    let body = "# Описание проекта\n".repeat(100).into_bytes();
    std::fs::write(&doc, &body).unwrap();
    let words = format!("Описание проекта готово: `{folder}/SPEC-OLD.md`, 1933 строки.");
    let item: nova_agent::wire::Item = serde_json::from_value(serde_json::json!({"type": "agent", "event": {"type": "text",
        "data": {"id": "m", "delta": words}}})).unwrap();
    let line = serde_json::to_string(&nova_agent::wire::Entry { seq: 3147, at: 0, item }).unwrap();
    writeln!(std::fs::OpenOptions::new().create(true).append(true).open(s.r.dir.join(format!("{session}.jsonl"))).unwrap(), "{line}").unwrap();

    let link = FileLink { entry: 3147, text: format!("{folder}/SPEC-OLD.md") };
    assert_eq!(m.links(&target).unwrap(), Links::List(vec![link.clone()]), "exactly the code span, at its entry");
    let file = m.open(&target, &link).unwrap().expect("opened");
    assert_eq!((file.manifest.name.as_str(), file.manifest.kind, file.manifest.size), ("SPEC-OLD.md", MediaKind::File, body.len() as u64));
    std::fs::write(&doc, b"rewritten after Open").unwrap();
    let mut sink = Collect(vec![]);
    assert_eq!(m.download(&target, &file, &mut sink, 1024).unwrap(), Ok(()), "verified by size and SHA-256");
    assert_eq!(sink.0, body, "the file as it was at Open");

    let made_up = FileLink { entry: 3147, text: format!("{folder}/other.md") };
    assert_eq!(m.open(&target, &made_up).unwrap(), Err(MediaError::NotFound), "a span the agent never wrote");
    assert_eq!(m.open(&s.target(1), &link).unwrap(), Err(MediaError::NotFound), "another conversation's entry");
    let _ = std::fs::remove_dir_all(doc.parent().unwrap());
}
