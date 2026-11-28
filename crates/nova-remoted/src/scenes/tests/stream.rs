// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T44 over loopback: a scene window's stream as the client reads it.

use super::*;

// ---- over loopback: the window's stream as the client reads it ----

/// A guard against a hang, not a pace.
const PATIENCE: Duration = Duration::from_secs(30);

async fn within<T>(test: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(PATIENCE, test).await.expect("the far end never got it")
}

fn welcome() -> Answer {
    Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: "t".into(), server: Who::default() })
}

/// A welcomed connection over loopback: the daemon's client of one that
/// takes `takes` (with its endpoint and its hub's queue, which must outlive
/// it) and the far end.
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
    let client = Client::start(peer, 1, "test".into(), &[], &sound::Source::PwRecord, events).taking(takes);
    (client, ep, hub, far)
}

/// Accept the far end's streams until `channel`'s is among them.
async fn until(far: &Far, streams: &mut HashMap<Channel, Incoming>, channel: Channel) -> Incoming {
    while !streams.contains_key(&channel) {
        let incoming = far.accept().await.unwrap();
        streams.insert(incoming.channel, incoming);
    }
    streams.remove(&channel).unwrap()
}

fn update(id: SurfaceId, serial: u64) -> surface::ToClient {
    surface::ToClient::Update(SurfaceUpdate { id, serial, tiles: Vec::new(), done: true, at_us: 0 })
}

fn app_frame(id: SurfaceId, serial: u64, epoch: u64, body: AppBody) -> AppFrame {
    AppFrame { id, serial, epoch, at_us: 0, size: (640.0, 480.0), scale: 2.0, motion: true, body, hints: None, done: true }
}

/// On a window's stream a message of one kind with a serial below the
/// last of the other kind sent is dropped: the pixels of commit 4,
/// encoded late, after the scene frame of commit 5; the scene frame of
/// commit 5 again after the pixels of commit 6.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn late_pixels_after_scene_dropped() {
    within(async {
        let (mut client, _ep, _hub, far) = pair(Takes::default()).await;
        client.surface(W, surface::ToClient::Size { id: W, width: 640, height: 480, scale: 2.0 });
        client.surface(W, update(W, 3));
        client.scene(W, surface::ToClient::Scene(app_frame(W, 5, 1, AppBody::Whole(vec![Lenient::Known(text("a"))]))), 18);
        client.surface(W, update(W, 4));
        client.surface(W, update(W, 6));
        client.scene(W, surface::ToClient::Scene(app_frame(W, 5, 1, AppBody::Whole(vec![Lenient::Known(text("b"))]))), 18);
        client.surface(W, surface::ToClient::Gone { id: W });
        let mut recv = until(&far, &mut HashMap::new(), Channel::Surface(W)).await.recv;
        let mut got = Vec::new();
        while let Some(msg) = recv.next::<surface::ToClient>().await.unwrap() {
            got.push(match msg {
                surface::ToClient::Size { .. } => "Size".to_string(),
                surface::ToClient::Update(u) => format!("Update {}", u.serial),
                surface::ToClient::Scene(f) => format!("Scene {}", f.serial),
                surface::ToClient::Gone { .. } => "Gone".to_string(),
            });
        }
        assert_eq!(got, ["Size", "Update 3", "Scene 5", "Update 6", "Gone"], "the late pixels of 4 and the late scene of 5 dropped");
        far.close().await;
    })
    .await;
}

/// zstd's own reading of one stream.
struct Reader(zstd::stream::write::Decoder<'static, Vec<u8>>);

impl Reader {
    fn new() -> Self {
        Self(zstd::stream::write::Decoder::new(Vec::new()).unwrap())
    }

    fn read(&mut self, packed: &[u8]) -> std::io::Result<Vec<u8>> {
        use std::io::Write as _;
        self.0.write_all(packed)?;
        self.0.flush()?;
        Ok(std::mem::take(self.0.get_mut()))
    }
}

/// A CBOR byte string.
struct Bytes(Vec<u8>);

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visit;
        impl serde::de::Visitor<'_> for Visit {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a byte string")
            }
            fn visit_bytes<E>(self, v: &[u8]) -> Result<Vec<u8>, E> {
                Ok(v.to_vec())
            }
            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Vec<u8>, E> {
                Ok(v)
            }
        }
        d.deserialize_byte_buf(Visit).map(Bytes)
    }
}

/// A scene frame as a client that takes `packed` reads it: its body is
/// `Packed(bytes)`, the next bytes of the window stream's zstd frame, which
/// unpack to the CBOR of the body (`AppBody::Whole` or `Delta`); the rest
/// of the frame as it is.
#[derive(Deserialize)]
enum PackedMsg {
    Scene(PackedFrame),
    Update(serde::de::IgnoredAny),
    Gone {},
}

