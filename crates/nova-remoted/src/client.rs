// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A welcomed client's channels as tasks: each stream the server writes
//! has a task and a queue, so a slow stream (a big window on a slow link)
//! never holds the hub or another stream; each stream it reads has a task
//! that turns what arrives into [`Event::Client`].
//!
//! The queues are unbounded on purpose and bounded by the protocol: a
//! window commits only as far as the daemon's pace allows it (frames and
//! bytes in flight, see `pace`),
//! the model its next frame only after the client showed the last one, and
//! blobs only what the client asked for.

use crate::{
    blobs,
    hub::Event,
    pack::Pack,
    sound::{self, Capture, Chunk},
};
use nova_remote_link::{quinn, Channel, Peer, Receiver, Sender};
use nova_remote_protocol::{
    audio,
    blob::{Blob, BlobId, Want},
    control::{ClientControl, ServerControl},
    hello::Takes,
    scene,
    surface::{self, SurfaceId},
    scene::Lenient,
    wire, Input, PointerMotion,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::{Duration, Instant},
};
use tokio::sync::{
    broadcast,
    mpsc::{self, UnboundedSender},
};

/// How often at most the sound's dropped chunks are logged.
const SUMMARY: Duration = Duration::from_secs(5);

/// What a client said, for the hub.
#[derive(Debug)]
pub enum FromClient {
    Control(ClientControl),
    Input(Input),
    Pointer(PointerMotion),
    Surface(surface::ToServer),
    /// CBOR of a `scene::ToServer`.
    Model(Vec<u8>),
    Want(Vec<BlobId>),
    /// The connection is gone, and why.
    Lost(String),
}

/// The hub's handle on the client of `generation`.
pub struct Client {
    pub generation: u64,
    pub host: String,
    conn: quinn::Connection,
    control: UnboundedSender<ServerControl>,
    model: UnboundedSender<(Takes, Vec<u8>)>,
    blobs: UnboundedSender<(Takes, Blob)>,
    /// What the client takes beyond the plain messages ([`Client::taking`]).
    takes: Takes,
    surfaces: HashMap<SurfaceId, UnboundedSender<Out>>,
    events: UnboundedSender<Event>,
    /// The capture of a client that hears the sound; dropped with the
    /// client, or by the writer when the client closes the stream.
    #[expect(dead_code, reason = "held for its drop, which stops the capture")]
    sound: Arc<Mutex<Option<Capture>>>,
}

