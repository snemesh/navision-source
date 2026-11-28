// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A scripted owner on an in-memory connection, signing with the public fixture root. Tests mutate its frames.
use super::*;
use std::{collections::VecDeque, io};

pub struct Keys;
impl Signer for Keys {
    fn sign(&self, d: Document) -> Result<Signed> { assert_eq!(d.payload.role(), Role::Device); Ok(sign(d)) }
    fn decide(&self, d: Document, _: &Card, _: &Answer) -> Result<Signed> { assert_eq!(d.payload.role(), Role::Decision); Ok(sign(d)) }
    fn approve(&self, _: Document, i: &Intent) -> Result<Signed> { panic!("the adapter asks for no approval, here of {i:?}") }
}
pub struct Counter(pub u8);
impl Fresh for Counter { fn fresh(&mut self) -> Id { self.0 = self.0.wrapping_add(1).max(100); [self.0; 32] } }
pub fn device() -> Device { pinned(1) }

pub type Respond = Box<dyn FnMut(&Intent, &Context, Id) -> Vec<Signed>>;
pub struct Owner {
    pub exporter: Id, queue: VecDeque<Signed>, intent: Option<Intent>, pub proofs: usize, pub decisions: usize,
    pub challenge: Box<dyn FnMut(&mut Document)>, respond: Respond, pub ended: bool,
}
impl Owner {
    pub fn new(respond: Respond) -> Self {
        Owner { exporter: [42; 32], queue: VecDeque::new(), intent: None, proofs: 0, decisions: 0, challenge: Box::new(|_| {}), respond, ended: false }
    }
}
impl Connection for Owner {
    fn exporter(&self) -> Id { self.exporter }
    fn send(&mut self, frame: &Signed) -> io::Result<()> {
        match &frame.document.payload {
            Payload::Intent(intent) => {
                verify(frame, &public(false)).unwrap(); self.intent = Some(intent.clone());
                let mut context = frame.document.context.clone();
                context.boot = id(70); context.server_nonce = id(71); context.challenge = id(72); context.deadline = 60;
                let mut d = Document { context, payload: Payload::Challenge { intent: frame.digest().unwrap() } };
                (self.challenge)(&mut d);
                self.queue.push_back(if d.context.deadline == 0 { sign_as_device(d) } else { sign(d) });
            }
            Payload::Proof { .. } => {
                if matches!(self.intent, Some(Intent::Decide { .. })) {
                    return Err(io::ErrorKind::ConnectionReset.into());
                }
                verify(frame, &public(false)).unwrap(); self.proofs += 1;
                let frames = (self.respond)(self.intent.as_ref().unwrap(), &frame.document.context, frame.digest().unwrap());
                self.queue.extend(frames);
            }
            Payload::ActionProof { .. } => {
                // What a phone of contract 052103264 sends for a mode switch or an archive: an honest owner takes it only
                // under the registered decision key, for an approved intent. This client never sends it.
                let approved = self.intent.as_ref().is_some_and(Intent::approved);
                if !approved || verify(frame, &decision()).is_err() { return Err(io::ErrorKind::ConnectionReset.into()); }
                self.decisions += 1;
                let frames = (self.respond)(self.intent.as_ref().unwrap(), &frame.document.context, frame.digest().unwrap());
                self.queue.extend(frames);
            }
            Payload::DecisionProof { .. } => {
                // An honest owner takes a decision only under the registered decision key, for a Decide intent.
                let decide = matches!(self.intent, Some(Intent::Decide { .. }));
                if !decide || verify(frame, &decision()).is_err() { return Err(io::ErrorKind::ConnectionReset.into()); }
                self.decisions += 1;
                let frames = (self.respond)(self.intent.as_ref().unwrap(), &frame.document.context, frame.digest().unwrap());
                self.queue.extend(frames);
            }
            _ => panic!("client sent an owner purpose"),
        }
        Ok(())
    }
    fn receive(&mut self) -> io::Result<Signed> { self.queue.pop_front().ok_or_else(|| io::ErrorKind::UnexpectedEof.into()) }
    fn end(&mut self) -> io::Result<()> { self.ended = true; Ok(()) }
}
/// Marker: a test sets deadline=0 to ask for a challenge signed by the DEVICE key instead of the owner.
fn sign_as_device(mut d: Document) -> Signed {
    d.context.deadline = 60; let bytes = preimage(&d, Algorithm::Ed25519, public(true).id()).unwrap();
    Signed { algorithm: Algorithm::Ed25519, key: public(true).id(), document: d, signature: raw_sign(false, &bytes)[..64].to_vec() }
}
pub fn owner_doc(context: &Context, payload: Payload) -> Signed { sign(Document { context: context.clone(), payload }) }
pub fn task(id: u64) -> nova_phone::Task {
    nova_phone::Task { id, session: id, project: "fixture-project".into(), title: format!("t{id}"), status: nova_phone::TaskStatus::Idle }
}
pub fn entry_at(seq: u64, text: &str) -> nova_phone::Entry {
    nova_phone::Entry { seq, at: 1, content: nova_phone::Content::User { text: text.into() } }
}
