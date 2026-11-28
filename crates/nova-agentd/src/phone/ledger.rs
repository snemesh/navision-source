// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Idempotency receipts in the session journal, ordered by its own disk writer.
use super::Door;
use crate::{actor::Msg, server::Client};
use nova_agent::{follow::Delivery, wire::Request};
use nova_phone::ErrorCode;
use serde::{Deserialize, Serialize};
use std::{fs::File, io::{BufRead, BufReader}, path::{Path, PathBuf}, sync::mpsc};

/// Compatible extension of journal lines: older readers skip a non-entry,
/// just as they skip the journal's existing {held: entry} envelope.
#[derive(Serialize, Deserialize)]
struct Line { phone_delivery: Receipt }

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Receipt {
    pub(crate) device: String,
    pub(crate) project: String,
    pub(crate) session: u64,
    pub(crate) client_msg_id: String,
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) after_seq: u64,
    #[serde(default)]
    pub(crate) after_queue: u64,
    #[serde(default)]
    pub(crate) accepted: bool,
    /// Older receipts proved only text equality and cannot authorize a replay ack.
    #[serde(default)]
    pub(crate) bound: bool,
}

impl Receipt {
    pub(crate) fn identity(&self) -> Delivery {
        Delivery { device_id: self.device.clone(), client_msg_id: self.client_msg_id.clone() }
    }
}

fn previous(path: &Path, wanted: &Receipt) -> Result<Option<Receipt>, ErrorCode> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ErrorCode::Unavailable),
    };
    let mut found = None;
    // Stream the journal: no arbitrary dedup window can expire an old key.
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|_| ErrorCode::Unavailable)?;
        if let Ok(line) = serde_json::from_str::<Line>(&line) {
            let r = line.phone_delivery;
            if r.device == wanted.device && r.session == wanted.session && r.client_msg_id == wanted.client_msg_id { found = Some(r); }
        }
    }
    Ok(found)
}

/// Acceptance is acknowledged only if the owner's queue or journal actually
/// contains this exact server-assigned delivery identity. Text/seq/queue position
/// cannot prove it. A disk write held in the writer's retry memory
/// cannot be mistaken for durability, even when old metadata exists.
pub(crate) fn admitted(journal: &Path, meta: &Path, receipt: &Receipt) -> Result<bool, ErrorCode> {
    let delivered = |e: &nova_agent::wire::Entry| matches!(e.item, nova_agent::wire::Item::User { delivery: Some(ref id), .. } if **id == receipt.identity());
    if journal_has(journal, delivered).map_err(|_| ErrorCode::Uncertain)? {
        return Ok(true);
    }
    let bytes = std::fs::read(meta).map_err(|_| ErrorCode::Uncertain)?;
    let meta: crate::journal::Meta = serde_json::from_slice(&bytes).map_err(|_| ErrorCode::Uncertain)?;
    Ok(meta.info.queued.iter().any(|q| q.delivery.as_ref() == Some(&receipt.identity())))
}