impl Client {
    /// Start the tasks of a welcomed client; the sound of `source` if it
    /// `hears` a format the server can produce ([`sound::pick`]). On the hub's thread, which lives as long as the daemon
    /// (a capture's process dies with the thread that started it).
    pub fn start(
        peer: Peer,
        generation: u64,
        host: String,
        hears: &[Lenient<audio::Format>],
        source: &sound::Source,
        events: UnboundedSender<Event>,
    ) -> Self {
        let Peer { conn, control: (control_out, control_in) } = peer;
        let tell = move |events: &UnboundedSender<Event>, what: FromClient| events.send(Event::Client(generation, what)).is_ok();

        let (control, rx) = mpsc::unbounded_channel();
        tokio::spawn(write_control(control_out, rx, conn.clone()));
        let ev = events.clone();
        tokio::spawn(async move {
            // The control channel's end is the client's: it left or its
            // connection is gone.
            let why = read(control_in, |msg: ClientControl| tell(&ev, FromClient::Control(msg))).await;
            tell(&ev, FromClient::Lost(why));
        });

        // Input arrives on a stream the client opens.
        let (ev, c) = (events.clone(), conn.clone());
        tokio::spawn(async move {
            loop {
                match nova_remote_link::stream::accept(&c).await {
                    Ok(incoming) if incoming.channel == Channel::Input => {
                        let ev2 = ev.clone();
                        tokio::spawn(read(incoming.recv, move |msg: Input| tell(&ev2, FromClient::Input(msg))));
                    }
                    Ok(incoming) => tracing::debug!(channel = ?incoming.channel, "remote: a client opened a channel it should not"),
                    Err(err) => {
                        tell(&ev, FromClient::Lost(err.to_string()));
                        return;
                    }
                }
            }
        });
        let (ev, c) = (events.clone(), conn.clone());
        tokio::spawn(async move {
            loop {
                match c.read_datagram().await {
                    Ok(bytes) => match wire::decode::<PointerMotion>(&bytes) {
                        Ok(motion) => {
                            if !tell(&ev, FromClient::Pointer(motion)) {
                                return;
                            }
                        }
                        Err(err) => tracing::debug!(%err, "remote: skipped a pointer datagram"),
                    },
                    // The control reader reports the loss.
                    Err(_) => return,
                }
            }
        });

        // The model stream's own zstd history: one per connection.
        let (model, rx) = mpsc::unbounded_channel::<(Takes, Vec<u8>)>();
        let ev = events.clone();
        let mut pack = Pack::new();
        tokio::spawn(stream_out(conn.clone(), Channel::Model, rx, move |recv| {
            let ev2 = ev;
            read(recv, move |msg: scene::ToServer| wire::encode(&msg).is_ok_and(|b| tell(&ev2, FromClient::Model(b))))
        }, move |send, (takes, body): (Takes, Vec<u8>)| {
            let packed = takes.packed.then(|| scene::ToClient::Packed(pack.pack(&body)));
            Box::pin(async move {
                match packed {
                    Some(msg) => send.send(&msg).await,
                    None => send.send_encoded(&body).await,
                }
            })
        }));

        let (blobs, rx) = mpsc::unbounded_channel::<(Takes, Blob)>();
        let ev = events.clone();
        tokio::spawn(stream_out(conn.clone(), Channel::Blobs, rx, move |recv| {
            let ev2 = ev;
            read(recv, move |Want::Blobs(ids): Want| tell(&ev2, FromClient::Want(ids)))
        }, |send, (takes, blob): (Takes, Blob)| Box::pin(async move {
            // A big picture is cut and packed off the runtime's threads.
            let msgs = match blob {
                Blob::Bytes { id, bytes } => tokio::task::spawn_blocking(move || blobs::messages(takes, id, bytes)).await.unwrap_or_else(|err| {
                    tracing::error!(?id, %err, "remote: cutting a picture failed; the client draws without it");
                    vec![Blob::Missing(id)]
                }),
                other => vec![other],
            };
            for msg in &msgs {
                send.send(msg).await?;
            }
            Ok(())
        })));

        let sound = Arc::new(Mutex::new(None));
        if let Some(format) = sound::pick(hears) {
            if let Some((capture, chunks)) = Capture::start(source, format) {
                *sound.lock().unwrap_or_else(PoisonError::into_inner) = Some(capture);
                tokio::spawn(write_sound(conn.clone(), format, chunks, Arc::downgrade(&sound)));
            }
        }

        Self { generation, host, conn, control, model, blobs, takes: Takes::default(), surfaces: HashMap::new(), events, sound }
    }

    /// What the client takes beyond the plain messages, as its hello said
    /// (`Peer.takes`): `Packed` on the model stream ([`crate::pack`]),
    /// pictures over `BATCH_BYTES` in parts ([`crate::blobs::messages`]).
    /// Without it, nothing: an older client gets what it got before.
    /// Before the first [`Client::model`] and [`Client::blob`].
    pub fn taking(self, takes: Takes) -> Self {
        Self { takes, ..self }
    }

    pub fn control(&self, msg: ServerControl) {
        let _ = self.control.send(msg);
    }

    pub fn model(&self, cbor: Vec<u8>) {
        let _ = self.model.send((self.takes, cbor));
    }

    pub fn blob(&self, blob: Blob) {
        let _ = self.blobs.send((self.takes, blob));
    }

