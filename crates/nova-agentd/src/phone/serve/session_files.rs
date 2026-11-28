// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files of a session's messages offered to the phone (computer → phone, b2-staging-handoff.md item 2): the Hub's own
//! copies of what was attached to user messages (`Item::User.attachments`) and the pictures tools gave back
//! (`Event::Shots`), read from the session's journal. Only files inside the session's own folder beside the journal
//! are offered — never a path an agent merely named in its text: that is file links v1's own policy (`serve::links`). No
//! contract change: they appear in the existing `Files` answer as capabilities of the phone's scope and download
//! through `Download`.
use super::media_store::{MediaStore, FILE_MAX};
use nova_agent::{follow::Delivery, wire::{Entry, Item}, Event};
use nova_phone::app::{media::{FileRef, Manifest, MediaError, MediaKind, MAX_NAME}, Id};
use sha2::{Digest, Sha256};
use std::{fs::File, io::{self, BufReader, Read}, os::unix::fs::MetadataExt, path::{Path, PathBuf}};

/// The newest files of a session offered at most: the `Files` answer lists at most 128 capabilities, and the phone's
/// own uploads share that list. What people attached takes these places first; the tools' shots fill the rest.
pub(crate) const MAX_OFFERED: usize = 64;

/// A file the journal names, with the entry that names it (placement v1): its `seq` and, for a user message, the
/// delivery identity of the door that sent it (`Brought.delivery`: a phone's message id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named { pub path: PathBuf, pub entry: u64, pub delivery: Option<Delivery> }

/// The attachments and shots the journal of `session` in `journals` names, newest first, deduplicated (the newest
/// entry naming a file wins), bounded by `MAX_OFFERED`, each a regular non-empty file of at most `FILE_MAX` inside
/// `journals/<session>/`. Attachments of user messages are kept first and shots fill the places left: a Dispatcher's
/// 148 shots once took all 64, and the pictures the person sent from the phone, unplaced, stood at the end of its
/// feed (2026-11-22).
pub(crate) fn named(journals: &Path, session: u64) -> io::Result<Vec<Named>> {
    let root = match journals.join(session.to_string()).canonicalize() { Ok(r) => r, Err(_) => return Ok(Vec::new()) };
    let mut paths = Vec::new();
    each_entry(journals, session, |entry| {
        let seq = entry.seq;
        match entry.item {
            Item::User { attachments, delivery, .. } => {
                let delivery = delivery.map(|d| *d);
                paths.extend(attachments.into_iter().map(|p| (p, seq, delivery.clone(), false)));
            }
            Item::Agent { event: Event::Shots { shots, .. } } => paths.extend(shots.into_iter().map(|s| (s.path, seq, None, true))),
            _ => {}
        }
    })?;
    let mut kept: Vec<Named> = Vec::new();
    for shots in [false, true] {
        for (path, entry, delivery, _) in paths.iter().rev().filter(|p| p.3 == shots) {
            if kept.len() == MAX_OFFERED { break; }
            let Ok(real) = Path::new(path).canonicalize() else { continue };
            let fits = real.starts_with(&root) && real.metadata().is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= FILE_MAX);
            if fits && !kept.iter().any(|n| n.path == real) { kept.push(Named { path: real, entry: *entry, delivery: delivery.clone() }); }
        }
    }
    // Newest entry first again; within an entry the order it named its files in, reversed (a stable sort keeps it).
    kept.sort_by_key(|n| std::cmp::Reverse(n.entry));
    Ok(kept)
}

/// Every entry of the journal of `session` in `journals`, oldest first; none without a journal. A torn last line (the
/// Hub is writing) or another envelope is skipped, as every reader of the journal does.
pub(crate) fn each_entry(journals: &Path, session: u64, mut each: impl FnMut(Entry)) -> io::Result<()> {
    let file = match File::open(journals.join(format!("{session}.jsonl"))) {
        Ok(f) => f, Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()), Err(e) => return Err(e),
    };
    // The journal's own reader of lines: a line a crash tore inside a letter (bytes that are no UTF-8) is one line
    // skipped, not the end of every later read of the session's files.
    for line in nova_child::read::lines(BufReader::new(file), nova_agent::wire::MAX_LINE) {
        let nova_child::read::Line::Text(line) = line else { continue };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        let value = value.get("held").unwrap_or(&value);
        if let Ok(entry) = serde_json::from_value::<Entry>(value.clone()) { each(entry); }
    }
    Ok(())
}

