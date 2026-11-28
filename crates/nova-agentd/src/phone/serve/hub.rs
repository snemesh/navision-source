// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Hub side of what the owner serves, outside any connection: the Entries capture of one Attach replay, and the
//! checks that the Hub durably journaled a Say or an answer, or stored a session's change, before the owner's ledger
//! accepts it.
use super::{activity::Projection, cursor::{Captured, MAX_ITEMS}};
use crate::{actor::Msg, phone::ledger::{admitted, Receipt}, server::Client};
use nova_agent::{follow::Delivery, wire::Message};
use nova_phone::app::Target;
use std::{collections::BTreeMap, fs::File, sync::mpsc};

fn error(reason: impl std::fmt::Display) -> std::io::Error { std::io::Error::other(reason.to_string()) }

/// The Entries capture of one Attach: the replay `reader` got on `events` (queued before the Attached reply), newest
/// snapshot of each seq in `(after, last_seq]`, bounded by `MAX_ITEMS`. A capture cut at the bound lowers `last_seq`
/// to its last seq: `complete` then means "complete through last_seq"; the client continues with after = last_seq
/// until an answer ends at the journal's end (documented loop). `projection`: text only (`Entries`) or with activity
/// (`Activity`, docs/phone/b2-activity.md).
pub(crate) fn drain(events: &mpsc::Receiver<String>, reader: &Client, target: &Target, after: u64, last_seq: u64, projection: &Projection)
    -> Captured {
    let mut seen = BTreeMap::new();
    for line in events.try_iter() {
        reader.consumed(&line);
        for line in line.lines() {
            if let Ok(Message::Entry { entry, .. }) = serde_json::from_str::<Message>(line) {
                let e = projection.entry(entry);
                // Newest snapshot of a seq wins; past the capture bound new seqs are drained but not retained.
                let room = seen.len() < MAX_ITEMS || seen.contains_key(&e.seq);
                if e.seq > after && e.seq <= last_seq && room { seen.insert(e.seq, e); }
            }
        }
    }
    let entries: Vec<_> = seen.into_values().collect();
    let high = if entries.len() == MAX_ITEMS { entries.last().map_or(after, |e| e.seq) } else { last_seq };
    match projection.activity() {
        true => Captured::Activity { target: target.clone(), entries, last_seq: high },
        false => Captured::Entries { target: target.clone(), entries, last_seq: high },
    }
}

/// Whether the Hub durably journaled `delivery` on `target`'s session in `dir` (journal, meta and folder synced on the
/// Hub's store thread first). The owner accepts its ledger row only after this.
pub(crate) fn durable(hub:&mpsc::Sender<Msg>,dir:&std::path::Path,target:&Target,delivery:&Delivery)->std::io::Result<bool> {
    let journal=dir.join(format!("{}.jsonl",target.session));let meta=dir.join(format!("{}.json",target.session));
    let (j,m)=(journal.clone(),meta.clone());let (reply,rx)=mpsc::channel();
    hub.send(Msg::PhoneDisk(Box::new(move || {
        let result=(|| {File::open(&j)?.sync_all()?;File::open(&m)?.sync_all()?;File::open(j.parent().unwrap())?.sync_all()})() as std::io::Result<()>;
        let _=reply.send(result);
    }))).map_err(error)?;rx.recv().map_err(error)??;
    admitted(&journal,&meta,&Receipt {device:delivery.device_id.clone(),client_msg_id:delivery.client_msg_id.clone(),session:target.session,
        project:target.project.clone(),text:String::new(),after_seq:0,after_queue:0,accepted:false,bound:false})
        .map_err(|e|error(format!("durable identity {e:?}")))
}

/// Whether the Hub durably journaled the answer to approval `item` of `session` after `revision` (its card's journal
/// sequence): journal, meta and folder synced on the Hub's store thread first, then the journal read back.
pub(crate) fn answered(hub: &mpsc::Sender<Msg>, dir: &std::path::Path, session: u64, item: &str, revision: u64) -> std::io::Result<bool> {
    let journal = dir.join(format!("{session}.jsonl"));
    let j = journal.clone();
    let (reply, rx) = mpsc::channel();
    hub.send(Msg::PhoneDisk(Box::new(move || {
        let result = (|| { File::open(&j)?.sync_all()?; File::open(j.parent().unwrap_or(std::path::Path::new("/")))?.sync_all() })();
        let _ = reply.send(result);
    }))).map_err(error)?;
    rx.recv().map_err(error)??;
    use nova_agent::wire::Item;
    crate::phone::ledger::journal_has(&journal, |e| e.seq > revision && matches!(e.item, Item::Answered { ref approval, .. } if approval == item))
}

/// Whether session `session`'s description in `dir`, synced on the Hub's store thread after the writes before this
/// call, `holds` (a mode switched, a task renamed, snoozed, archived or back): the owner accepts its ledger row only after.
pub(crate) fn persisted(hub: &mpsc::Sender<Msg>, dir: &std::path::Path, session: u64,
    holds: impl FnOnce(&crate::journal::Meta) -> bool + Send + 'static) -> std::io::Result<bool> {
    let meta = dir.join(format!("{session}.json"));
    let (reply, rx) = mpsc::channel();
    hub.send(Msg::PhoneDisk(Box::new(move || {
        let read = (|| {
            File::open(&meta)?.sync_all()?;
            File::open(meta.parent().unwrap_or(std::path::Path::new("/")))?.sync_all()?;
            serde_json::from_slice::<crate::journal::Meta>(&std::fs::read(&meta)?).map_err(error)
        })();
        let _ = reply.send(read.map(|m| holds(&m)));
    }))).map_err(error)?;
    rx.recv().map_err(error)?
}