    /// Send to a window's stream, opening it with the first message.
    pub fn surface(&mut self, id: SurfaceId, msg: surface::ToClient) {
        self.window(id, Out { msg, priority: None });
    }

    /// A scene window's message (`surface::ToClient::Scene`) on its stream,
    /// in order with its pixels, the stream's priority set to `priority`
    /// before it is written (`scenes::Do::Client`). On the stream a
    /// message of one kind (pixels, scene) with a serial below the last of
    /// the other kind sent is dropped; the frame's body goes packed with
    /// the stream's own zstd history to a client that `takes.packed`.
    pub fn scene(&mut self, id: SurfaceId, msg: surface::ToClient, priority: i32) {
        self.window(id, Out { msg, priority: Some(priority) });
    }

    fn window(&mut self, id: SurfaceId, out: Out) {
        let (generation, takes) = (self.generation, self.takes);
        let tx = self.surfaces.entry(id).or_insert_with(|| {
            let (tx, rx) = mpsc::unbounded_channel::<Out>();
            let ev = self.events.clone();
            let mut stream = Stream::new(Channel::Surface(id).priority(), takes);
            tokio::spawn(stream_out(self.conn.clone(), Channel::Surface(id), rx, move |recv| {
                let ev2 = ev;
                read(recv, move |msg: surface::ToServer| ev2.send(Event::Client(generation, FromClient::Surface(msg))).is_ok())
            }, move |send, out: Out| {
                let msg = stream.next(send, out);
                Box::pin(async move {
                    match msg {
                        Some(msg) => send.send(&msg).await,
                        None => Ok(()),
                    }
                })
            }));
            tx
        });
        let gone = matches!(out.msg, surface::ToClient::Gone { .. });
        let _ = tx.send(out);
        if gone {
            // Dropping the queue finishes the stream after the goodbye.
            self.surfaces.remove(&id);
        }
    }
}

/// A message for a window's stream: a scene frame comes with the priority
/// it is written at, the window's pixels with none (the pixels' own).
struct Out {
    msg: surface::ToClient,
    priority: Option<i32>,
}

/// What a window's stream writer keeps: the barrier between its pixels and
/// its scene, its priority, and its zstd history.
struct Stream {
    /// The highest serial sent of the pixels, of the scene.
    pixels: u64,
    scene: u64,
    /// The pixels' priority (`Channel::Surface`), and the stream's now.
    base: i32,
    priority: i32,
    takes: Takes,
    pack: Pack,
}

impl Stream {
    fn new(base: i32, takes: Takes) -> Self {
        Self { pixels: 0, scene: 0, base, priority: base, takes, pack: Pack::new() }
    }

    /// `out` as it goes on the stream `send`, its priority set first;
    /// `None` when the barrier drops it (a kind's serial below the other
    /// kind's last one: encoded or laid out late, after the switch).
    fn next(&mut self, send: &Sender, out: Out) -> Option<surface::ToClient> {
        let Out { msg, priority } = out;
        let msg = match msg {
            surface::ToClient::Update(update) => {
                if update.serial < self.scene {
                    let why = "remote: a window's pixels after its scene of a later commit; dropped";
                    tracing::debug!(id = update.id.0, serial = update.serial, scene = self.scene, "{why}");
                    return None;
                }
                self.pixels = self.pixels.max(update.serial);
                self.set(send, self.base);
                surface::ToClient::Update(update)
            }
            surface::ToClient::Scene(mut frame) => {
                if frame.serial < self.pixels {
                    let why = "remote: a scene frame after the window's pixels of a later commit; dropped";
                    tracing::debug!(id = frame.id.0, serial = frame.serial, pixels = self.pixels, "{why}");
                    return None;
                }
                self.scene = self.scene.max(frame.serial);
                self.set(send, priority.unwrap_or(self.base));
                if self.takes.packed {
                    match wire::encode(&frame.body) {
                        Ok(cbor) => frame.body = surface::AppBody::Packed(self.pack.pack(&cbor)),
                        Err(err) => {
                            tracing::warn!(id = frame.id.0, serial = frame.serial, %err, "remote: a scene frame's body does not encode; dropped");
                            return None;
                        }
                    }
                }
                surface::ToClient::Scene(frame)
            }
            other => other,
        };
        Some(msg)
    }