/// The kind a phone shows a file as, by its extension.
pub(crate) fn kind(path: &Path) -> MediaKind {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "heic") => MediaKind::Image,
        Some("mp4" | "mov" | "webm" | "mkv") => MediaKind::Video,
        Some("m4a" | "mp3" | "wav" | "ogg" | "opus" | "flac") => MediaKind::Audio,
        _ => MediaKind::File,
    }
}

/// The file's name as one valid component (the contract's rule): a hidden or over-long name is replaced, never a path.
pub(crate) fn name(path: &Path) -> String {
    let n = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let ok = !n.is_empty() && n.len() <= MAX_NAME && !n.starts_with('.') && !n.chars().any(|c| c == '\\' || c.is_control());
    if ok { n.to_string() } else { format!("file.{}", path.extension().and_then(|e| e.to_str()).filter(|e| e.len() < 16).unwrap_or("bin")) }
}

fn sha256(path: &Path) -> io::Result<Id> {
    let (mut file, mut hash, mut buf) = (File::open(path)?, Sha256::new(), vec![0; 1 << 16]);
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { return Ok(hash.finalize().into()); }
        hash.update(&buf[..n]);
    }
}

/// The offer's capability: this scope, this file as it is now (path, size, modification time).
fn blob(scope: &Id, path: &Path, meta: &std::fs::Metadata) -> Id {
    nova_phone::app::digest(&[b"NAVISION-CONNECT-MEDIA-OFFER\0".as_slice(), scope, path.as_os_str().as_encoded_bytes(), b"\0",
        &meta.len().to_be_bytes(), &meta.mtime().to_be_bytes(), &meta.mtime_nsec().to_be_bytes()].concat())
}

/// Offers `session`'s files to `scope` in `store`: each new one hashed once and published; one the scope already holds
/// (an upload delivered there, an earlier offer) is left as is. Runs on the connection's thread, never the Hub's.
pub(crate) fn offer(store: &MediaStore, scope: Id, journals: &Path, session: u64) -> io::Result<Vec<Named>> {
    let named = named(journals, session)?;
    for Named { path, .. } in &named {
        let path = path.as_path();
        if store.serves(scope, path) { continue; }
        let meta = path.metadata()?;
        let manifest = Manifest { name: name(path), kind: kind(path), size: meta.len(), sha256: sha256(path)? };
        store.publish(scope, blob(&scope, path, &meta), path.to_path_buf(), &manifest)?;
    }
    Ok(named)
}