#[derive(Deserialize)]
struct PackedFrame {
    id: SurfaceId,
    serial: u64,
    body: PackedBody,
}

#[derive(Deserialize)]
enum PackedBody {
    Packed(Bytes),
}

fn files(serial: u64) -> AppBody {
    let rows = (0..50).map(|k| Lenient::Known(text(&format!("Файл {k} изменён в {serial}:00, 4 КБ"))));
    AppBody::Whole(rows.collect())
}

fn delta(serial: u64) -> AppBody {
    AppBody::Delta(Delta { front: 10, back: 30, middle: vec![Lenient::Known(text(&format!("Файл 10 изменён в {serial}:30")))] })
}

/// (4) The body of a scene frame goes packed with zstd, with a history of
/// its own for each window's stream, to a client that takes `packed`. A
/// scene frame the stream's barrier drops (below the pixels sent after
/// it) is never packed: the frame after it unpacks in the same history.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scenes_frame_body_packed_per_window_stream() {
    within(async {
        let (mut client, _ep, _hub, far) = pair(Takes { packed: true, parts: true }).await;
        let (a, b) = (SurfaceId(1), SurfaceId(2));
        let said = [(a, 1, files(1)), (b, 1, files(1)), (a, 2, delta(2)), (b, 2, delta(2)), (a, 3, delta(3))];
        for (id, serial, body) in &said {
            client.scene(*id, surface::ToClient::Scene(app_frame(*id, *serial, 1, body.clone())), 18);
        }
        // A: pixels of commit 10, a late scene frame of 2, the scene again at 11.
        client.surface(a, update(a, 10));
        client.scene(a, surface::ToClient::Scene(app_frame(a, 2, 1, delta(2))), 18);
        client.scene(a, surface::ToClient::Scene(app_frame(a, 11, 2, files(11))), 18);
        client.surface(a, surface::ToClient::Gone { id: a });
        client.surface(b, surface::ToClient::Gone { id: b });
        let mut streams = HashMap::new();
        for id in [a, b] {
            let mut want: Vec<(u64, AppBody)> = said.iter().filter(|(to, ..)| *to == id).map(|(_, s, body)| (*s, body.clone())).collect();
            if id == a {
                want.push((11, files(11)));
            }
            let mut recv = until(&far, &mut streams, Channel::Surface(id)).await.recv;
            let mut reader = Reader::new();
            let (mut packed, mut pixels) = (Vec::new(), 0);
            loop {
                let msg = recv.next::<PackedMsg>().await.unwrap_or_else(|e| panic!("{id:?} after {} frames: a frame whose body is Packed(bytes): {e}", packed.len()));
                let frame = match msg {
                    Some(PackedMsg::Scene(frame)) => frame,
                    Some(PackedMsg::Update(_)) => {
                        pixels += 1;
                        continue;
                    }
                    Some(PackedMsg::Gone {}) => break,
                    None => panic!("{id:?}: the stream ended before Gone"),
                };
                let Some((serial, body)) = want.get(packed.len()) else { panic!("{id:?}: frame {} past those sent", frame.serial) };
                assert_eq!((frame.id, frame.serial), (id, *serial), "{id:?}: the frames sent, the late one dropped");
                let PackedBody::Packed(Bytes(bytes)) = frame.body;
                let cbor = reader.read(&bytes).unwrap_or_else(|e| panic!("{id:?} frame {serial} does not unpack in its stream's history: {e}"));
                assert_eq!(wire::decode::<AppBody>(&cbor).unwrap(), *body, "{id:?} frame {serial}: the body as it was");
                packed.push(bytes);
            }
            assert_eq!(packed.len(), want.len(), "{id:?}: every frame sent");
            assert_eq!(pixels, usize::from(id == a), "{id:?}: its pixels, not packed");
            assert!(Reader::new().read(&packed[1]).is_err(), "{id:?}: the second frame needs the history of its own stream");
        }
        far.close().await;
    })
    .await;
}

/// A client that does not take `packed` reads the scene frame as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scenes_frame_plain_to_a_client_without_packed() {
    within(async {
        let (mut client, _ep, _hub, far) = pair(Takes::default()).await;
        let frames = [app_frame(W, 1, 1, files(1)), app_frame(W, 2, 1, delta(2))];
        for frame in &frames {
            client.scene(W, surface::ToClient::Scene(frame.clone()), 18);
        }
        let mut recv = until(&far, &mut HashMap::new(), Channel::Surface(W)).await.recv;
        for frame in &frames {
            let got = recv.next::<surface::ToClient>().await.unwrap().expect("the frame");
            assert_eq!(got, surface::ToClient::Scene(frame.clone()), "frame {} as it is", frame.serial);
        }
        far.close().await;
    })
    .await;
}