    fn set(&mut self, send: &Sender, priority: i32) {
        if self.priority != priority {
            send.set_priority(priority);
            self.priority = priority;
        }
    }
}

/// Write the control channel; after a goodbye, wait until the client has
/// it, then close the connection.
async fn write_control(mut send: Sender, mut rx: mpsc::UnboundedReceiver<ServerControl>, conn: quinn::Connection) {
    while let Some(msg) = rx.recv().await {
        let bye = matches!(msg, ServerControl::Bye(_));
        if send.send(&msg).await.is_err() {
            return;
        }
        if bye {
            send.close().await;
            conn.close(0u32.into(), b"bye");
            return;
        }
    }
}

/// Write the sound's chunks, all in `format`, to the `Audio` stream until the capture ends
/// (then finish it) or the client stops reading it (then stop the capture).
async fn write_sound(conn: quinn::Connection, format: audio::Format, mut chunks: broadcast::Receiver<Chunk>, capture: Weak<Mutex<Option<Capture>>>) {
    let mut send = match nova_remote_link::stream::open_uni(&conn, Channel::Audio).await {
        Ok(send) => send,
        Err(err) => {
            tracing::debug!(%err, "remote: could not open the sound's channel");
            return;
        }
    };
    let (mut sent, mut dropped, mut untold, mut told) = (0u64, 0u64, 0u64, Instant::now());
    loop {
        let next = tokio::select! {
            next = chunks.recv() => next,
            // The client is gone; the hub drops the capture.
            _ = conn.closed() => return,
        };
        match next {
            Ok(Chunk { seq, data }) => {
                if let Err(err) = send.send(&audio::ToClient::Chunk { seq, format, data }).await {
                    if conn.close_reason().is_none() {
                        tracing::warn!(%err, sent, dropped, "remote: the client closed the sound's channel; stopping the capture");
                    } else {
                        tracing::debug!(%err, sent, dropped, "remote: the sound's channel closed");
                    }
                    if let Some(capture) = capture.upgrade() {
                        capture.lock().unwrap_or_else(PoisonError::into_inner).take();
                    }
                    return;
                }
                sent += 1;
            }
            // Not an end: the network is behind, the oldest chunks went.
            Err(broadcast::error::RecvError::Lagged(n)) => {
                (dropped, untold) = (dropped + n, untold + n);
                if told.elapsed() >= SUMMARY {
                    tracing::debug!(dropped = untold, over = ?told.elapsed(), "remote: the network is behind the sound, chunks dropped");
                    (untold, told) = (0, Instant::now());
                }
            }
            Err(broadcast::error::RecvError::Closed) => {
                tracing::info!(sent, dropped, "remote: the sound ended, its channel finished");
                send.finish();
                return;
            }
        }
    }
}

type Write<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), nova_remote_link::Error>> + Send + 'a>>;

/// Open `channel`, start its reader, and write what the queue brings.
async fn stream_out<T, R, F>(
    conn: quinn::Connection,
    channel: Channel,
    mut rx: mpsc::UnboundedReceiver<T>,
    reader: impl FnOnce(Receiver) -> R + Send + 'static,
    mut write: F,
)
where
    T: Send + 'static,
    R: std::future::Future<Output = String> + Send + 'static,
    F: for<'a> FnMut(&'a mut Sender, T) -> Write<'a>,
{
    let (mut send, recv) = match nova_remote_link::stream::open_bi(&conn, channel).await {
        Ok(halves) => halves,
        Err(err) => {
            tracing::debug!(?channel, %err, "remote: could not open a channel");
            return;
        }
    };
    tokio::spawn(async move {
        reader(recv).await;
    });
    while let Some(msg) = rx.recv().await {
        if let Err(err) = write(&mut send, msg).await {
            tracing::debug!(?channel, %err, "remote: a channel closed");
            return;
        }
    }
    send.finish();
}

