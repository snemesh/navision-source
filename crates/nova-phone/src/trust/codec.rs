// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Strict encoding of the trust documents: fixed field order, typed tags, bounded and canonical decoding.
use super::*;
use crate::wire::{record, Wire, R, W};

record!(Declaration { computer, generation, application, transport, response });
record!(Offer { root, declaration, offer, expires });
record!(Commit { offer, commitment });
record!(Nonce { commitment, nonce });
record!(Grants { revision, projects, say, decide });

impl Wire for Role {
    fn put(&self, w: &mut W) -> Result<()> {
        match self { Self::Root => 1u8, Self::Owner => 2, Self::Link => 3, Self::Device => 4, Self::Decision => 5 }.put(w)
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? { 1 => Self::Root, 2 => Self::Owner, 3 => Self::Link, 4 => Self::Device, 5 => Self::Decision, _ => return Err("role") })
    }
}

/// An uncompressed P-256 point: exactly 65 bytes, no length prefix.
struct Point(Vec<u8>);

impl Wire for Point {
    fn put(&self, w: &mut W) -> Result<()> {
        if self.0.len() != 65 || self.0[0] != 4 { return Err("SEC1 uncompressed required"); }
        w.raw(&self.0)
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        let bytes = r.raw(65)?;
        if bytes[0] != 4 { return Err("SEC1 uncompressed required"); }
        Ok(Self(bytes.to_vec()))
    }
}

impl Wire for PairIntent {
    fn put(&self, w: &mut W) -> Result<()> {
        self.offer.put(w)?;
        self.declaration.put(w)?;
        self.name.put(w)?;
        Point(self.link.clone()).put(w)?;
        Point(self.request.clone()).put(w)?;
        self.decision.clone().map(Point).put(w)?;
        self.nonce.put(w)
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(Self {
            offer: Wire::get(r)?,
            declaration: Wire::get(r)?,
            name: Wire::get(r)?,
            link: Point::get(r)?.0,
            request: Point::get(r)?.0,
            decision: Option::<Point>::get(r)?.map(|p| p.0),
            nonce: Wire::get(r)?,
        })
    }
}

record!(Receipt { computer, device, epoch, declaration, transcript, link, request, decision, grants, issued });

impl Wire for Body {
    fn put(&self, w: &mut W) -> Result<()> {
        match self {
            Self::Declaration(d) => { 1u8.put(w)?; d.put(w) }
            Self::PairIntent(i) => { 2u8.put(w)?; i.put(w) }
            Self::Receipt(r) => { 3u8.put(w)?; r.put(w) }
            Self::PairConfirm { receipt } => { 4u8.put(w)?; receipt.put(w) }
            Self::RequestKey { receipt } => { 5u8.put(w)?; receipt.put(w) }
            Self::DecisionKey { receipt } => { 6u8.put(w)?; receipt.put(w) }
        }
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? {
            1 => Self::Declaration(Wire::get(r)?),
            2 => Self::PairIntent(Wire::get(r)?),
            3 => Self::Receipt(Wire::get(r)?),
            4 => Self::PairConfirm { receipt: Wire::get(r)? },
            5 => Self::RequestKey { receipt: Wire::get(r)? },
            6 => Self::DecisionKey { receipt: Wire::get(r)? },
            _ => return Err("purpose"),
        })
    }
}

fn require(ok: bool) -> Result<()> { if ok { Ok(()) } else { Err("typed semantics") } }
fn id(v: &Id) -> Result<()> { require(*v != [0; 32]) }
fn label(s: &str, limit: usize) -> Result<()> { require(!s.is_empty() && s.len() <= limit && !s.chars().any(char::is_control)) }

fn validate(body: &Body) -> Result<()> {
    match body {
        Body::Declaration(d) => {
            id(&d.computer)?;
            id(&d.transport)?;
            id(&d.response)?;
            require(d.generation > 0 && d.application > 0)
        }
        Body::PairIntent(i) => {
            id(&i.offer)?;
            id(&i.declaration)?;
            id(&i.nonce)?;
            label(&i.name, 64)?;
            require(i.link != i.request && i.decision.as_ref().is_none_or(|d| *d != i.link && *d != i.request))
        }
        Body::Receipt(r) => {
            for v in [&r.computer, &r.device, &r.epoch, &r.declaration, &r.transcript, &r.link, &r.request] { id(v)?; }
            if let Some(d) = &r.decision { id(d)?; }
            let g = &r.grants;
            for p in &g.projects { label(p, 96)?; }
            require(r.issued > 0 && g.revision > 0 && g.projects.windows(2).all(|p| p[0] < p[1]) && (!g.decide || r.decision.is_some()))
        }
        Body::PairConfirm { receipt } | Body::RequestKey { receipt } | Body::DecisionKey { receipt } => id(receipt),
    }
}

