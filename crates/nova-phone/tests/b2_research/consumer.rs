// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reference client verifier: pinned owner plus active proof and monotonic stream chain.
use super::{Id, Result, codec::{Frame, Phase, Status}, crypto, hash};

struct Consumer { proof: Frame, previous: Id, sequence: u64, subscription: Option<Id>, terminal: bool }
impl Consumer {
    fn receive(&mut self, bytes: &[u8], signature: &[u8], body: &[u8]) -> Result<()> {
        if self.terminal { return Err("terminal consumer"); }
        let phase = if self.subscription.is_some() { Phase::Stream } else { Phase::Response };
        // Public is pinned out of band, never taken from received message.
        let frame = crypto::verify(bytes, &crypto::owner_public(), signature, phase)?;
        let mut expected = self.proof.clone();
        expected.phase = frame.phase; expected.algorithm = 1;
        expected.parent = self.proof.digest(); expected.status = frame.status;
        expected.result = frame.result; expected.stream = frame.stream.clone();
        if expected != frame || hash(body) != frame.result { return Err("foreign context/body"); }
        let stream = frame.stream.as_ref().ok_or("not a stream")?;
        if let Some(subscription) = self.subscription {
            if stream.id != subscription || stream.sequence != self.sequence + 1 || stream.previous != self.previous {
                return Err("stream replay/gap/reorder");
            }
        } else if stream.sequence != 0 { return Err("not an acknowledgement"); }
        self.subscription = Some(stream.id); self.sequence = stream.sequence; self.previous = frame.digest();
        self.terminal = matches!(frame.status, Status::Revoked | Status::Gap);
        Ok(())
    }
}

#[test]
fn root_signature_alone_does_not_allow_old_context_body_or_stream_replay() {
    use super::{codec, vectors, id};
    let samples = vectors::samples(); let ack = samples[13].clone(); let entry = samples[14].clone();
    let proof = codec::proof(&codec::challenge(&codec::sample(codec::Op::Watch)));
    let mut client = Consumer { proof, previous: [0; 32], sequence: 0, subscription: None, terminal: false };
    let receive = |client: &mut Consumer, frame: &Frame, body: &[u8]| {
        client.receive(&frame.encode().unwrap(), &crypto::sign(frame).unwrap(), body)
    };
    let mut foreign = ack.clone(); foreign.application_session = id(90);
    assert!(receive(&mut client, &foreign, b"fixture watch ack").is_err());
    assert!(receive(&mut client, &ack, b"substituted").is_err());
    receive(&mut client, &ack, b"fixture watch ack").unwrap();
    assert!(receive(&mut client, &ack, b"fixture watch ack").is_err());
    let mut foreign = entry.clone(); foreign.stream.as_mut().unwrap().id = id(90);
    assert!(receive(&mut client, &foreign, b"fixture entry").is_err());
    receive(&mut client, &entry, b"fixture entry").unwrap();
    assert!(receive(&mut client, &entry, b"fixture entry").is_err());
    let mut terminal = entry.clone(); terminal.status = Status::Revoked;
    terminal.stream.as_mut().unwrap().sequence = 2; terminal.stream.as_mut().unwrap().previous = entry.digest();
    receive(&mut client, &terminal, b"fixture entry").unwrap();
    assert!(receive(&mut client, &terminal, b"fixture entry").is_err());
}