/// Read messages of one kind until the stream ends or `take` says the
/// hub is gone; why it ended.
async fn read<T: serde::de::DeserializeOwned>(mut recv: Receiver, mut take: impl FnMut(T) -> bool) -> String {
    loop {
        match recv.next::<T>().await {
            Ok(Some(msg)) => {
                if !take(msg) {
                    return "the hub stopped".into();
                }
            }
            Ok(None) => return "the client closed the channel".into(),
            Err(err) => return err.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    //! The client's streams as the daemon opens them, over loopback: each
    //! gets its channel's priority, so the interface goes before windows'
    //! pixels and pixels before pictures.
    //!
    //! A race (as in `nova-remote-link`'s stream tests): the far end
    //! reaches the daemon through a slow link (a relay that lets the
    //! server's packets through at `RATE` and drops what overflows its small
    //! queue, as a router does), so what the daemon has to send waits at the
    //! server, where priorities order it. The lower stream floods the link
    //! and, once it is under way, the higher one sends a burst smaller than
    //! its flow-control window. The bytes the far end's connection receives
    //! from the burst's first message to its last are counted: with strict
    //! priority they are the burst and little else; streams taking turns
    //! carry as much of the flood again.
    //!
    //! A race runs on one thread (`#[tokio::test]`, current-thread): the
    //! daemon, the link, the far end's connection and both of its readers.
    //! The far end then reads in the order its connection takes the
    //! datagrams in, whatever the machine's load: a thread held up holds
    //! them all. On a runtime of several threads the flood's reader went on
    //! while the burst's thread was held, read the whole flood and failed a
    //! race the wire had won (#1157).

    use super::*;
    use nova_remote_link::{cert::Identity, server, Client as Far, Incoming};
    use nova_remote_protocol::{
        hello::Welcome,
        surface::{Encoding, Rect, Tile},
        Answer, Auth, Hello, Peer as Who,
    };
    use std::{
        net::SocketAddr,
        sync::atomic::{AtomicU64, Ordering},
    };
    use tokio::{net::UdpSocket, sync::oneshot, time::Instant};

    /// One message: a piece of a big window's frame.
    const PIECE: usize = 64 << 10;
    /// What the lower stream has to say: far more than goes during the race.
    const FLOOD: usize = 4 << 20;
    /// The flood read before the burst starts: it is under way by then.
    const AHEAD: u64 = (1 << 20) / PIECE as u64;
    /// What the higher stream says while the lower one floods: under its
    /// flow-control window (quinn's default, 1.25 MB), so none of it waits
    /// for the far end to read.
    const BURST: usize = 1 << 20;
    /// The slow link's speed, bytes a second: a race takes a fraction of a
    /// second.
    const RATE: f64 = 16e6;
    /// Packets the slow link holds before it drops: about 40 KB.
    const QUEUE: usize = 32;
    /// What the slow link sends without waiting: the timer's grain.
    const TICK: Duration = Duration::from_millis(2);
    /// A guard against a hang, not a pace.
    const PATIENCE: Duration = Duration::from_secs(60);

    /// What the daemon sends on one channel.
    #[derive(Clone, Copy)]
    enum Kind {
        Model,
        Pixels(SurfaceId),
        Pictures,
        /// T44: a scene window, every frame at the scene's 18.
        Scene(SurfaceId),
        /// T44: a scene window's frame at 18, then whole frames at 10.
        SceneLow(SurfaceId),
    }

    impl Kind {
        fn channel(self) -> Channel {
            match self {
                Kind::Model => Channel::Model,
                Kind::Pixels(id) | Kind::Scene(id) | Kind::SceneLow(id) => Channel::Surface(id),
                Kind::Pictures => Channel::Blobs,
            }
        }

        /// Queue the `n`th message of `PIECE` bytes on the client's stream.
        fn put(self, client: &mut Client, n: u64) {
            match self {
                Kind::Model => client.model(wire::encode(&"m".repeat(PIECE)).unwrap()),
                Kind::Pixels(id) => client.surface(id, pixels(id, n)),
                Kind::Pictures => client.blob(Blob::Bytes { id: BlobId([n as u8; 32]), bytes: vec![0xb1; PIECE] }),
                Kind::Scene(id) => client.scene(id, scene(id, n), 18),
                Kind::SceneLow(id) => client.scene(id, scene(id, n), if n == 0 { 18 } else { 10 }),
            }
        }
    }

    /// A window's update carrying `PIECE` bytes of pixels. Built through
    /// its wire form, so that fields added later with defaults do not touch
    /// this test.
    fn pixels(id: SurfaceId, serial: u64) -> surface::ToClient {
        #[derive(serde::Serialize)]
        struct Update {
            id: SurfaceId,
            serial: u64,
            tiles: Vec<Tile>,
            done: bool,
        }
        let tile = Tile::Pixels { rect: Rect::new(0, 0, 128, 128), encoding: Encoding::Raw, data: vec![0x5a; PIECE] };
        let cbor = wire::encode(&Update { id, serial, tiles: vec![tile], done: true }).unwrap();
        surface::ToClient::Update(wire::decode(&cbor).unwrap())
    }

    /// A scene window's frame of `PIECE` bytes in one byte string (a
    /// packed body, which goes as it is to a client that does not take
    /// packed): cheap to write and to read, as the pixels are. T44e: a body
    /// of `PIECE` placeholders is as many CBOR items to encode and to parse,
    /// and under load that work, not the priorities, set the pace of a race.
    fn scene(id: SurfaceId, serial: u64) -> surface::ToClient {
        let body = surface::AppBody::Packed(vec![0; PIECE]);
        let frame = surface::AppFrame { id, serial, epoch: 1, at_us: 0, size: (640.0, 480.0), scale: 2.0, motion: true, body, hints: None, done: true };
        surface::ToClient::Scene(frame)
    }

    fn welcome() -> Answer {
        Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: "t".into(), server: Who::default() })
    }

    /// A link from the far end to `server` that lets the server's packets
    /// through at `RATE` and drops what overflows `QUEUE`; the far end's
    /// pass as they are. Its address, for the far end.
    async fn slow_link(server: SocketAddr) -> SocketAddr {
        let outer = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let inner = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        inner.connect(server).await.unwrap();
        let addr = outer.local_addr().unwrap();
        let far = Arc::new(Mutex::new(None::<SocketAddr>));
        let (up_out, up_in, up_far) = (outer.clone(), inner.clone(), far.clone());
        tokio::spawn(async move {
            let mut buf = vec![0; 1 << 16];
            while let Ok((n, from)) = up_out.recv_from(&mut buf).await {
                *up_far.lock().unwrap() = Some(from);
                let _ = up_in.send(&buf[..n]).await;
            }
        });
        let (queue, mut queued) = mpsc::channel::<Vec<u8>>(QUEUE);
        tokio::spawn(async move {
            let mut buf = vec![0; 1 << 16];
            while let Ok(n) = inner.recv(&mut buf).await {
                // A full queue drops the packet.
                let _ = queue.try_send(buf[..n].to_vec());
            }
        });
        tokio::spawn(async move {
            let mut free = Instant::now();
            while let Some(packet) = queued.recv().await {
                free = free.max(Instant::now()) + Duration::from_secs_f64(packet.len() as f64 / RATE);
                // A timer is a millisecond coarse: packets due within one
                // go now, the rest after a sleep.
                if free > Instant::now() + TICK {
                    tokio::time::sleep_until(free).await;
                }
                let to = *far.lock().unwrap();
                if let Some(to) = to {
                    let _ = outer.send_to(&packet, to).await;
                }
            }
        });
        addr
    }

    /// A welcomed connection over the slow link: the daemon's client on
    /// the server's side (with its endpoint and its hub's queue, which must
    /// outlive it) and the far end.
    async fn pair() -> (Client, quinn::Endpoint, mpsc::UnboundedReceiver<Event>, Far) {
        let id = Identity::generate("localhost").unwrap();
        let ep = server::endpoint("127.0.0.1:0".parse().unwrap(), &id).unwrap();
        let addr = slow_link(ep.local_addr().unwrap()).await;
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
        let client = Client::start(peer, 1, "test".into(), &[], &sound::Source::PwRecord, events);
        (client, ep, hub, far)
    }

    /// Accept the far end's streams until `channel`'s is among them; the
    /// daemon opens the model's and the pictures' at once.
    async fn until(far: &Far, streams: &mut HashMap<Channel, Incoming>, channel: Channel) -> Incoming {
        while !streams.contains_key(&channel) {
            let incoming = far.accept().await.unwrap();
            streams.insert(incoming.channel, incoming);
        }
        streams.remove(&channel).unwrap()
    }

    /// What the far end's connection received while the burst went through.
    struct Race {
        /// Bytes received on the connection from the burst's first message
        /// to its last.
        during: u64,
        /// The lower stream's messages read by the end of the burst.
        flood_read: u64,
    }

    /// The daemon floods `low` and then sends `BURST` on `high`.
    async fn race(low: Kind, high: Kind) -> Race {
        let (mut client, _ep, _hub, far) = pair().await;
        let mut streams = HashMap::new();
        for n in 0..(FLOOD / PIECE) as u64 {
            low.put(&mut client, n);
        }
        let mut flood_in = until(&far, &mut streams, low.channel()).await;
        let flood_read = Arc::new(AtomicU64::new(0));
        let (counted, (ahead, under_way)) = (flood_read.clone(), oneshot::channel());
        tokio::spawn(async move {
            let mut ahead = Some(ahead);
            while let Ok(Some(_)) = flood_in.recv.next::<serde::de::IgnoredAny>().await {
                if counted.fetch_add(1, Ordering::SeqCst) + 1 >= AHEAD {
                    if let Some(tx) = ahead.take() {
                        let _ = tx.send(());
                    }
                }
            }
        });
        under_way.await.expect("the flood never got under way");

        for n in 0..(BURST / PIECE) as u64 {
            high.put(&mut client, n);
        }
        let mut recv = until(&far, &mut streams, high.channel()).await.recv;
        let mut first = None;
        for _ in 0..BURST / PIECE {
            recv.next::<serde::de::IgnoredAny>().await.unwrap().expect("the burst ended early");
            first.get_or_insert_with(|| far.conn.stats().udp_rx.bytes);
        }
        let during = far.conn.stats().udp_rx.bytes - first.expect("the burst had messages");
        let flood_read = flood_read.load(Ordering::SeqCst);
        drop(streams);
        far.close().await;
        Race { during, flood_read }
    }

    /// `high`'s burst went through while `low` still had data, and without
    /// taking turns with it.
    fn assert_first(race: &Race, high: &str, low: &str) {
        let flood = (FLOOD / PIECE) as u64;
        assert!(
            race.flood_read < flood,
            "{high} finished only after {low} had sent all it had ({} of {flood} messages): {high} waited for {low}",
            race.flood_read
        );
        let most = BURST as u64 * 3 / 2;
        assert!(
            race.during < most,
            "{} bytes reached the far end while {BURST} of {high} went through (at most {most} if {high} goes first): {high} took turns with {low}",
            race.during
        );
    }

    async fn within<T>(test: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(PATIENCE, test).await.expect("the race never ended")
    }

    #[tokio::test]
    async fn streams_get_their_priorities_model_over_pixels() {
        let race = within(race(Kind::Pixels(SurfaceId(1)), Kind::Model)).await;
        assert_first(&race, "the interface (Model)", "a window's pixels");
    }

    #[tokio::test]
    async fn streams_get_their_priorities_pixels_over_pictures() {
        let race = within(race(Kind::Pictures, Kind::Pixels(SurfaceId(1)))).await;
        assert_first(&race, "a window's pixels", "pictures (Blobs)");
    }

    // ---- T44 ----
    //
    // A scene window's stream is written at the priority each message
    // comes with (`Client::scene`), set before it is written: 18 for its
    // frames, 10 for a big whole frame; its pixels at 10 again. The whole
    // frame is raced against another scene window's frames at 18 on the
    // slow link, through `Client` and quinn; the pixels' priority is read
    // off the stream itself as each message is about to be written (T44e: a
    // race counts bytes against time, and a stalled thread under load let
    // the flood through).

    /// A whole frame at 10 on a stream that was at 18: under the other
    /// window's scene frames (with the stream left at 18, or both at the
    /// window's default 10, the two would take turns).
    #[tokio::test]
    async fn scenes_whole_frame_goes_below_a_scene_on_the_wire() {
        let race = within(race(Kind::SceneLow(SurfaceId(1)), Kind::Scene(SurfaceId(2)))).await;
        assert_first(&race, "a scene window's frames (18)", "another one's whole frames (10)");
    }

    /// The pixels of a window that was a scene go at the pixels' 10 again,
    /// set before they are written. The window's stream writer as
    /// `Client::window` runs it (`Stream::next`, then the write), on a
    /// stream of a real connection; its priority read between the two.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn scenes_pixels_after_a_scene_go_at_the_pixels_priority() {
        within(async {
            let (client, _ep, _hub, far) = pair().await;
            let id = SurfaceId(1);
            let channel = Channel::Surface(id);
            let (mut send, _recv) = nova_remote_link::stream::open_bi(&client.conn, channel).await.unwrap();
            let mut stream = Stream::new(channel.priority(), client.takes);
            assert_eq!(send.priority(), 10, "a window's stream opens at the pixels' priority");

            let sent = [
                (Out { msg: scene(id, 0), priority: Some(18) }, 18, "a scene frame"),
                (Out { msg: pixels(id, 1), priority: None }, 10, "the pixels after a scene"),
                (Out { msg: scene(id, 2), priority: Some(18) }, 18, "a scene frame after the pixels"),
                (Out { msg: pixels(id, 3), priority: None }, 10, "the pixels after a scene again"),
            ];
            let count = sent.len();
            for (out, wanted, what) in sent {
                let msg = stream.next(&send, out).unwrap_or_else(|| panic!("{what} was dropped"));
                assert_eq!(send.priority(), wanted, "{what}: the stream's priority as it is about to be written");
                send.send(&msg).await.unwrap();
            }

            // On the wire as written: nothing dropped, in order.
            let mut streams = HashMap::new();
            let mut recv = until(&far, &mut streams, channel).await.recv;
            let mut got = Vec::new();
            for _ in 0..count {
                match recv.next::<surface::ToClient>().await.unwrap().expect("the stream ended early") {
                    surface::ToClient::Scene(frame) => got.push(("scene", frame.serial)),
                    surface::ToClient::Update(update) => got.push(("pixels", update.serial)),
                    _ => got.push(("other", 0)),
                }
            }
            assert_eq!(got, [("scene", 0), ("pixels", 1), ("scene", 2), ("pixels", 3)]);
            drop(streams);
            far.close().await;
        })
        .await;
    }
}
