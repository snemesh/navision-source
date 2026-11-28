// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Fixed-width/length-prefixed binary EXPERIMENT, deliberately incompatible with v1/production.
use super::{Id, Result, ZERO, hash, id};

pub(crate) const MAGIC: &[u8] = b"NOVA-PHONE-B2-RESEARCH-R0\0";
pub(crate) const MAX_FRAME: usize = 2048;
pub(crate) const MAX_PROJECT: usize = 96;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Phase { Hello = 1, Challenge, ReadProof, SayProof, Response, Receipt, Stream }

impl Phase {
    pub(crate) fn algorithm(self) -> u8 {
        match self { Self::Hello | Self::ReadProof | Self::SayProof => 2, _ => 1 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum Op { Overview = 1, Tasks, Questions, Entries, Watch, Say }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Status { None = 0, Result, Watching, Accepted, Uncertain, Conflict, Entry, Revoked, Gap }

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Binding { pub computer: Id, pub device: Id, pub epoch: Id }

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Intent {
    pub op: Op,
    pub project: String,
    pub session: u64,
    pub incarnation: Id,
    pub message: Option<[u8; 16]>,
    pub payload: Id,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stream { pub id: Id, pub sequence: u64, pub previous: Id }

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Frame {
    pub phase: Phase,
    pub algorithm: u8,
    pub binding: Binding,
    pub grant_revision: u64,
    pub transport_key: Id,
    pub intent: Intent,
    pub client_nonce: Id,
    pub server_nonce: Id,
    pub boot: Id,
    pub application_session: Id,
    pub challenge: Id,
    pub deadline: u64,
    pub parent: Id,
    pub status: Status,
    pub result: Id,
    pub stream: Option<Stream>,
}

impl Frame {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.algorithm != self.phase.algorithm() || self.binding.computer == ZERO || self.binding.device == ZERO
            || self.binding.epoch == ZERO || self.transport_key == ZERO || self.grant_revision == 0 || self.client_nonce == ZERO {
            return Err("invalid algorithm/identity/epoch/grant/nonce");
        }
        let i = &self.intent;
        if i.project.is_empty() || i.project.len() > MAX_PROJECT || i.project.chars().any(char::is_control) || i.payload == ZERO {
            return Err("invalid intent");
        }
        let session_op = matches!(i.op, Op::Entries | Op::Watch | Op::Say);
        if session_op != (i.session != 0 && i.incarnation != ZERO)
            || (!session_op && (i.session != 0 || i.incarnation != ZERO))
            || (i.op == Op::Say) != i.message.is_some() || i.message == Some([0; 16]) {
            return Err("invalid operation-specific target/message binding");
        }
        if self.phase == Phase::Hello {
            if self.server_nonce != ZERO || self.boot != ZERO || self.application_session != ZERO
                || self.challenge != ZERO || self.deadline != 0 || self.parent != ZERO {
                return Err("hello cannot claim owner context");
            }
        } else if [self.server_nonce, self.boot, self.application_session, self.challenge, self.parent].contains(&ZERO) || self.deadline == 0 {
            return Err("owner context missing");
        }
        if self.phase == Phase::ReadProof && i.op == Op::Say || self.phase == Phase::SayProof && i.op != Op::Say {
            return Err("wrong proof purpose");
        }
        match self.phase {
            Phase::Hello | Phase::Challenge | Phase::ReadProof | Phase::SayProof => {
                if self.status != Status::None || self.result != ZERO || self.stream.is_some() { return Err("unexpected result fields"); }
            }
            Phase::Response => {
                if i.op == Op::Say || self.result == ZERO { return Err("response is not a Say receipt"); }
                if i.op == Op::Watch {
                    if self.status != Status::Watching || !self.stream.as_ref().is_some_and(|s| s.id != ZERO && s.sequence == 0 && s.previous == ZERO) {
                        return Err("invalid watch acknowledgement");
                    }
                } else if self.status != Status::Result || self.stream.is_some() { return Err("unexpected read response"); }
            }
            Phase::Receipt => {
                if i.op != Op::Say || self.result == ZERO || self.stream.is_some()
                    || !matches!(self.status, Status::Accepted | Status::Uncertain | Status::Conflict) { return Err("invalid receipt"); }
            }
            Phase::Stream => {
                if i.op != Op::Watch || self.result == ZERO
                    || !matches!(self.status, Status::Entry | Status::Revoked | Status::Gap)
                    || !self.stream.as_ref().is_some_and(|s| s.id != ZERO && s.sequence > 0 && s.previous != ZERO) {
                    return Err("invalid stream frame");
                }
            }
        }
        Ok(())
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut out = MAGIC.to_vec();
        out.extend([self.phase as u8, self.algorithm]);
        for value in [self.binding.computer, self.binding.device, self.binding.epoch] { out.extend(value); }
        out.extend(self.grant_revision.to_be_bytes());
        out.extend(self.transport_key);
        out.push(self.intent.op as u8);
        out.extend((self.intent.project.len() as u16).to_be_bytes());
        out.extend(self.intent.project.as_bytes());
        out.extend(self.intent.session.to_be_bytes());
        out.extend(self.intent.incarnation);
        out.push(u8::from(self.intent.message.is_some()));
        if let Some(value) = self.intent.message { out.extend(value); }
        out.extend(self.intent.payload);
        for value in [self.client_nonce, self.server_nonce, self.boot, self.application_session, self.challenge] { out.extend(value); }
        out.extend(self.deadline.to_be_bytes());
        out.extend(self.parent);
        out.push(self.status as u8);
        out.extend(self.result);
        out.push(u8::from(self.stream.is_some()));
        if let Some(s) = &self.stream { out.extend(s.id); out.extend(s.sequence.to_be_bytes()); out.extend(s.previous); }
        if out.len() > MAX_FRAME { return Err("frame budget exceeded"); }
        Ok(out)
    }

    pub(crate) fn digest(&self) -> Id { hash(&self.encode().unwrap()) }
}

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let value = self.0.get(..N).ok_or("truncated frame")?.try_into().unwrap();
        self.0 = &self.0[N..];
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8> { Ok(self.take::<1>()?[0]) }
    fn u64(&mut self) -> Result<u64> { Ok(u64::from_be_bytes(self.take()?)) }
    fn present(&mut self) -> Result<bool> { match self.byte()? { 0 => Ok(false), 1 => Ok(true), _ => Err("invalid optional tag") } }
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Frame> {
    if bytes.len() > MAX_FRAME || !bytes.starts_with(MAGIC) { return Err("not a bounded research R0 frame"); }
    let mut r = Reader(&bytes[MAGIC.len()..]);
    let phase = match r.byte()? {
        1 => Phase::Hello, 2 => Phase::Challenge, 3 => Phase::ReadProof, 4 => Phase::SayProof,
        5 => Phase::Response, 6 => Phase::Receipt, 7 => Phase::Stream, _ => return Err("unknown purpose"),
    };
    let algorithm = r.byte()?;
    let binding = Binding { computer: r.take()?, device: r.take()?, epoch: r.take()? };
    let grant_revision = r.u64()?;
    let transport_key = r.take()?;
    let op = match r.byte()? { 1 => Op::Overview, 2 => Op::Tasks, 3 => Op::Questions, 4 => Op::Entries,
        5 => Op::Watch, 6 => Op::Say, _ => return Err("unsupported operation; H4 closed"), };
    let n = u16::from_be_bytes(r.take()?) as usize;
    if n == 0 || n > MAX_PROJECT || n > r.0.len() { return Err("project bound exceeded"); }
    let project = std::str::from_utf8(&r.0[..n]).map_err(|_| "invalid UTF-8")?.to_owned();
    r.0 = &r.0[n..];
    let intent = Intent { op, project, session: r.u64()?, incarnation: r.take()?,
        message: if r.present()? { Some(r.take()?) } else { None }, payload: r.take()? };
    let mut frame = Frame { phase, algorithm, binding, grant_revision, transport_key, intent,
        client_nonce: r.take()?, server_nonce: r.take()?, boot: r.take()?, application_session: r.take()?,
        challenge: r.take()?, deadline: r.u64()?, parent: r.take()?,
        status: match r.byte()? { 0 => Status::None, 1 => Status::Result, 2 => Status::Watching, 3 => Status::Accepted,
            4 => Status::Uncertain, 5 => Status::Conflict, 6 => Status::Entry, 7 => Status::Revoked, 8 => Status::Gap,
            _ => return Err("unknown outcome"), }, result: r.take()?, stream: None };
    if r.present()? { frame.stream = Some(Stream { id: r.take()?, sequence: r.u64()?, previous: r.take()? }); }
    if !r.0.is_empty() { return Err("trailing/extension bytes forbidden"); }
    frame.validate()?;
    Ok(frame)
}

pub(crate) fn sample(op: Op) -> Frame {
    let session = matches!(op, Op::Entries | Op::Watch | Op::Say);
    Frame { phase: Phase::Hello, algorithm: 2, binding: Binding { computer: super::crypto::owner_identity(), device: id(2), epoch: id(3) },
        grant_revision: 1, transport_key: id(4), intent: Intent { op, project: "fixture-project".into(), session: if session { 7 } else { 0 },
            incarnation: if session { id(5) } else { ZERO }, message: (op == Op::Say).then_some([6; 16]), payload: hash(b"") },
        client_nonce: id(7), server_nonce: ZERO, boot: ZERO, application_session: ZERO, challenge: ZERO,
        deadline: 0, parent: ZERO, status: Status::None, result: ZERO, stream: None }
}

pub(crate) fn challenge(hello: &Frame) -> Frame {
    let mut frame = hello.clone();
    frame.phase = Phase::Challenge; frame.algorithm = 1;
    frame.server_nonce = id(8); frame.boot = id(9); frame.application_session = id(10);
    frame.challenge = id(11); frame.deadline = 60; frame.parent = hello.digest();
    frame
}

pub(crate) fn proof(challenge: &Frame) -> Frame {
    let mut frame = challenge.clone();
    frame.phase = if frame.intent.op == Op::Say { Phase::SayProof } else { Phase::ReadProof };
    frame.algorithm = 2; frame.parent = challenge.digest();
    frame
}