pub(super) fn bytes<T: Wire>(value: &T) -> Result<Vec<u8>> {
    let mut w = W(vec![]);
    value.put(&mut w)?;
    Ok(w.0)
}

pub(super) fn parse<T: Wire>(bytes: &[u8]) -> Result<T> {
    if bytes.len() > MAX_DOCUMENT { return Err("frame budget"); }
    let mut r = R { bytes, at: 0 };
    let value = T::get(&mut r)?;
    if r.at != bytes.len() { return Err("trailing bytes"); }
    Ok(value)
}

/// What the key signs: `MAGIC ‖ profile ‖ role ‖ algorithm ‖ key id ‖ purpose ‖ fields`.
pub fn preimage(body: &Body, key: Id) -> Result<Vec<u8>> {
    validate(body)?;
    id(&key).map_err(|_| "purpose algorithm/key")?;
    let role = body.role();
    let mut w = W(MAGIC.to_vec());
    PROFILE.put(&mut w)?;
    role.put(&mut w)?;
    role.algorithm().put(&mut w)?;
    key.put(&mut w)?;
    body.put(&mut w)?;
    if w.0.len() > MAX_DOCUMENT { return Err("frame budget"); }
    Ok(w.0)
}

pub fn encode(s: &Signed) -> Result<Vec<u8>> {
    let mut out = preimage(&s.body, s.key)?;
    if s.signature.len() != 64 { return Err("signature width"); }
    out.extend_from_slice(&s.signature);
    Ok(out)
}

/// Parses one signed document. Proves the form only: [`verify`] says whose it is.
pub fn decode(bytes: &[u8]) -> Result<Signed> {
    if bytes.len() > MAX_DOCUMENT + 64 { return Err("frame budget"); }
    let mut r = R { bytes, at: 0 };
    if r.raw(MAGIC.len())? != MAGIC || u16::get(&mut r)? != PROFILE { return Err("profile/magic"); }
    let (role, algorithm, key) = (Role::get(&mut r)?, Algorithm::get(&mut r)?, Id::get(&mut r)?);
    let body = Body::get(&mut r)?;
    let signature = r.raw(64)?.to_vec();
    if r.at != bytes.len() { return Err("trailing bytes"); }
    if role != body.role() || algorithm != role.algorithm() { return Err("purpose role/algorithm"); }
    if preimage(&body, key)? != bytes[..bytes.len() - 64] { return Err("noncanonical"); }
    Ok(Signed { key, body, signature })
}

/// The signature is `key`'s, and `key` is trusted in the one role this purpose accepts.
pub fn verify(s: &Signed, key: &PublicKey) -> Result<()> {
    let role = s.body.role();
    if key.role != role || s.key != key.id() { return Err("untrusted purpose/key/algorithm"); }
    crate::sig::verify_raw(role.algorithm(), &key.public, &s.signature, || preimage(&s.body, s.key))
}

impl Signed {
    /// Digest of the signed bytes without the signature: what later documents name.
    pub fn digest(&self) -> Result<Id> { Ok(digest(&preimage(&self.body, self.key)?)) }
}

impl Offer {
    pub fn encode(&self) -> Result<Vec<u8>> {
        for v in [&self.root, &self.declaration, &self.offer] { id(v)?; }
        require(self.expires > 0)?;
        bytes(self)
    }
    pub fn decode(raw: &[u8]) -> Result<Self> {
        let offer: Self = parse(raw)?;
        offer.encode()?;
        Ok(offer)
    }
    pub fn digest(&self) -> Result<Id> {
        let mut raw = b"NAVISION-CONNECT-PAIR-OFFER\0".to_vec();
        raw.extend(self.encode()?);
        Ok(digest(&raw))
    }
}

impl Commit {
    pub fn encode(&self) -> Result<Vec<u8>> { id(&self.offer)?; id(&self.commitment)?; bytes(self) }
    pub fn decode(raw: &[u8]) -> Result<Self> { let v: Self = parse(raw)?; v.encode()?; Ok(v) }
}

impl Nonce {
    pub fn encode(&self) -> Result<Vec<u8>> { id(&self.commitment)?; id(&self.nonce)?; bytes(self) }
    pub fn decode(raw: &[u8]) -> Result<Self> { let v: Self = parse(raw)?; v.encode()?; Ok(v) }
}