/// The `Files` answer for `session` in `scope`: its files offered ([`offer`]), then listed with what the computer
/// offers now first — the answer is bounded, and the scope's capabilities only grow. Files that could not be offered
/// (the journal did not read) are said in the log, and the scope's other capabilities are listed still.
pub(crate) fn listed(store: &MediaStore, scope: Id, journals: &Path, session: u64) -> Result<Vec<FileRef>, MediaError> {
    let offered = offer(store, scope, journals, session).unwrap_or_else(|e| {
        tracing::warn!(session, %e, "phone: the session's files are not offered");
        Vec::new()
    });
    store.files_after(scope, offered.iter().filter_map(|n| store.serving(scope, &n.path)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::shot::Shot;

    /// A long session: three times as many shots as one answer offers, asked about as they come. Every file the
    /// computer offers now is in the `Files` answer, whatever the random ids of the older capabilities.
    #[test]
    fn the_newest_offered_files_are_listed_in_a_long_session() {
        use std::io::Write;
        let d = dir("listed");
        let store = MediaStore::open(d.join("media"), true).unwrap();
        let scope = [7; 32];
        let mut journal = File::create(d.join("7.jsonl")).unwrap();
        for n in 0..3 * MAX_OFFERED {
            let s = d.join(format!("7/shots/{n}.png"));
            std::fs::write(&s, format!("png {n}")).unwrap();
            let shot = Shot { path: s.display().to_string(), ..Shot::default() };
            writeln!(journal, "{}", line(10 + n as u64, Item::Agent { event: Event::Shots { id: format!("t{n}"), shots: vec![shot] } })).unwrap();
            if (n + 1) % MAX_OFFERED == 0 {
                listed(&store, scope, &d, 7).unwrap();
            }
        }
        let files = listed(&store, scope, &d, 7).unwrap();
        let newest = named(&d, 7).unwrap();
        let missing = newest.iter().filter(|n| !store.serving(scope, &n.path).is_some_and(|f| files.contains(&f))).count();
        assert_eq!((newest.len(), missing, files.len()), (MAX_OFFERED, 0, 128), "the newest are there, older ones fill the rest");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-phone-session-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("7").join("files")).unwrap();
        std::fs::create_dir_all(d.join("7").join("shots")).unwrap();
        d
    }
    fn line(seq: u64, item: Item) -> String { serde_json::to_string(&Entry { seq, at: 0, item }).unwrap() }
    fn user(attachments: Vec<String>) -> Item {
        serde_json::from_value(serde_json::json!({"type": "user", "text": "x", "attachments": attachments})).unwrap()
    }

    #[test]
    fn attachments_and_shots_inside_the_session_folder_are_offered_newest_first_and_nothing_else() {
        let d = dir("named");
        let (a, s) = (d.join("7/files/plan.pdf"), d.join("7/shots/1.png"));
        std::fs::write(&a, b"pdf").unwrap();
        std::fs::write(&s, b"png").unwrap();
        let outside = d.join("secret.txt");
        std::fs::write(&outside, b"no").unwrap();
        let shots = Item::Agent { event: Event::Shots { id: "t".into(), shots: vec![Shot { path: s.display().to_string(), ..Shot::default() }] } };
        let journal = [line(1, user(vec![a.display().to_string(), outside.display().to_string()])), line(2, shots), "{\"torn".into()].join("\n");
        std::fs::write(d.join("7.jsonl"), journal).unwrap();
        let got: Vec<_> = named(&d, 7).unwrap().into_iter().map(|n| (n.path, n.entry)).collect();
        assert_eq!(got, vec![(s.canonicalize().unwrap(), 2), (a.canonicalize().unwrap(), 1)],
            "newest first, each with the entry naming it; a path outside the session's folder never");
        assert!(named(&d, 8).unwrap().is_empty(), "no journal: nothing");
        // A line a crash cut inside a letter stays in the journal: the entries after it are still read.
        let mut torn: Vec<u8> = br#"{"seq":1,"at":0,"item":{"type":"user","text":""#.to_vec();
        torn.extend([0xD0, 0xBF, 0xD1, b'\n']);
        torn.extend(line(2, user(vec![a.display().to_string()])).as_bytes());
        std::fs::write(d.join("7.jsonl"), torn).unwrap();
        assert_eq!(named(&d, 7).unwrap().len(), 1, "one torn line hides nothing after it");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_people_attached_keeps_its_place_however_many_shots_come_after() {
        let d = dir("crowd");
        let a = d.join("7/files/фото.jpg");
        std::fs::write(&a, b"jpeg").unwrap();
        let mut journal = vec![line(3, user(vec![a.display().to_string()]))];
        for n in 0..MAX_OFFERED + 10 {
            let s = d.join(format!("7/shots/{n}.png"));
            std::fs::write(&s, b"png").unwrap();
            let shot = Shot { path: s.display().to_string(), ..Shot::default() };
            journal.push(line(10 + n as u64, Item::Agent { event: Event::Shots { id: format!("t{n}"), shots: vec![shot] } }));
        }
        std::fs::write(d.join("7.jsonl"), journal.join("\n")).unwrap();
        let got = named(&d, 7).unwrap();
        assert_eq!(got.len(), MAX_OFFERED, "still bounded");
        let last = got.last().unwrap();
        assert_eq!((last.path.clone(), last.entry), (a.canonicalize().unwrap(), 3), "the attachment stays, at its own entry");
        assert!(got.windows(2).all(|w| w[0].entry > w[1].entry), "newest entry first");
        assert_eq!(got[0].entry, 10 + MAX_OFFERED as u64 + 9, "the shots that fill the rest are the newest");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_kinds_and_hashes_follow_the_contract() {
        assert_eq!(name(Path::new("/a/.hidden.png")), "file.png");
        assert_eq!(name(Path::new("/a/снимок 1.png")), "снимок 1.png");
        assert!(matches!(kind(Path::new("x.JPG")), MediaKind::Image));
        assert!(matches!(kind(Path::new("x.pdf")), MediaKind::File));
        let d = dir("hash");
        let f = d.join("7/files/a.txt");
        std::fs::write(&f, b"abc").unwrap();
        assert_eq!(sha256(&f).unwrap(), <[u8; 32]>::from(Sha256::digest(b"abc")));
        let _ = std::fs::remove_dir_all(&d);
    }
}
