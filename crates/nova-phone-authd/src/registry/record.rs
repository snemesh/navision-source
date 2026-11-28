// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The registry's file: the [`Book`] as JSON. Signed documents are kept as their signed bytes and checked again
//! under the computer's root key on every read, so a file edited by hand cannot make a registration the root
//! never signed. Keys are rebuilt from the revealed intent, exactly as `open_intent` built them.
use super::book::{Book, Declared, Entry};
use crate::ports::Registration;
use nova_phone::trust::{decode, verify, Body, Id, Opened, PairIntent, PublicKey, Result, Role};
use nova_phone_feed::{Binding, Update};
use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Disk {
    version: u32,
    state: u64,
    generation: u64,
    declaration: Option<Vec<u8>>,
    entries: Vec<DiskEntry>,
    tombstones: Vec<Binding>,
    log: Vec<Update>,
    #[serde(default)]
    acknowledged: u64,
}

#[derive(Serialize, Deserialize)]
struct DiskEntry {
    receipt: Vec<u8>,
    until: u64,
    active: Option<bool>,
    #[serde(default)]
    closed: bool,
    keys: DiskKeys,
}

/// What `Opened` holds, in the intent's own fields.
#[derive(Serialize, Deserialize)]
struct DiskKeys {
    offer: Id,
    declaration: Id,
    name: String,
    link: Vec<u8>,
    request: Vec<u8>,
    decision: Option<Vec<u8>>,
    nonce: Id,
    transcript: Id,
    code: u32,
}

fn keys_of(keys: &Opened) -> Result<DiskKeys> {
    let intent = &keys.intent;
    let same = keys.link.public == intent.link && keys.request.public == intent.request
        && keys.decision.as_ref().map(|k| &k.public) == intent.decision.as_ref();
    if !same { return Err("keys differ from the intent"); }
    Ok(DiskKeys {
        offer: intent.offer, declaration: intent.declaration, name: intent.name.clone(), link: intent.link.clone(),
        request: intent.request.clone(), decision: intent.decision.clone(), nonce: intent.nonce, transcript: keys.transcript, code: keys.code,
    })
}

fn opened(keys: DiskKeys) -> Opened {
    let intent = PairIntent {
        offer: keys.offer, declaration: keys.declaration, name: keys.name, link: keys.link, request: keys.request,
        decision: keys.decision, nonce: keys.nonce,
    };
    Opened {
        transcript: keys.transcript,
        code: keys.code,
        link: PublicKey { role: Role::Link, public: intent.link.clone() },
        request: PublicKey { role: Role::Device, public: intent.request.clone() },
        decision: intent.decision.clone().map(|public| PublicKey { role: Role::Decision, public }),
        intent,
    }
}

pub(crate) fn encode(book: &Book) -> Result<Vec<u8>> {
    let entries = book.entries.iter().map(|e| Ok(DiskEntry {
        receipt: e.registration.signed_receipt.clone(), until: e.registration.until, active: e.active, closed: e.closed, keys: keys_of(&e.registration.keys)?,
    })).collect::<Result<_>>()?;
    let disk = Disk {
        version: VERSION, state: book.state, generation: book.generation, declaration: book.declaration.as_ref().map(|d| d.signed.clone()),
        entries, tombstones: book.tombstones.clone(), log: book.log.iter().cloned().collect(),
        acknowledged: book.acknowledged,
    };
    serde_json::to_vec(&disk).map_err(|_| "registry encoding")
}

/// The signed declaration, checked under `root`.
pub(crate) fn declared(signed: &[u8], root: &PublicKey) -> Result<Declared> {
    let document = decode(signed)?;
    verify(&document, root)?;
    let Body::Declaration(declaration) = &document.body else { return Err("not a declaration") };
    Ok(Declared { signed: signed.to_vec(), digest: document.digest()?, generation: declaration.generation })
}

fn entry(disk: DiskEntry, root: &PublicKey) -> Result<Entry> {
    let document = decode(&disk.receipt)?;
    verify(&document, root)?;
    let Body::Receipt(receipt) = document.body.clone() else { return Err("not a receipt") };
    let keys = opened(disk.keys);
    let matches = receipt.link == keys.link.id() && receipt.request == keys.request.id()
        && receipt.decision == keys.decision.as_ref().map(PublicKey::id) && receipt.transcript == keys.transcript;
    if !matches { return Err("registry keys differ from the receipt"); }
    let registration = Registration { receipt, signed_receipt: disk.receipt, digest: document.digest()?, keys, until: disk.until };
    Ok(Entry { registration, active: disk.active, closed: disk.closed })
}

pub(crate) fn decode_book(bytes: &[u8], root: &PublicKey) -> Result<Book> {
    let disk: Disk = serde_json::from_slice(bytes).map_err(|_| "registry file malformed")?;
    if disk.version != VERSION { return Err("registry file of another version"); }
    let declaration = disk.declaration.as_deref().map(|signed| declared(signed, root)).transpose()?;
    let entries = disk.entries.into_iter().map(|e| entry(e, root)).collect::<Result<_>>()?;
    let (tombstones, log, acknowledged) = (disk.tombstones, disk.log.into(), disk.acknowledged);
    Ok(Book { state: disk.state, generation: disk.generation, declaration, entries, tombstones, log, acknowledged })
}
