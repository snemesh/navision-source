// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! zstd with a history per stream (`takes.packed`): the model stream of a
//! client that takes it goes as one zstd frame for the connection's life,
//! flushed at the end of every message, each message on the wire a
//! `scene::ToClient::Packed(bytes)`. A frame of the shell's scene repeats
//! most of the one before, so with the stream's history it packs to a
//! fraction of what it packs to alone. The client unpacks each message on
//! arrival, in the order they came, with one decoder per stream (Remote
//! Navision `net.rs`, `Unpack`). A new connection starts a new history:
//! one `Pack` per client's stream.

/// zstd's level: what nova-remote-tiles packs pixels at, fast enough for
/// every frame of the shell.
pub const LEVEL: i32 = 3;

/// One stream's zstd with its history: made with the first message.
#[derive(Default)]
pub struct Pack(Option<zstd::stream::write::Encoder<'static, Vec<u8>>>);

impl Pack {
    pub fn new() -> Self {
        Self::default()
    }

    /// `msg` packed: the next bytes of the stream's zstd frame, flushed so
    /// that the client unpacks `msg` whole from them and the messages
    /// before. Empty when zstd fails (it does only out of memory): the
    /// client's history is lost then, and its model stream ends.
    pub fn pack(&mut self, msg: &[u8]) -> Vec<u8> {
        self.next(msg).unwrap_or_else(|err| {
            tracing::error!(%err, len = msg.len(), "remote: the model stream's zstd failed");
            Vec::new()
        })
    }

    fn next(&mut self, msg: &[u8]) -> std::io::Result<Vec<u8>> {
        let encoder = match self.0.take() {
            Some(encoder) => encoder,
            None => zstd::stream::write::Encoder::new(Vec::new(), LEVEL)?,
        };
        let encoder = self.0.insert(encoder);
        std::io::Write::write_all(encoder, msg)?;
        std::io::Write::flush(encoder)?;
        Ok(std::mem::take(encoder.get_mut()))
    }
}

#[cfg(test)]
mod tests {
    //! T25:
    //! `Pack` alone (a thousand messages, one history), then the client's
    //! streams over loopback: `Client::taking(takes)` (default: nothing,
    //! an older client) decides what goes. The model stream of a client
    //! with `takes.packed` carries `Packed`, a new connection a new
    //! history; a client without it gets the compositor's messages as
    //! they are. Big pictures (`crate::blobs::messages`): in parts to a
    //! client with `takes.parts`, whole as before to one without, and
    //! `Missing` for one over a message's limit, the stream going on.
    //!
    //! The far end reads with zstd's own decoder, one per stream, so these
    //! tests hold the daemon to the wire and not to its own code.

    use super::*;
    use crate::{blobs::tests::brief, client::Client, hub::Event, sound};
    use nova_remote_link::{cert::Identity, quinn, server, Channel, Client as Far, Incoming, Receiver};
    use nova_remote_protocol::{
        blob::{Blob, BlobId},
        hello::{Takes, Welcome},
        scene::{self, Delta},
        surface::BATCH_BYTES,
        wire::{self, MAX_FRAME},
        Answer, Auth, Hello, Peer as Who,
    };
    use std::collections::HashMap;
    use std::io::Write as _;
    use std::time::Duration;
    use tokio::sync::mpsc;

    /// zstd's own reading of one stream.
    struct Reader(zstd::stream::write::Decoder<'static, Vec<u8>>);

    impl Reader {
        fn new() -> Self {
            Self(zstd::stream::write::Decoder::new(Vec::new()).unwrap())
        }

        fn read(&mut self, packed: &[u8]) -> std::io::Result<Vec<u8>> {
            self.0.write_all(packed)?;
            self.0.flush()?;
            Ok(std::mem::take(self.0.get_mut()))
        }
    }

    /// A message of the shell's scene: the same dock, a new serial.
    fn message(serial: usize) -> Vec<u8> {
        let dock: String = (0..60).map(|k| format!("window {k} at ({}, {}) titled «Файл {k}»; ", k * 37 % 1280, k * 53 % 800)).collect();
        format!("{{\"screen\":\"mac\",\"serial\":{serial},\"dock\":\"{dock}\"}}").into_bytes()
    }

    #[test]
    fn thousand_messages_one_context() {
        let (mut pack, mut reader) = (Pack::new(), Reader::new());
        let (mut packed, mut alone) = (0, 0);
        let mut kept = Vec::new();
        for serial in 0..1000 {
            let msg = message(serial);
            let bytes = pack.pack(&msg);
            let got = reader.read(&bytes).unwrap_or_else(|e| panic!("message {serial} does not unpack in the stream's history: {e}"));
            assert!(got == msg, "message {serial} unpacks whole on arrival (flushed at its end): {} bytes of {}", got.len(), msg.len());
            if serial > 0 {
                packed += bytes.len();
                alone += zstd::bulk::compress(&msg, 3).unwrap().len();
            }
            kept.push(bytes);
        }
        assert!(packed * 5 < alone, "with the history 999 messages pack to {packed} bytes, each alone to {alone} in all: one context for the stream");
        assert!(Reader::new().read(&kept[500]).is_err(), "a message of the middle needs the history before it");
    }

    #[test]
    fn a_new_pack_starts_a_history_of_its_own() {
        let mut old = Pack::new();
        for serial in 0..10 {
            old.pack(&message(serial));
        }
        let first = Pack::new().pack(&message(10));
        assert!(Reader::new().read(&first).ok() == Some(message(10)), "the first message of a new stream unpacks in a new decoder");
    }

    // ---- the client's streams over loopback ----

    /// A guard against a hang, not a pace.
    const PATIENCE: Duration = Duration::from_secs(30);

    async fn within<T>(test: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(PATIENCE, test).await.expect("the far end never got it")
    }

    fn welcome() -> Answer {
        Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: "t".into(), server: Who::default() })
    }

    /// A welcomed connection over loopback: the daemon's client of one
    /// that takes `takes` (with its endpoint and its hub's queue, which
    /// must outlive it) and the far end.
    async fn pair(takes: Takes) -> (Client, quinn::Endpoint, mpsc::UnboundedReceiver<Event>, Far) {
        let id = Identity::generate("localhost").unwrap();
        let ep = server::endpoint("127.0.0.1:0".parse().unwrap(), &id).unwrap();
        let addr = ep.local_addr().unwrap();
        let accepting = tokio::spawn(async move {
            let pending = server::hello(ep.accept().await.unwrap()).await.unwrap();
            let peer = pending.answer(welcome()).await.unwrap().expect("welcomed");
            (peer, ep)
        });
        let hello = Hello::new(Auth::Token("tok".into()), Who::default(), vec![]);
        let (answer, far) = Far::connect(addr, &id.fingerprint(), &hello).await.unwrap();
        assert_eq!(answer, welcome());
        let (peer, ep) = accepting.await.unwrap();
        let (events, hub) = mpsc::unbounded_channel();
        // No sound: the far end hears no format.
        let client = Client::start(peer, 1, "test".into(), &[], &sound::Source::PwRecord, events).taking(takes);
        (client, ep, hub, far)
    }

    /// The far end's stream of `channel`, as the daemon opened it.
    async fn stream(far: &Far, channel: Channel) -> Incoming {
        let mut others = HashMap::new();
        loop {
            let incoming = far.accept().await.unwrap();
            if incoming.channel == channel {
                return incoming;
            }
            others.insert(incoming.channel, incoming);
        }
    }

    /// `scene::ToClient::Frame` as the compositor writes it, built through
    /// its wire form so that fields added later with defaults do not touch
    /// these tests.
    fn frame_cbor(serial: u64) -> Vec<u8> {
        #[derive(serde::Serialize)]
        struct Frame {
            screen: String,
            serial: u64,
            size: (f32, f32),
            wall: Option<()>,
            prims: Delta,
        }
        #[derive(serde::Serialize)]
        enum Msg {
            Frame(Frame),
        }
        wire::encode(&Msg::Frame(Frame { screen: "mac".repeat(200), serial, size: (1280.0, 800.0), wall: None, prims: Delta::whole(&[]) })).unwrap()
    }

    /// The daemon passes `n` frames of the compositor to a client that
    /// takes `takes`; what the far end reads on the model stream.
    async fn models(takes: Takes, n: u64) -> Vec<scene::ToClient> {
        let (client, _ep, _hub, far) = pair(takes).await;
        for serial in 1..=n {
            client.model(frame_cbor(serial));
        }
        let mut recv = stream(&far, Channel::Model).await.recv;
        let mut got = Vec::new();
        for _ in 0..n {
            got.push(recv.next::<scene::ToClient>().await.unwrap().expect("the model stream ended early"));
        }
        far.close().await;
        got
    }

    /// What the far end unpacks of `got` with one decoder for the stream.
    fn unpacked(got: &[scene::ToClient]) -> Vec<Vec<u8>> {
        let mut reader = Reader::new();
        got.iter()
            .enumerate()
            .map(|(n, msg)| match msg {
                scene::ToClient::Packed(bytes) => reader.read(bytes).unwrap_or_else(|e| panic!("message {n} does not unpack in the stream's history: {e}")),
                scene::ToClient::Frame(f) => panic!("message {n} is a plain frame {}, not Packed, to a client that takes packed", f.serial),
            })
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packed_model_only_to_a_client_that_takes_it() {
        let packed = within(models(Takes { packed: true, parts: true }, 50)).await;
        let unpacked = unpacked(&packed);
        for (serial, msg) in (1..).zip(&unpacked) {
            assert!(*msg == frame_cbor(serial), "message {serial}: the compositor's bytes as it wrote them");
        }
        let (on_wire, plain) = packed[1..].iter().zip(1..).fold((0, 0), |(w, p), (msg, serial)| match msg {
            scene::ToClient::Packed(b) => (w + b.len(), p + frame_cbor(serial + 1).len()),
            _ => (w, p),
        });
        assert!(on_wire * 5 < plain, "the frames after the first: {on_wire} bytes packed for {plain}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_older_client_gets_the_model_as_before() {
        // Guard: a client without `takes.packed` reads the compositor's
        // frames as they came.
        for takes in [Takes::default(), Takes { packed: false, parts: true }] {
            let got = within(models(takes, 5)).await;
            for (serial, msg) in (1..).zip(&got) {
                assert_eq!(*msg, wire::decode::<scene::ToClient>(&frame_cbor(serial)).unwrap(), "{takes:?}: frame {serial} as it came");
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn new_connection_new_context() {
        let first = within(models(Takes { packed: true, parts: false }, 20)).await;
        unpacked(&first);
        // The next client, of the same daemon: its far end has a new
        // decoder, and the daemon's history of the client before must not
        // reach it.
        let second = within(models(Takes { packed: true, parts: false }, 3)).await;
        let unpacked = unpacked(&second);
        assert!(unpacked[0] == frame_cbor(1), "the first message of a new connection unpacks in a new history");
        let size = |m: &scene::ToClient| match m {
            scene::ToClient::Packed(b) => b.len(),
            _ => 0,
        };
        assert_eq!(size(&second[0]), size(&first[0]), "and is as big as the first of the connection before: nothing of its history");
    }

    // ---- big pictures over loopback ----

    /// A 4K screenshot: 3840×2160 at 4 bytes, 33 MB.
    fn shot() -> Vec<u8> {
        (0..3840 * 2160 * 4).map(|i: usize| (i / 4096 % 251) as u8).collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn parts_reach_a_client_that_joins_them() {
        within(async {
            let (client, _ep, _hub, far) = pair(Takes { packed: true, parts: true }).await;
            let whole = shot();
            let id = BlobId::of(&whole);
            client.blob(Blob::Bytes { id, bytes: whole.clone() });
            let mut recv = stream(&far, Channel::Blobs).await.recv;
            let mut joined = Vec::new();
            let mut next = 0;
            loop {
                match recv.next::<Blob>().await {
                    Ok(Some(Blob::Part { hash, part, of, bytes })) => {
                        assert_eq!((hash, part), (id, next), "the parts in their order, named by the whole");
                        joined.extend(zstd::bulk::decompress(&bytes, BATCH_BYTES).expect("a part is one zstd frame of at most BATCH_BYTES"));
                        next += 1;
                        if next == of {
                            break;
                        }
                    }
                    other => panic!("part {next} of a 33 MB picture: {:?}", other.map(|b| b.as_ref().map(brief))),
                }
            }
            assert!(joined == whole, "the parts joined are the picture: {} bytes of {}", joined.len(), whole.len());
            far.close().await;
        })
        .await;
    }

    /// The next message of the far end's picture stream, as a line.
    async fn next(recv: &mut Receiver) -> Result<Option<String>, String> {
        recv.next::<Blob>().await.map(|b| b.as_ref().map(brief)).map_err(|e| e.to_string())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_older_clients_pictures_go_on_past_one_over_the_limit() {
        within(async {
            let (client, _ep, _hub, far) = pair(Takes::default()).await;
            let big = vec![0x42; BATCH_BYTES * 2];
            let over = vec![0x43; MAX_FRAME + 1];
            let small = vec![0x44; 256];
            let ids = [BlobId::of(&big), BlobId::of(&over), BlobId::of(&small)];
            client.blob(Blob::Bytes { id: ids[0], bytes: big.clone() });
            client.blob(Blob::Bytes { id: ids[1], bytes: over });
            client.blob(Blob::Bytes { id: ids[2], bytes: small.clone() });
            let mut recv = stream(&far, Channel::Blobs).await.recv;
            assert_eq!(next(&mut recv).await, Ok(Some(brief(&Blob::Bytes { id: ids[0], bytes: big }))), "8 MiB whole, as before: it fits a message");
            assert_eq!(next(&mut recv).await, Ok(Some(brief(&Blob::Missing(ids[1])))), "over 16 MiB it cannot go whole: the client draws without it");
            assert_eq!(next(&mut recv).await, Ok(Some(brief(&Blob::Bytes { id: ids[2], bytes: small }))), "and the stream goes on");
            far.close().await;
        })
        .await;
    }
}