/// Whether a session's `journal` has an entry that `is` the one looked for, waiting ones too. A line that is no
/// entry is skipped, as every reader of the journal does: also one a crash tore inside a letter (bytes that are no
/// UTF-8), which the journal's writer leaves behind and starts the next line after. Only the disk's error is one.
pub(crate) fn journal_has(journal: &Path, is: impl Fn(&nova_agent::wire::Entry) -> bool) -> std::io::Result<bool> {
    let mut reader = BufReader::new(File::open(journal)?);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? != 0 {
        let value = serde_json::from_slice::<serde_json::Value>(&line).ok();
        line.clear();
        let Some(value) = value else { continue };
        let value = value.get("held").unwrap_or(&value);
        if serde_json::from_value::<nova_agent::wire::Entry>(value.clone()).is_ok_and(|e| is(&e)) {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Door {
    fn persist(&self, path: PathBuf, receipt: Receipt) -> Result<(), ErrorCode> {
        let (reply, rx) = mpsc::channel();
        let mut line = serde_json::to_string(&Line { phone_delivery: receipt.clone() }).map_err(|_| ErrorCode::Unavailable)?;
        line.push('\n');
        let verify = path.clone();
        self.hub.send(Msg::PhonePersist { path, line, done: Box::new(move || {
            let result = (|| {
                if previous(&verify, &receipt)? != Some(receipt) { return Err(ErrorCode::Unavailable); }
                File::open(&verify).and_then(|f| f.sync_all()).map_err(|_| ErrorCode::Unavailable)?;
                let parent = verify.parent().ok_or(ErrorCode::Unavailable)?;
                File::open(parent).and_then(|f| f.sync_all()).map_err(|_| ErrorCode::Unavailable)
            })();
            let _ = reply.send(result);
        }) }).map_err(|_| ErrorCode::Unavailable)?;
        rx.recv().map_err(|_| ErrorCode::Unavailable)?
    }

    pub(crate) fn say_once(&self, client: &Client, credentials: (&str, &str), project: &str, session: u64, text: &str, key: &str) -> Result<(), ErrorCode> {
        if key.is_empty() || text.is_empty() { return Err(ErrorCode::InvalidRequest); }
        // Serial admission across phone connections. The hub never waits for disk.
        let _gate = self.deliveries.lock().map_err(|_| ErrorCode::Unavailable)?;
        let (device, capability) = credentials;
        if !self.device(device, capability)?.projects.iter().any(|p| p == project) { return Err(ErrorCode::Forbidden); }
        let path = self.state.join(format!("{session}.jsonl"));
        let mut receipt = Receipt {
            device: device.into(), project: project.into(), session, client_msg_id: key.into(),
            text: text.into(), after_seq: 0, after_queue: 0, accepted: false, bound: false,
        };
        let (reply, rx) = mpsc::channel();
        self.hub.send(Msg::PhoneFlush(reply)).map_err(|_| ErrorCode::Unavailable)?;
        rx.recv().map_err(|_| ErrorCode::Unavailable)?;
        if let Some(prior) = previous(&path, &receipt)? {
            receipt.accepted = prior.accepted;
            receipt.bound = prior.bound;
            receipt.after_seq = prior.after_seq;
            receipt.after_queue = prior.after_queue;
            if receipt != prior { return Err(ErrorCode::Conflict); }
            return if prior.accepted && prior.bound { Ok(()) } else { Err(ErrorCode::Uncertain) };
        }
        self.persist(path.clone(), receipt.clone())?;
        // Intent is durable BEFORE invoking the existing Say/queue path.
        // A crash anywhere until the accepted envelope stays fail-closed.
        let request = Request::Say { id: session, text: text.into(), attachments: vec![],
            follow: nova_agent::follow::Follow::Queue, aside: None, reaction: None, heard: false };
        if !self.device(device, capability)?.projects.iter().any(|p| p == project) { return Err(ErrorCode::Forbidden); }
        let mut sender = client.clone();
        sender.delivery = Some(receipt.identity());
        self.ask(&sender, project, request).map_err(|_| ErrorCode::Uncertain)?;
        receipt.accepted = true;
        // Queue metadata preceding this receipt was written by the same writer.
        let meta = self.state.join(format!("{session}.json"));
        let (reply, rx) = mpsc::channel();
        self.hub.send(Msg::PhoneDisk(Box::new(move || {
            let _ = reply.send(File::open(meta).and_then(|f| f.sync_all()));
        }))).map_err(|_| ErrorCode::Uncertain)?;
        rx.recv().map_err(|_| ErrorCode::Uncertain)?.map_err(|_| ErrorCode::Uncertain)?;
        if !admitted(&path, &self.state.join(format!("{session}.json")), &receipt)? { return Err(ErrorCode::Uncertain); }
        receipt.bound = true;
        self.persist(path, receipt).map_err(|_| ErrorCode::Uncertain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn receipt_replay_preserves_identity_and_ambiguous_intent() {
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("1.jsonl");
        let mut r = Receipt {
            device: "d".into(), project: "p".into(), session: 1, client_msg_id: "key".into(),
            text: "hello".into(), after_seq: 0, after_queue: 0, accepted: false, bound: false,
        };
        let store = crate::journal::Store::new_for_test(dir.clone());
        store.append_extension(path.clone(), serde_json::to_string(&Line { phone_delivery: r.clone() }).unwrap() + "\n");
        store.sync();
        assert!(!previous(&path, &r).unwrap().unwrap().accepted);
        r.accepted = true;
        store.append_extension(path.clone(), serde_json::to_string(&Line { phone_delivery: r.clone() }).unwrap() + "\n");
        store.sync();
        assert!(previous(&path, &r).unwrap().unwrap().accepted);
        r.device = "other".into();
        assert!(previous(&path, &r).unwrap().is_none());
        assert!(crate::journal::read(&path).is_empty(), "old journal readers skip envelopes");
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// A line a crash tore inside a letter, as the journal's writer leaves it before the next line.
    fn torn() -> Vec<u8> {
        let mut t = br#"{"seq":1,"at":0,"item":{"type":"user","text":""#.to_vec();
        t.extend([0xD0, b'\n']);
        t
    }

    fn line(entry: &nova_agent::wire::Entry) -> Vec<u8> {
        let mut l = serde_json::to_vec(entry).unwrap();
        l.push(b'\n');
        l
    }

    /// One torn line anywhere before it does not hide what the Hub journaled: neither a phone's message nor
    /// its answer to a card ends «Неизвестно» for good.
    #[test]
    fn a_torn_line_hides_neither_a_delivered_message_nor_an_answer() {
        use nova_agent::{wire::{Entry, Item}, Decision};
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let delivery = nova_agent::follow::Delivery { device_id: "phone:me".into(), client_msg_id: "00112233445566778899aabbccddeeff".into() };
        let user: Item = serde_json::from_value(serde_json::json!({"type": "user", "text": "привет", "delivery": delivery})).unwrap();
        let mut journal = torn();
        journal.extend(line(&Entry { seq: 2, at: 0, item: user }));
        journal.extend(line(&Entry { seq: 5, at: 0, item: Item::Answered { approval: "toolu_1".into(), decision: Decision::Allow } }));
        std::fs::write(dir.join("7.jsonl"), journal).unwrap();
        std::fs::write(dir.join("7.json"), b"{}").unwrap();
        let receipt = Receipt { device: delivery.device_id.clone(), client_msg_id: delivery.client_msg_id.clone(), session: 7,
            project: "p".into(), text: String::new(), after_seq: 0, after_queue: 0, accepted: false, bound: false };
        assert!(matches!(admitted(&dir.join("7.jsonl"), &dir.join("7.json"), &receipt), Ok(true)));
        let (hub, inbox) = mpsc::channel::<Msg>();
        std::thread::spawn(move || for msg in inbox { if let Msg::PhoneDisk(work) = msg { work() } });
        assert!(matches!(crate::phone::serve::hub::answered(&hub, &dir, 7, "toolu_1", 3), Ok(true)));
        assert!(matches!(crate::phone::serve::hub::answered(&hub, &dir, 7, "toolu_1", 5), Ok(false)), "no answer after the card's revision");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
