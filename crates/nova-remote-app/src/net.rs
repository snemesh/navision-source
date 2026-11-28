// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The connection, on a thread of its own: QUIC through `nova-remote-link`
//! on a small tokio runtime, so that the window's loop never waits on the
//! network. It turns the server's channels into [`FromNet`] messages for the
//! window and sends what the window says ([`ToNet`]). Windows' tiles are
//! put together here too (decompressing is the heavy part of a frame), and
//! only what the window's texture lacks goes to it, ready to upload.
//!
//! Each message to the window is followed by `wake()`, which the app turns
//! into a winit user event: the window's loop sleeps until then. Sound does
//! not go through the window: its chunks go straight to a [`Hear`].

use crate::audio::Hear;
// Its tests check how a commit's pixels are cut out for the window.
#[cfg(test)]
use {
    crate::windows::{cut, merge},
    nova_remote_protocol::surface::Rect,
};
use crate::windows::{Pending, Upload};
use nova_remote_link::{Client, Incoming, Receiver, Sender};
use nova_remote_protocol::{
    audio::{self, Format},
    blob::{Blob, BlobId, Want},
    control::{ClientControl, Leave, ServerControl},
    scene::{self, Lenient},
    surface::{self, SurfaceId},
    Answer, Channel, Hello, Input, Peer, PointerMotion, Screen,
};
use nova_remote_protocol::hello::{Codec, Takes};
use nova_remote_protocol::scene::local::Draws;
use nova_remote_protocol::surface::BATCH_BYTES;
use nova_remote_protocol::wire::{self, MAX_FRAME};
use nova_remote_tiles::{Canvas, FrameDecoder};
use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tokio::sync::{mpsc as tmpsc, Mutex};

/// What the connection tells the window.
#[derive(Debug)]
pub enum FromNet {
    Answered(Answer),
    Ticket(String),
    Left(Leave),
    Frame(Box<scene::Frame>),
    /// A window of another program (re)starts at this size: its pixels are
    /// transparent until the first commit.
    Size { id: SurfaceId, width: u32, height: u32, scale: f64 },
    /// A commit of the window put together: what its texture lacks, moves
    /// first, then the pixels of new tiles.
    Committed { id: SurfaceId, serial: u64, upload: Upload },
    Gone(SurfaceId),
    /// A tile of the window did not decode (a JPEG): the window asks the
    /// server for it again whole (`surface::ToServer::Resend`).
    Resend(SurfaceId),
    /// A frame (or a part of one) of one of NovaOS's own apps, as its scene.
    Scene(Box<surface::AppFrame>),
    Blob(BlobId, Vec<u8>),
    /// Part `part` of `of` of a picture too big for one message, unpacked
    /// ([`unpart`]): the window joins them ([`nova_remote_client::bitmaps::Bitmaps::part`]).
    Part { id: BlobId, part: u32, of: u32, bytes: Vec<u8> },
    Missing(BlobId),
    /// The connection could not be made or ended.
    Dropped(String),
}

/// What the window tells the connection.
#[derive(Debug)]
pub enum ToNet {
    Input(Input),
    Pointer(PointerMotion),
    Scene(scene::ToServer),
    Want(Vec<BlobId>),
    Surface(surface::ToServer),
    Screens(Vec<Screen>),
    /// Leave: say goodbye and close.
    Close,
}

/// This client as its Hello names it: what it is, what it draws itself and
/// what it takes beyond the plain messages (`Packed` on the model stream,
/// `Blob::Part`). The window and the sound tap say the same.
pub fn peer() -> Peer {
    Peer {
        name: "Remote Navision".into(),
        build: env!("CARGO_PKG_VERSION").into(),
        os: std::env::consts::OS.into(),
        host: String::new(),
        draws: Draws::ALL,
        hears: vec![],
        takes: Takes { packed: true, parts: true },
        // A video region of a window: `Tile::H264` on the Mac (VideoToolbox,
        // `h264.rs`), first, then `Tile::Jpeg` (zune-jpeg).
        decodes: if cfg!(target_os = "macos") { vec![Lenient::Known(Codec::H264), Lenient::Known(Codec::Jpeg)] } else { vec![Lenient::Known(Codec::Jpeg)] },
        // The server compares it with its own (`Peer::draws_to_leave`).
        motion: nova_remote_protocol::hello::MOTION.into(),
        ..Peer::default()
    }
}

/// The model stream's messages as frames, with the stream's own zstd
/// history (`takes.packed`): one per stream, so a new connection starts a
/// new one. The daemon packs the stream as one zstd frame and flushes it
/// at the end of every message (`nova-remoted` `pack.rs`), so each
/// `Packed` unpacks whole on arrival and only after the ones before it.
#[derive(Default)]
pub struct Unpack(Option<zstd::stream::write::Decoder<'static, Capped>>);

/// Where a message unpacks to: at most [`MAX_FRAME`] bytes, so that a few
/// packed bytes never make the client hold more than a message may be.
struct Capped(Vec<u8>);

impl std::io::Write for Capped {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + buf.len() > MAX_FRAME {
            return Err(std::io::Error::other(format!("a packed message unpacks to over {MAX_FRAME} bytes")));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Unpack {
    pub fn new() -> Self {
        Self::default()
    }

    /// The frame `msg` carries: a plain one as it is, a packed one
    /// unpacked (at most [`nova_remote_protocol::wire::MAX_FRAME`] bytes)
    /// and read. `Ok(None)` for a message this side does not read (a kind
    /// of a newer server; the history goes on). `Err` when packed bytes
    /// do not unpack: the history is lost, the stream cannot go on, and
    /// the reason is logged as a warning.
    pub fn frame(&mut self, msg: scene::ToClient) -> Result<Option<scene::Frame>, String> {
        let packed = match msg {
            scene::ToClient::Frame(frame) => return Ok(Some(frame)),
            scene::ToClient::Packed(packed) => packed,
        };
        let cbor = self.unpack(&packed).map_err(|err| {
            let why = format!("a packed model message does not unpack in the stream's history: {err}");
            tracing::warn!(len = packed.len(), %why, "remote: the model stream cannot go on");
            why
        })?;
        match wire::decode::<scene::ToClient>(&cbor) {
            Ok(scene::ToClient::Frame(frame)) => Ok(Some(frame)),
            Ok(scene::ToClient::Packed(inner)) => {
                let why = format!("a packed model message holds a packed one ({} bytes): the server packs a message once", inner.len());
                tracing::warn!(%why, "remote: the model stream cannot go on");
                Err(why)
            }
            Err(err) => {
                tracing::debug!(%err, len = cbor.len(), "remote: skipped a packed model message");
                Ok(None)
            }
        }
    }

    /// The scene frame `frame` of a window's stream: a plain body as it
    /// is, a packed one (`AppBody::Packed`, in this stream's history)
    /// unpacked and read. `Ok(None)` for a body this side does not read;
    /// `Err` when the packed bytes do not unpack (logged as a warning): the
    /// stream's history is lost.
    pub fn scene(&mut self, mut frame: surface::AppFrame) -> Result<Option<surface::AppFrame>, String> {
        let surface::AppBody::Packed(packed) = &frame.body else { return Ok(Some(frame)) };
        let cbor = self.unpack(packed).map_err(|err| {
            let why = format!("a packed scene frame of {:?} does not unpack in its stream's history: {err}", frame.id);
            tracing::warn!(len = packed.len(), %why, "remote: the window's stream cannot go on");
            why
        })?;
        match wire::decode::<surface::AppBody>(&cbor) {
            Ok(surface::AppBody::Packed(inner)) => {
                let why = format!("a packed scene frame of {:?} holds a packed body ({} bytes): the server packs a body once", frame.id, inner.len());
                tracing::warn!(%why, "remote: the window's stream cannot go on");
                Err(why)
            }
            Ok(body) => {
                frame.body = body;
                Ok(Some(frame))
            }
            Err(err) => {
                tracing::debug!(%err, id = ?frame.id, len = cbor.len(), "remote: skipped a packed scene frame");
                Ok(None)
            }
        }
    }

    fn unpack(&mut self, packed: &[u8]) -> std::io::Result<Vec<u8>> {
        let decoder = match self.0.take() {
            Some(decoder) => decoder,
            None => zstd::stream::write::Decoder::new(Capped(Vec::new()))?,
        };
        let decoder = self.0.insert(decoder);
        std::io::Write::write_all(decoder, packed)?;
        std::io::Write::flush(decoder)?;
        Ok(std::mem::take(&mut decoder.get_mut().0))
    }
}

/// The bytes of a `Blob::Part`, unpacked: one zstd frame, at most
/// [`BATCH_BYTES`] bytes.
pub fn unpart(bytes: &[u8]) -> Result<Vec<u8>, String> {
    zstd::bulk::decompress(bytes, BATCH_BYTES).map_err(|err| format!("a part of a picture does not unpack to at most {BATCH_BYTES} bytes: {err}"))
}

/// The window's end of a connection. Dropping it closes the connection;
/// [`Net::close`] also waits until it is closed.
pub struct Net {
    to: tmpsc::UnboundedSender<ToNet>,
    pub from: mpsc::Receiver<FromNet>,
    /// Never sent to: it reads `Disconnected` once the connection's thread ended.
    ended: mpsc::Receiver<()>,
}

/// How long [`Net::close`] waits for the goodbye to go out.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

impl Net {
    pub fn send(&self, msg: ToNet) {
        // A connection that already ended has said so with `Dropped`.
        let _ = self.to.send(msg);
    }

    /// Say goodbye and wait, at most [`CLOSE_WAIT`], until the connection's
    /// thread ended: a process that exits first may never send the goodbye,
    /// and the server then keeps the session until its idle timeout.
    pub fn close(self) {
        let _ = self.to.send(ToNet::Close);
        if let Err(mpsc::RecvTimeoutError::Timeout) = self.ended.recv_timeout(CLOSE_WAIT) {
            tracing::warn!(after = ?CLOSE_WAIT, "remote: the connection did not close in time");
        }
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        let _ = self.to.send(ToNet::Close);
    }
}

/// T-wire: a connection with no network, for the window's
/// tests: what the window sends comes out of the receiver, and what the
/// sender says is the connection's news.
#[cfg(test)]
impl Net {
    pub(crate) fn faked() -> (Net, tmpsc::UnboundedReceiver<ToNet>, mpsc::Sender<FromNet>) {
        let (to, sent) = tmpsc::unbounded_channel();
        let (say, from) = mpsc::channel();
        let (_, ended) = mpsc::channel();
        (Net { to, from, ended }, sent, say)
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// What plays the server's sound, made on the connection's thread: opening a
/// device takes a while, and the window must not wait for it. `None` from it:
/// no sound this time. With the sink comes the one format it plays: the
/// device's rate, stereo.
pub type Hearing = Box<dyn FnOnce() -> Option<Sink> + Send>;

/// What plays the sound, and the one format it plays.
pub type Sink = (Box<dyn Hear + Send>, Format);

/// Shared by the `Audio` streams of one connection, one at a time.
type Ear = Arc<Mutex<Sink>>;

/// How long after Welcome a server that sends sound has opened `Audio`.
const SOUND_WAIT: Duration = Duration::from_secs(5);

/// Connect to `host`:`port` on a new thread, pinning `fingerprint`, and say
/// `hello`, with the formats `hearing` can play. `wake` is called after
/// every message the window should read.
pub fn connect(
    host: String,
    port: u16,
    fingerprint: String,
    mut hello: Hello,
    hearing: Option<Hearing>,
    wake: impl Fn() + Send + Sync + 'static,
) -> Net {
    let (to, rx) = tmpsc::unbounded_channel();
    let (tx, from) = mpsc::channel();
    let wake: Wake = Arc::new(wake);
    let out = Out { tx, wake };
    let (ended_tx, ended) = mpsc::channel();
    std::thread::Builder::new()
        .name("remote-net".into())
        .spawn(move || {
            // Dropped last, when the thread ends.
            let _ended: mpsc::Sender<()> = ended_tx;
            let (hear, hears) = listen(hearing);
            hello.client.hears = hears;
            // Two workers: one reads the channels while the other unpacks a
            // window's tiles.
            let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                Ok(r) => r,
                Err(err) => return out.say(FromNet::Dropped(format!("сеть не запустилась: {err}"))),
            };
            let why = runtime.block_on(run(host, port, fingerprint, hello, hear, rx, out.clone()));
            if let Some(why) = why {
                out.say(FromNet::Dropped(why));
            }
            // Streams still open end with the runtime, at once.
            runtime.shutdown_background();
        })
        .expect("a thread for the connection");
    Net { to, from, ended }
}

/// The sink `hearing` makes, and the formats to name in Hello for it: the
/// sink's own when there is one, nothing otherwise (the server then sends no
/// sound).
fn listen(hearing: Option<Hearing>) -> (Option<Sink>, Vec<Lenient<Format>>) {
    match hearing.and_then(|make| make()) {
        Some((hear, format)) => (Some((hear, format)), vec![Lenient::Known(format)]),
        None => (None, vec![]),
    }
}

/// The window's inbox and its doorbell.
#[derive(Clone)]
struct Out {
    tx: mpsc::Sender<FromNet>,
    wake: Wake,
}

impl Out {
    fn say(&self, msg: FromNet) {
        if self.tx.send(msg).is_ok() {
            (self.wake)();
        }
    }
}

/// The connection to its end: why it ended, `None` when the window closed it.
async fn run(
    host: String,
    port: u16,
    fingerprint: String,
    hello: Hello,
    hear: Option<Sink>,
    mut rx: tmpsc::UnboundedReceiver<ToNet>,
    out: Out,
) -> Option<String> {
    let addr = match resolve(&host, port).await {
        Ok(a) => a,
        Err(why) => return Some(why),
    };
    let (answer, client) = match Client::connect(addr, &fingerprint, &hello).await {
        Ok(c) => c,
        Err(err) => return Some(err.to_string()),
    };
    let welcomed = matches!(answer, Answer::Welcome(_));
    out.say(FromNet::Answered(answer));
    if !welcomed {
        client.close().await;
        return None;
    }
    let mut input = match client.input().await {
        Ok(s) => s,
        Err(err) => return Some(err.to_string()),
    };
    // Borrowed, not taken apart: leaving needs the whole client (see `Close`).
    let mut client = client;
    let conn = client.conn.clone();
    let (control_out, control_in) = &mut client.control;
    let ear: Option<Ear> = hear.map(|h| Arc::new(Mutex::new(h)));
    let heard = Arc::new(AtomicBool::new(false));
    if ear.is_some() {
        let heard = heard.clone();
        tokio::spawn(async move {
            tokio::time::sleep(SOUND_WAIT).await;
            if !heard.load(Ordering::Relaxed) {
                tracing::info!(after = ?SOUND_WAIT, "remote: the server sends no sound");
            }
        });
    }
    // The channels the window answers on, as the server opens them, and
    // their ends (no sender), each by its stream's number here.
    let (open_tx, mut open_rx) = tmpsc::unbounded_channel::<(Channel, u64, Option<Sender>)>();
    let mut streams = 0u64;
    // Why the model stream cannot go on (its history lost): the connection
    // ends with it, so that the session comes back with a new history.
    let (broken_tx, mut broken_rx) = tmpsc::unbounded_channel::<String>();
    let mut model: Option<Sender> = None;
    let mut blobs: Option<Sender> = None;
    // A window's stream to answer on, until its channel ends: a stream
    // kept after that would hold one of the connection's places for
    // streams (`transport.rs`: 1024) for as long as the connection lives.
    let mut windows: HashMap<SurfaceId, (u64, Sender)> = HashMap::new();
    let mut control_open = true;
    loop {
        tokio::select! {
            incoming = nova_remote_link::stream::accept(&conn) => match incoming {
                Ok(incoming) => {
                    let (out, open_tx, broken_tx, ear, heard) = (out.clone(), open_tx.clone(), broken_tx.clone(), ear.clone(), heard.clone());
                    streams += 1;
                    let stream = streams;
                    tokio::spawn(async move {
                        let which = incoming.channel;
                        if let Err(why) = channel(incoming, stream, out, open_tx.clone(), broken_tx, ear, heard).await {
                            tracing::warn!(%why, "remote: a channel ended");
                        }
                        // After its opening in the same queue: let go in order.
                        let _ = open_tx.send((which, stream, None));
                    });
                }
                Err(err) => return Some(err.to_string()),
            },
            Some(why) = broken_rx.recv() => {
                // No goodbye: the client has not left, the session comes back.
                client.close().await;
                return Some(why);
            }
            Some((channel, stream, send)) = open_rx.recv() => match (channel, send) {
                (Channel::Model, Some(send)) => model = Some(send),
                (Channel::Blobs, Some(send)) => blobs = Some(send),
                // The channels' tasks start in any order: of two streams
                // of one window the one the server opened last is its own.
                (Channel::Surface(id), Some(send)) => {
                    if windows.get(&id).is_none_or(|(of, _)| *of < stream) {
                        windows.insert(id, (stream, send));
                    }
                }
                // The window's channel ended (`Gone`, or the stream broke):
                // nothing more to answer on it. A stream opened anew for
                // the same window meanwhile is another and stays.
                (Channel::Surface(id), None) if windows.get(&id).is_some_and(|(of, _)| *of == stream) => {
                    if let Some((_, send)) = windows.remove(&id) {
                        send.finish();
                    }
                }
                _ => {}
            },
            msg = control_in.next::<ServerControl>(), if control_open => match msg {
                Ok(Some(ServerControl::Ticket(t))) => out.say(FromNet::Ticket(t)),
                Ok(Some(ServerControl::Bye(why))) => out.say(FromNet::Left(why)),
                // The connection's end comes as the accept's error.
                Ok(None) | Err(_) => control_open = false,
            },
            msg = rx.recv() => {
                tracing::trace!(?msg, "remote: to the server");
                let sent = match msg {
                    None | Some(ToNet::Close) => {
                        let _ = control_out.send(&ClientControl::Bye).await;
                        // Waits until the server heard it: the runtime ends right after,
                        // and an unsent close would leave the server waiting for the timeout.
                        client.close().await;
                        return None;
                    }
                    Some(ToNet::Input(i)) => input.send(&i).await,
                    Some(ToNet::Pointer(m)) => pointer(&conn, &m),
                    Some(ToNet::Scene(m)) => match model.as_mut() { Some(s) => s.send(&m).await, None => Ok(()) },
                    Some(ToNet::Want(ids)) => match blobs.as_mut() { Some(s) => s.send(&Want::Blobs(ids)).await, None => Ok(()) },
                    Some(ToNet::Surface(m)) => match windows.get_mut(&surface_of(&m)) { Some((_, s)) => s.send(&m).await, None => Ok(()) },
                    Some(ToNet::Screens(screens)) => control_out.send(&ClientControl::Screens(screens)).await,
                };
                if let Err(err) = sent {
                    return Some(err.to_string());
                }
            }
        }
    }
}

/// Pointer motion as a datagram: a lost one is replaced by the next.
fn pointer(conn: &nova_remote_link::quinn::Connection, motion: &PointerMotion) -> Result<(), nova_remote_link::Error> {
    let bytes = wire::encode(motion)?;
    conn.send_datagram(bytes.into())?;
    Ok(())
}

/// The address of `host`, looked up off the runtime's threads (the
/// system's resolver blocks).
async fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    let target = format!("{host}:{port}");
    let found = tokio::task::spawn_blocking(move || target.to_socket_addrs().map(|mut a| a.next()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("не нашёл адрес {host}: {e}"))?;
    found.ok_or_else(|| format!("у {host} нет адреса"))
}

fn surface_of(msg: &surface::ToServer) -> SurfaceId {
    match msg {
        surface::ToServer::Presented { id, .. } | surface::ToServer::Visible { id, .. } | surface::ToServer::Resend { id } => *id,
    }
}

/// A channel the server opened, to its end.
async fn channel(
    incoming: Incoming,
    stream: u64,
    out: Out,
    open: tmpsc::UnboundedSender<(Channel, u64, Option<Sender>)>,
    broken: tmpsc::UnboundedSender<String>,
    ear: Option<Ear>,
    heard: Arc<AtomicBool>,
) -> Result<(), nova_remote_link::Error> {
    let Incoming { channel, send, mut recv } = incoming;
    if let Some(send) = send {
        let _ = open.send((channel, stream, Some(send)));
    }
    match channel {
        Channel::Model => {
            // The stream's own history: one per stream.
            let mut unpack = Unpack::new();
            while let Some(msg) = recv.next::<scene::ToClient>().await? {
                match unpack.frame(msg) {
                    Ok(Some(frame)) => out.say(FromNet::Frame(Box::new(frame))),
                    Ok(None) => {}
                    // Its history is lost (`frame` warned why): the stream
                    // ends, and the connection with it.
                    Err(why) => {
                        let _ = broken.send(why);
                        return Ok(());
                    }
                }
            }
        }
        Channel::Blobs => {
            while let Some(blob) = recv.next::<Blob>().await? {
                match blob {
                    Blob::Bytes { id, bytes } => out.say(FromNet::Blob(id, bytes)),
                    Blob::Missing(id) => out.say(FromNet::Missing(id)),
                    Blob::Part { hash, part, of, bytes } => match unpart(&bytes) {
                        Ok(bytes) => out.say(FromNet::Part { id: hash, part, of, bytes }),
                        Err(why) => {
                            tracing::warn!(?hash, part, of, %why, "remote: a picture's part refused; the picture is asked again");
                            out.say(FromNet::Missing(hash));
                        }
                    },
                }
            }
        }
        Channel::Surface(id) => window(id, &mut recv, &out, &broken).await?,
        Channel::Audio => match ear {
            Some(ear) => {
                heard.store(true, Ordering::Relaxed);
                sound(&mut recv, &ear).await?;
            }
            None => tracing::debug!("remote: a sound stream this client did not ask for"),
        },
        other => tracing::debug!(?other, "remote: a channel this client does not read"),
    }
    Ok(())
}

/// The server's sound, chunk by chunk, to `ear`; a format other than the
/// sink's own is skipped (a later server may send one this build does not
/// play).
async fn sound(recv: &mut Receiver, ear: &Ear) -> Result<(), nova_remote_link::Error> {
    let mut ear = ear.lock().await;
    let (hear, own) = &mut *ear;
    tracing::info!("remote: sound stream opened");
    let (mut chunks, mut bytes, mut gaps) = (0u64, 0u64, 0u64);
    let mut last: Option<u64> = None;
    let mut told = false;
    let end = loop {
        match recv.next::<audio::ToClient>().await {
            Ok(Some(chunk)) => {
                let audio::ToClient::Chunk { seq, format, ref data } = chunk;
                let len = data.len() as u64;
                if !pass(*own, chunk, hear.as_mut()) {
                    if !told {
                        told = true;
                        tracing::debug!(?format, "remote: sound in a format this client does not play, skipped");
                    }
                    continue;
                }
                if last.is_some_and(|l| seq != l.wrapping_add(1)) {
                    gaps += 1;
                }
                last = Some(seq);
                chunks += 1;
                bytes += len;
            }
            Ok(None) => break Ok(()),
            Err(err) => break Err(err),
        }
    };
    tracing::info!(chunks, bytes, gaps, "remote: sound stream ended");
    end
}

/// `chunk` to `hear` when it is in the `own` format, the one `hear` plays;
/// `false` when it is not and was skipped.
fn pass(own: Format, chunk: audio::ToClient, hear: &mut dyn Hear) -> bool {
    let audio::ToClient::Chunk { seq, format, data } = chunk;
    if format != own {
        return false;
    }
    hear.take(seq, &data);
    true
}

/// One window's pixels: tiles applied as they come, what the texture
/// lacks handed to the window when a commit is whole. Its scene frames
/// unpacked with the stream's own zstd history.
async fn window(id: SurfaceId, recv: &mut Receiver, out: &Out, broken: &tmpsc::UnboundedSender<String>) -> Result<(), nova_remote_link::Error> {
    let mut canvas: Option<Canvas> = None;
    // Its H.264 stream's decoder: it stays when a `Size` makes the canvas anew.
    let mut decoder = crate::h264::VideoToolbox::new();
    let mut pending = Pending::default();
    let mut unpack = Unpack::new();
    while let Some(msg) = recv.next::<surface::ToClient>().await? {
        match msg {
            surface::ToClient::Size { id, width, height, scale } => {
                canvas = Some(Canvas::new(width, height));
                pending = Pending::default();
                out.say(FromNet::Size { id, width, height, scale });
            }
            surface::ToClient::Update(update) => {
                let Some(c) = canvas.as_mut() else { continue };
                // Unpacking is CPU work: off the runtime's reading thread.
                let (resend, upload) = tokio::task::block_in_place(|| {
                    (applied(c, &mut decoder, &mut pending, id, &update.tiles), update.done.then(|| pending.take(c)))
                });
                if resend {
                    out.say(FromNet::Resend(id));
                }
                if let Some(upload) = upload {
                    out.say(FromNet::Committed { id: update.id, serial: update.serial, upload });
                }
            }
            surface::ToClient::Gone { id } => {
                out.say(FromNet::Gone(id));
                return Ok(());
            }
            surface::ToClient::Scene(frame) => match unpack.scene(frame) {
                Ok(Some(frame)) => out.say(FromNet::Scene(Box::new(frame))),
                Ok(None) => {}
                // Its history is lost (`scene` warned why): the stream
                // ends, and the connection with it.
                Err(why) => {
                    let _ = broken.send(why);
                    return Ok(());
                }
            },
        }
    }
    Ok(())
}

/// `tiles` applied to the window's canvas (H.264 through `decoder`), those
/// taken noted. Whether a refused one asks for the window again whole.
fn applied(canvas: &mut Canvas, decoder: &mut dyn FrameDecoder, pending: &mut Pending, id: SurfaceId, tiles: &[surface::Tile]) -> bool {
    let mut resend = false;
    for tile in tiles {
        // A frame of a stream already broken: warned when it broke.
        let thrown = match (tile, &canvas.stream) {
            (surface::Tile::H264 { stream, sps, .. }, Some(now)) => sps.is_empty() && now.broken && *stream <= now.id,
            _ => false,
        };
        match canvas.apply_with(tile, decoder) {
            Ok(()) => pending.note(tile),
            Err(err) => {
                match tile {
                    surface::Tile::H264 { stream, seq, .. } if thrown => {
                        tracing::debug!(%err, ?id, stream, seq, "remote: a frame of a broken H.264 stream thrown away");
                    }
                    surface::Tile::H264 { stream, seq, .. } => {
                        tracing::warn!(%err, ?id, stream, seq, resend = err.asks_resend(), "remote: an H.264 frame refused");
                    }
                    _ => tracing::warn!(%err, ?id, resend = err.asks_resend(), "remote: a tile refused"),
                }
                resend |= err.asks_resend();
            }
        }
    }
    resend
}

#[cfg(test)]
mod tests {
    use super::*;

    // T10:
    // the factory gives the sink together with the format it plays
    // (`Hearing` → `Option<(Box<dyn Hear + Send>, Format)>`); `listen`
    // returns that pair and names its format, and only that one, in Hello;
    // `pass(own, chunk, hear)` hands a chunk to `hear` only when the chunk
    // is in `own` format and says whether it did.

    struct Mute;

    impl Hear for Mute {
        fn take(&mut self, _: u64, _: &[u8]) {}
    }

    /// Keeps what it was given, to see what got through.
    #[derive(Default)]
    struct Kept(Vec<(u64, Vec<u8>)>);

    impl Hear for Kept {
        fn take(&mut self, seq: u64, pcm: &[u8]) {
            self.0.push((seq, pcm.to_vec()));
        }
    }

    const AT_44: Format = Format::Pcm16 { rate: 44_100, channels: 2 };

    fn sink(format: Format) -> Option<Hearing> {
        Some(Box::new(move || Some((Box::new(Mute) as Box<dyn Hear + Send>, format))))
    }

    fn chunk(seq: u64, format: Format) -> audio::ToClient {
        audio::ToClient::Chunk { seq, format, data: vec![seq as u8; 8] }
    }

    #[test]
    fn no_hearing_names_no_sound() {
        let (hear, hears) = listen(None);
        assert!(hear.is_none());
        assert!(hears.is_empty());
    }

    #[test]
    fn a_sink_at_48_khz_names_pcm() {
        let (hear, hears) = listen(sink(audio::PCM));
        let (_, format) = hear.expect("the sink is kept");
        assert_eq!(format, audio::PCM);
        assert_eq!(hears, [Lenient::Known(audio::PCM)]);
    }

    #[test]
    fn a_sink_at_44_1_khz_names_its_own_rate() {
        let (hear, hears) = listen(sink(AT_44));
        let (_, format) = hear.expect("the sink is kept");
        assert_eq!(format, AT_44);
        assert_eq!(hears, [Lenient::Known(Format::Pcm16 { rate: 44_100, channels: 2 })], "the device's rate, not 48 kHz");
    }

    #[test]
    fn a_sink_that_did_not_open_names_no_sound() {
        let (hear, hears) = listen(Some(Box::new(|| None)));
        assert!(hear.is_none());
        assert!(hears.is_empty());
    }

    #[test]
    fn a_chunk_in_the_own_format_reaches_the_sink() {
        for own in [audio::PCM, AT_44] {
            let mut kept = Kept::default();
            assert!(pass(own, chunk(3, own), &mut kept));
            assert_eq!(kept.0, [(3, vec![3u8; 8])]);
        }
    }

    #[test]
    fn a_chunk_at_48_khz_does_not_reach_a_sink_at_44_1() {
        let mut kept = Kept::default();
        assert!(!pass(AT_44, chunk(1, audio::PCM), &mut kept), "played at the wrong rate it would sound off pitch");
        assert!(kept.0.is_empty());
    }

    #[test]
    fn a_chunk_at_44_1_khz_does_not_reach_a_sink_at_48() {
        let mut kept = Kept::default();
        assert!(!pass(audio::PCM, chunk(1, AT_44), &mut kept));
        assert!(kept.0.is_empty());
    }

    #[test]
    fn a_chunk_of_other_channels_does_not_reach_the_sink() {
        let mut kept = Kept::default();
        let mono = Format::Pcm16 { rate: 44_100, channels: 1 };
        assert!(!pass(AT_44, chunk(1, mono), &mut kept));
        assert!(kept.0.is_empty());
    }

    #[test]
    fn after_a_foreign_chunk_the_own_ones_still_go_through() {
        let mut kept = Kept::default();
        assert!(pass(AT_44, chunk(0, AT_44), &mut kept));
        assert!(!pass(AT_44, chunk(1, audio::PCM), &mut kept));
        assert!(pass(AT_44, chunk(2, AT_44), &mut kept));
        assert_eq!(kept.0.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(), [0, 2]);
    }

    #[test]
    fn neighbouring_tiles_go_up_as_one() {
        let tiles = vec![Rect::new(0, 0, 64, 64), Rect::new(64, 0, 64, 64), Rect::new(0, 64, 128, 10)];
        assert_eq!(merge(tiles, 800, 600), [Rect::new(0, 0, 128, 74)]);
    }

    #[test]
    fn far_apart_tiles_go_up_on_their_own() {
        let tiles = vec![Rect::new(0, 0, 8, 8), Rect::new(700, 500, 8, 8)];
        assert_eq!(merge(tiles.clone(), 800, 600), tiles);
    }

    #[test]
    fn a_rectangle_is_cut_out_row_by_row() {
        let mut canvas = Canvas::new(3, 2);
        canvas.pixels = (0..24).collect();
        let cuts = cut(&canvas, &[Rect::new(1, 0, 2, 2), Rect::new(2, 1, 5, 5)]);
        assert_eq!(cuts.len(), 1, "one outside the canvas is left out");
        assert_eq!(cuts[0].1, [4, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20, 21, 22, 23]);
    }

    // T60: a JPEG tile that does not decode is refused (warned) and the
    // window is asked again whole; the commit's other tiles still go up.
    #[test]
    fn a_bad_jpeg_asks_for_the_window_again_and_the_rest_still_applies() {
        use nova_remote_protocol::surface::Tile;
        let mut canvas = Canvas::new(16, 16);
        let mut pending = Pending::default();
        let solid = Tile::Solid { rect: Rect::new(0, 0, 4, 4), color: [1, 2, 3, 4] };
        assert!(!applied(&mut canvas, &mut crate::h264::VideoToolbox::new(), &mut pending, SurfaceId(5), std::slice::from_ref(&solid)), "a tile that applies asks for nothing");
        let tiles = [Tile::Jpeg { rect: Rect::new(8, 8, 8, 8), quality: 80, data: vec![0x13; 64] }, solid];
        assert!(applied(&mut canvas, &mut crate::h264::VideoToolbox::new(), &mut pending, SurfaceId(5), &tiles), "a JPEG that does not decode asks for the window again (Resend)");
        let upload = pending.take(&canvas);
        assert_eq!(upload.rects.iter().map(|(r, _)| *r).collect::<Vec<_>>(), [Rect::new(0, 0, 4, 4)], "only the tiles taken go up");
        let outside = [Tile::Solid { rect: Rect::new(15, 15, 4, 4), color: [0; 4] }];
        assert!(!applied(&mut canvas, &mut crate::h264::VideoToolbox::new(), &mut pending, SurfaceId(5), &outside), "a lossless tile refused is not a JPEG: no Resend for it");
    }

    // ---- T25 ----
    //
    // The daemon packs the model stream of a client with `takes.packed`
    // as one zstd frame for the connection's life, flushed at the end of
    // every message (`nova-remoted` pack.rs): each `Packed(bytes)` unpacks
    // whole on arrival, and only in the stream's own history. `Packer`
    // below does the same, on its own, so that these tests hold the client
    // to the wire and not to the daemon's code. Pictures over
    // `BATCH_BYTES` come as `Blob::Part`s, each one zstd frame of at most
    // `BATCH_BYTES` (the client joins them in `Bitmaps::part`).

    use nova_paint::Prim;
    use nova_remote_protocol::hello::Takes;
    use nova_remote_protocol::scene::{Delta, Piece};
    use nova_remote_protocol::surface::BATCH_BYTES;
    use nova_remote_protocol::wire::{self, MAX_FRAME};
    use std::io::Write as _;
    use std::sync::Mutex as Lock;
    use tracing::Level;

    /// One stream's zstd with its history, flushed at the end of a message.
    struct Packer(zstd::stream::write::Encoder<'static, Vec<u8>>);

    impl Packer {
        fn new() -> Self {
            Self(zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap())
        }

        fn pack(&mut self, msg: &[u8]) -> Vec<u8> {
            self.0.write_all(msg).unwrap();
            self.0.flush().unwrap();
            std::mem::take(self.0.get_mut())
        }
    }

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
        let pieces: Vec<Piece> = (0..40).map(|i| Piece::Prim(Prim::Opacity(((serial + i) % 10) as f32 / 10.0))).collect();
        wire::encode(&Msg::Frame(Frame { screen: "mac".into(), serial, size: (1280.0, 800.0), wall: None, prims: Delta::whole(&pieces) })).unwrap()
    }

    /// The frame a plain message of `cbor` carries.
    fn frame_of(cbor: &[u8]) -> scene::Frame {
        match wire::decode::<scene::ToClient>(cbor).unwrap() {
            scene::ToClient::Frame(f) => f,
            other => panic!("not a frame: {other:?}"),
        }
    }

    /// `Packed(bytes)` as it comes off the wire.
    fn packed(bytes: Vec<u8>) -> scene::ToClient {
        wire::decode(&wire::encode(&scene::ToClient::Packed(bytes)).unwrap()).unwrap()
    }

    #[test]
    fn the_tests_packer_is_one_zstd_stream_with_a_history() {
        // Guard: what the tests below send is what the contract says.
        let (mut packer, mut reader) = (Packer::new(), Reader::new());
        let first = packer.pack(&frame_cbor(1));
        let second = packer.pack(&frame_cbor(1));
        assert_eq!(reader.read(&first).unwrap(), frame_cbor(1));
        assert_eq!(reader.read(&second).unwrap(), frame_cbor(1), "the second unpacks whole on arrival: flushed");
        assert!(second.len() * 4 < first.len(), "the same message again is a reference into the history: {} after {}", second.len(), first.len());
        assert!(Reader::new().read(&second).is_err(), "and does not unpack without the history");
    }

    #[test]
    fn packed_model_unpacks() {
        let (mut packer, mut unpack) = (Packer::new(), Unpack::new());
        for serial in 1..=300 {
            let cbor = frame_cbor(serial);
            let got = unpack.frame(packed(packer.pack(&cbor)));
            assert_eq!(got, Ok(Some(frame_of(&cbor))), "message {serial} of the packed model stream");
        }
    }

    #[test]
    fn a_plain_frame_goes_through_as_it_is() {
        // An older server, or a client the daemon does not pack for.
        let mut unpack = Unpack::new();
        for serial in 1..=3 {
            let f = frame_of(&frame_cbor(serial));
            assert_eq!(unpack.frame(scene::ToClient::Frame(f.clone())), Ok(Some(f)));
        }
    }

    #[test]
    fn a_message_of_a_newer_kind_inside_packed_is_skipped_and_the_history_goes_on() {
        #[derive(serde::Serialize)]
        enum Newer {
            Shape { sides: u32 },
        }
        let (mut packer, mut unpack) = (Packer::new(), Unpack::new());
        let newer = wire::encode(&Newer::Shape { sides: 7 }).unwrap();
        assert_eq!(unpack.frame(packed(packer.pack(&newer))), Ok(None), "a kind this side does not read");
        let cbor = frame_cbor(2);
        assert_eq!(unpack.frame(packed(packer.pack(&cbor))), Ok(Some(frame_of(&cbor))), "the next one unpacks in the same history");
    }

    #[test]
    fn packed_inside_packed_is_not_a_frame() {
        let (mut packer, mut unpack) = (Packer::new(), Unpack::new());
        let inner = wire::encode(&scene::ToClient::Packed(Packer::new().pack(&frame_cbor(1)))).unwrap();
        let got = unpack.frame(packed(packer.pack(&inner)));
        let why = got.as_ref().expect_err("the daemon packs a message once");
        assert!(why.contains("holds a packed one"), "refused as packed twice, not for another reason: {why}");
    }

    #[test]
    fn a_packed_message_out_of_its_history_is_an_error_and_logged() {
        let mut packer = Packer::new();
        packer.pack(&frame_cbor(1));
        let second = packer.pack(&frame_cbor(1));
        let (got, lines) = logged(|| Unpack::new().frame(packed(second)));
        assert!(got.is_err(), "the second message of a stream does not unpack in a new history: {got:?}");
        assert!(!warnings(&lines).is_empty(), "the lost history is a warning: {lines:#?}");

        let (got, lines) = logged(|| Unpack::new().frame(packed(vec![0x5a; 64])));
        assert!(got.is_err(), "bytes that are not zstd: {got:?}");
        assert!(!warnings(&lines).is_empty(), "logged: {lines:#?}");
    }

    #[test]
    fn a_packed_message_over_the_frame_limit_is_refused() {
        // 17 MiB of zeros pack into a few hundred bytes: the client must
        // not unpack what no message may be.
        let mut packer = Packer::new();
        let bomb = packer.pack(&vec![0; MAX_FRAME + (1 << 20)]);
        assert!(bomb.len() < 64 << 10, "{}", bomb.len());
        let got = Unpack::new().frame(packed(bomb));
        let why = got.as_ref().map(|f| f.as_ref().map(|f| f.serial)).expect_err("over MAX_FRAME unpacked");
        assert!(why.contains(&format!("unpacks to over {MAX_FRAME} bytes")), "refused for its size, not for another reason: {why}");
    }

    // ---- T44: a scene window's frame bodies packed with its stream's history ----

    fn scene_frame(serial: u64, body: surface::AppBody) -> surface::AppFrame {
        surface::AppFrame { id: SurfaceId(4), serial, epoch: 1, at_us: 0, size: (640.0, 480.0), scale: 2.0, motion: true, body, hints: None, done: true }
    }

    fn rows(serial: u64) -> surface::AppBody {
        surface::AppBody::Whole((0..30).map(|k| Lenient::Known(Piece::Prim(Prim::Opacity(((serial + k) % 10) as f32 / 10.0)))).collect())
    }

    #[test]
    fn packed_scene_bodies_unpack_in_the_streams_history() {
        let (mut packer, mut unpack) = (Packer::new(), Unpack::new());
        let bodies = [rows(1), surface::AppBody::Delta(Delta { front: 2, back: 3, middle: vec![Lenient::Unknown] }), rows(3)];
        for (serial, body) in (1..).zip(&bodies) {
            let packed = surface::AppBody::Packed(packer.pack(&wire::encode(body).unwrap()));
            assert_eq!(unpack.scene(scene_frame(serial, packed)), Ok(Some(scene_frame(serial, body.clone()))), "frame {serial} unpacks to its body");
        }
        let plain = scene_frame(4, rows(4));
        assert_eq!(unpack.scene(plain.clone()), Ok(Some(plain)), "a plain body goes as it is");

        let mut other = Packer::new();
        other.pack(&wire::encode(&rows(1)).unwrap());
        let second = surface::AppBody::Packed(other.pack(&wire::encode(&rows(2)).unwrap()));
        let (got, lines) = logged(|| Unpack::new().scene(scene_frame(2, second)));
        assert!(got.is_err(), "the second frame of a stream does not unpack in a new history: {got:?}");
        assert!(!warnings(&lines).is_empty(), "the lost history is a warning: {lines:#?}");

        let twice = surface::AppBody::Packed(Packer::new().pack(&wire::encode(&surface::AppBody::Packed(vec![1, 2])).unwrap()));
        assert!(Unpack::new().scene(scene_frame(1, twice)).is_err(), "a body is packed once");
    }

    #[test]
    fn a_part_unpacks_to_its_bytes() {
        let chunk: Vec<u8> = (0..BATCH_BYTES).map(|i| (i / 4096 % 251) as u8).collect();
        let packed = zstd::bulk::compress(&chunk, 3).unwrap();
        assert!(packed.len() < chunk.len() / 4);
        assert_eq!(unpart(&packed).map(|b| b.len()), Ok(chunk.len()));
        assert!(unpart(&packed).unwrap() == chunk, "the part's own bytes");
        let small = zstd::bulk::compress(b"tail of a picture", 3).unwrap();
        assert_eq!(unpart(&small), Ok(b"tail of a picture".to_vec()), "the last part is shorter");
    }

    #[test]
    fn a_part_over_batch_bytes_or_not_zstd_is_refused() {
        let bomb = zstd::bulk::compress(&vec![0; BATCH_BYTES + 1], 3).unwrap();
        let why = unpart(&bomb).expect_err("a part unpacks to at most BATCH_BYTES");
        assert!(why.to_lowercase().contains("too small"), "refused for its size (zstd: the buffer of BATCH_BYTES is too small): {why}");
        let why = unpart(&[0x5a; 64]).expect_err("not zstd");
        assert!(why.to_lowercase().contains("unknown frame descriptor"), "refused as not zstd, not for its size: {why}");
    }

    #[test]
    fn this_client_takes_packed_models_and_parts() {
        let peer = peer();
        assert_eq!(peer.takes, Takes { packed: true, parts: true }, "it unpacks the model stream and joins a big picture's parts");
        assert_eq!(peer.name, "Remote Navision");
        assert_eq!(peer.build, env!("CARGO_PKG_VERSION"));
        assert_eq!(peer.draws, Draws::ALL);
    }

    // ---- T25b: a model stream that cannot go on ends the connection ----
    //
    // A packed message that does not unpack loses the stream's history:
    // nothing after it can be read on this stream. Before, the stream
    // ended and the connection stayed up, so the window on the Mac froze
    // on its last frame. Now the connection ends as a dropped one does
    // (`FromNet::Dropped`): the session comes back (`Session`, with its
    // ticket), and on the new connection the daemon packs with a new
    // history (`nova-remoted` `pack.rs`: one per connection).

    use nova_remote_link::{cert::Identity, server};
    use nova_remote_protocol::hello::Welcome;
    use nova_remote_protocol::{Auth, Channel as Ch};

    /// How long the connection's news may take on loopback: far longer
    /// than it does, a bound for a test that would otherwise hang.
    const LOOPBACK: Duration = Duration::from_secs(3);

    fn welcomed() -> Answer {
        Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: "t".into(), server: Peer::default() })
    }

    /// Bytes that, after `first`, the model stream's history does not
    /// unpack (a broken block mid-stream), checked here on a stream of its own.
    fn broken_after(first: &[u8]) -> Vec<u8> {
        let candidates = [vec![0x5a; 64], vec![0xff; 64], vec![0x07, 0xff, 0xff, 0xff, 0x00, 0x01]];
        candidates
            .into_iter()
            .find(|bad| {
                let mut unpack = Unpack::new();
                assert!(matches!(unpack.frame(packed(first.to_vec())), Ok(Some(_))), "the harness: the first message unpacks");
                unpack.frame(packed(bad.clone())).is_err()
            })
            .expect("the harness: bytes the history does not unpack after the first message")
    }

    /// The connection's news until `stop` says one is enough, or [`LOOPBACK`].
    fn news_until(net: &Net, stop: impl Fn(&FromNet) -> bool) -> (Vec<FromNet>, bool) {
        let deadline = std::time::Instant::now() + LOOPBACK;
        let mut got = Vec::new();
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            let Ok(msg) = net.from.recv_timeout(left) else { break };
            let done = stop(&msg);
            got.push(msg);
            if done {
                return (got, true);
            }
        }
        (got, false)
    }

    /// What each piece of news is, short.
    fn kinds(news: &[FromNet]) -> Vec<String> {
        news.iter()
            .map(|m| match m {
                FromNet::Frame(f) => format!("Frame {}", f.serial),
                FromNet::Dropped(why) => format!("Dropped({why})"),
                other => format!("{other:?}").chars().take_while(|c| c.is_alphanumeric()).collect(),
            })
            .collect()
    }

    fn serials(news: &[FromNet]) -> Vec<u64> {
        news.iter().filter_map(|m| if let FromNet::Frame(f) = m { Some(f.serial) } else { None }).collect()
    }

    #[test]
    fn a_model_message_that_does_not_unpack_ends_the_connection_and_the_next_reads_on() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let id = Identity::generate("localhost").unwrap();
        let endpoint = {
            let _in = runtime.enter();
            server::endpoint("127.0.0.1:0".parse().unwrap(), &id).expect("a UDP socket on 127.0.0.1 (the macOS sandbox of an agent refuses it: run outside)")
        };
        let port = endpoint.local_addr().unwrap().port();
        let (closed_tx, closed) = mpsc::channel::<bool>();
        // The daemon: a frame, then a message out of the stream's history;
        // then, on the next connection, two frames in a history of its own.
        let daemon = runtime.spawn(async move {
            let pending = server::hello(endpoint.accept().await.unwrap()).await.unwrap();
            let peer = pending.answer(welcomed()).await.unwrap().unwrap();
            let (mut model, _back) = peer.open(Ch::Model).await.unwrap();
            let mut packer = Packer::new();
            let first = packer.pack(&frame_cbor(1));
            let bad = broken_after(&first);
            model.send(&scene::ToClient::Packed(first)).await.unwrap();
            model.send(&scene::ToClient::Packed(bad)).await.unwrap();
            let ended = tokio::time::timeout(LOOPBACK, peer.conn.closed()).await.is_ok();
            let _ = closed_tx.send(ended);

            let Some(incoming) = endpoint.accept().await else { return };
            let pending = server::hello(incoming).await.unwrap();
            let peer = pending.answer(welcomed()).await.unwrap().unwrap();
            let (mut model, _back) = peer.open(Ch::Model).await.unwrap();
            let mut packer = Packer::new();
            for serial in [1, 2] {
                model.send(&scene::ToClient::Packed(packer.pack(&frame_cbor(serial)))).await.unwrap();
            }
            peer.conn.closed().await;
        });
        let hello = || Hello::new(Auth::Token("tok".into()), peer(), vec![]);

        let net = connect("127.0.0.1".into(), port, id.fingerprint(), hello(), None, || {});
        let (news, dropped) = news_until(&net, |m| matches!(m, FromNet::Dropped(_)));
        assert!(matches!(news.first(), Some(FromNet::Answered(Answer::Welcome(_)))), "welcomed first: {:?}", kinds(&news));
        assert_eq!(serials(&news), [1], "the frame before the broken message is shown: {:?}", kinds(&news));
        assert!(
            dropped,
            "a model message that does not unpack must end the connection (FromNet::Dropped), so that the session comes back with a new history; \
             within {LOOPBACK:?} the window heard only {:?}: it would freeze on its last frame",
            kinds(&news)
        );
        let Some(FromNet::Dropped(why)) = news.last() else { unreachable!() };
        assert!(!why.is_empty(), "the reason goes with it, for the log and the connect page");
        assert_eq!(closed.recv_timeout(LOOPBACK), Ok(true), "the daemon's side of that connection is closed too: its Pack goes with it");
        drop(net);

        // The session comes back: a new connection, a new history.
        let net = connect("127.0.0.1".into(), port, id.fingerprint(), hello(), None, || {});
        let (news, both) = news_until(&net, |m| matches!(m, FromNet::Frame(f) if f.serial == 2));
        assert!(both, "on the new connection frames go on: {:?}", kinds(&news));
        assert_eq!(serials(&news), [1, 2], "each unpacks in the new connection's own history");
        assert!(!news.iter().any(|m| matches!(m, FromNet::Dropped(_))), "{:?}", kinds(&news));
        drop(net);
        daemon.abort();
        runtime.shutdown_background();
    }

    /// Windows and popups come and go all day on one connection: each has a
    /// stream of its own, and the transport lets 1024 be open at a time
    /// (`transport.rs`). A closed window's stream must be let go on this
    /// side too, or the 1025th window never shows (#2414).
    #[test]
    fn a_closed_windows_stream_is_let_go_so_that_more_than_1024_windows_open() {
        const WINDOWS: u64 = 1024 + 16;
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let id = Identity::generate("localhost").unwrap();
        let endpoint = {
            let _in = runtime.enter();
            server::endpoint("127.0.0.1:0".parse().unwrap(), &id).expect("a UDP socket on 127.0.0.1 (the macOS sandbox of an agent refuses it: run outside)")
        };
        let port = endpoint.local_addr().unwrap().port();
        let (opened_tx, opened) = mpsc::channel::<u64>();
        // The daemon, as `nova-remoted` does it: a stream per window, `Gone`
        // and its end when the window closes, the answers read to their end.
        let daemon = runtime.spawn(async move {
            let pending = server::hello(endpoint.accept().await.unwrap()).await.unwrap();
            let peer = pending.answer(welcomed()).await.unwrap().unwrap();
            for n in 1..=WINDOWS {
                let Ok(Ok((mut send, mut back))) = tokio::time::timeout(LOOPBACK, peer.open(Ch::Surface(SurfaceId(n)))).await else { break };
                let _ = opened_tx.send(n);
                send.send(&surface::ToClient::Gone { id: SurfaceId(n) }).await.unwrap();
                send.finish();
                tokio::spawn(async move { while let Ok(Some(_)) = back.next::<surface::ToServer>().await {} });
            }
            peer.conn.closed().await;
        });
        let hello = Hello::new(Auth::Token("tok".into()), peer(), vec![]);
        let net = connect("127.0.0.1".into(), port, id.fingerprint(), hello, None, || {});
        let mut last = 0;
        while let Ok(n) = opened.recv_timeout(LOOPBACK * 2) {
            last = n;
            if n == WINDOWS {
                break;
            }
        }
        assert_eq!(last, WINDOWS, "the daemon could open {last} windows' streams of {WINDOWS}: the closed ones still hold their places");
        drop(net);
        daemon.abort();
        runtime.shutdown_background();
    }

    /// A window whose stream ended and is opened anew (the same id) is
    /// answered on its new stream: the old one's end does not take it away.
    #[test]
    fn a_window_opened_anew_is_answered_on_its_new_stream() {
        const WIN: SurfaceId = SurfaceId(7);
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let id = Identity::generate("localhost").unwrap();
        let endpoint = {
            let _in = runtime.enter();
            server::endpoint("127.0.0.1:0".parse().unwrap(), &id).expect("a UDP socket on 127.0.0.1 (the macOS sandbox of an agent refuses it: run outside)")
        };
        let port = endpoint.local_addr().unwrap().port();
        let (heard_tx, heard) = mpsc::channel::<(u32, Option<surface::ToServer>)>();
        let daemon = runtime.spawn(async move {
            let pending = server::hello(endpoint.accept().await.unwrap()).await.unwrap();
            let peer = pending.answer(welcomed()).await.unwrap().unwrap();
            for round in 1..=20u32 {
                let (mut old, mut old_back) = peer.open(Ch::Surface(WIN)).await.unwrap();
                old.send(&surface::ToClient::Gone { id: WIN }).await.unwrap();
                old.finish();
                let (mut new, mut back) = peer.open(Ch::Surface(WIN)).await.unwrap();
                new.send(&surface::ToClient::Size { id: WIN, width: round, height: 1, scale: 1.0 }).await.unwrap();
                // The old stream's answers end; the new one's come.
                while let Ok(Some(_)) = old_back.next::<surface::ToServer>().await {}
                let answer = tokio::time::timeout(LOOPBACK, back.next::<surface::ToServer>()).await.ok().and_then(|m| m.ok().flatten());
                let _ = heard_tx.send((round, answer));
                new.send(&surface::ToClient::Gone { id: WIN }).await.unwrap();
                new.finish();
                while let Ok(Some(_)) = back.next::<surface::ToServer>().await {}
            }
            peer.conn.closed().await;
        });
        let hello = Hello::new(Auth::Token("tok".into()), peer(), vec![]);
        let net = connect("127.0.0.1".into(), port, id.fingerprint(), hello, None, || {});
        for round in 1..=20u32 {
            let (news, sized) = news_until(&net, |m| matches!(m, FromNet::Size { width, .. } if *width == round));
            assert!(sized, "round {round}: the window opened anew is told: {:?}", kinds(&news));
            // Said until heard: an answer sent before the connection's loop
            // took the new stream in has nowhere to go, as on any first frame.
            let deadline = std::time::Instant::now() + LOOPBACK * 2;
            let answer = loop {
                net.send(ToNet::Surface(surface::ToServer::Presented { id: WIN, serial: u64::from(round) }));
                match heard.recv_timeout(Duration::from_millis(50)) {
                    Ok(answer) => break answer,
                    Err(_) if std::time::Instant::now() < deadline => {}
                    Err(_) => panic!("round {round}: the daemon heard no answer on the window's new stream"),
                }
            };
            assert_eq!(answer, (round, Some(surface::ToServer::Presented { id: WIN, serial: u64::from(round) })), "answered on the new stream");
        }
        drop(net);
        daemon.abort();
        runtime.shutdown_background();
    }

    /// The code of a file, without its tests.
    fn code(source: &str) -> &str {
        source.split("#[cfg(test)]\nmod tests").next().unwrap()
    }

    #[test]
    fn the_window_and_the_tap_say_hello_with_this_peer() {
        // One place says what this client takes: the window's hello and
        // the sound tap's do not drift apart.
        for (file, source) in [("live.rs", include_str!("live.rs")), ("tap.rs", include_str!("tap.rs"))] {
            let code = code(source);
            assert!(code.contains("net::peer()"), "{file} builds its hello from net::peer()");
            assert!(!code.contains("Peer {"), "{file} writes no Peer of its own");
        }
    }

    // ---- logs ----

    /// Every event logged while it is the subscriber: its level and fields.
    struct Catch(Arc<Lock<Vec<(Level, String)>>>);

    struct Text(String);

    impl tracing::field::Visit for Text {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.push_str(&format!("{}={:?} ", field.name(), value));
        }
    }

    impl tracing::Subscriber for Catch {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0.lock().unwrap().push((*event.metadata().level(), text.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The process-wide subscriber: drops everything, but answers every
    /// callsite "sometimes", so that a line first reached by a test with
    /// no `Catch` is not cached as "never" for the test that catches it
    /// (as in nova-remoted surfaces.rs).
    struct Quiet;

    impl tracing::Subscriber for Quiet {
        fn register_callsite(&self, _: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
            tracing::subscriber::Interest::sometimes()
        }
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            false
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {}
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    static QUIET: std::sync::Once = std::sync::Once::new();

    fn logged<T>(run: impl FnOnce() -> T) -> (T, Vec<(Level, String)>) {
        QUIET.call_once(|| {
            let _ = tracing::subscriber::set_global_default(Quiet);
        });
        let lines = Arc::new(Lock::new(Vec::new()));
        let out = tracing::subscriber::with_default(Catch(lines.clone()), run);
        let lines = lines.lock().unwrap().clone();
        (out, lines)
    }

    fn warnings(lines: &[(Level, String)]) -> Vec<&String> {
        lines.iter().filter(|(l, _)| *l == Level::WARN).map(|(_, t)| t).collect()
    }

    // ---- У3d ----
    //
    // The window's decoder lives in its record next to the canvas and goes
    // to `Canvas::apply_with`: `applied(canvas, decoder, pending, id, tiles)`,
    // the decoder a `&mut dyn FrameDecoder`. On `Size` the canvas is made
    // anew and the decoder stays. A refused H.264 frame is warned with the
    // window, its `stream` and `seq` (fields of those names) and the
    // decoder's text (its OSStatus): once per broken stream, with one
    // `Resend`; the stream's frames after it are thrown away with no warn
    // and no `Resend`.

    use nova_remote_tiles::FrameDecoder;

    /// A decoder that paints each frame one grey, or fails with `fail`.
    struct Grey {
        size: (u32, u32),
        fail: Option<&'static str>,
    }

    impl FrameDecoder for Grey {
        fn start(&mut self, _: &[u8], _: &[u8], width: u32, height: u32) -> Result<(), String> {
            self.size = (width, height);
            Ok(())
        }
        fn frame(&mut self, _: &[u8]) -> Result<Vec<u8>, String> {
            if let Some(why) = self.fail {
                return Err(why.into());
            }
            Ok(vec![0x80; self.size.0 as usize * self.size.1 as usize * 4])
        }
    }

    fn h264(stream: u32, seq: u32, rect: Rect) -> surface::Tile {
        let (sps, pps) = if seq == 0 { (vec![0x67, 0x42], vec![0x68, 0xCE]) } else { (vec![], vec![]) };
        surface::Tile::H264 { rect, stream, seq, sps, pps, data: vec![0, 0, 0, 1, 0x41] }
    }

    #[test]
    fn h264_a_refused_frame_is_warned_once_with_window_stream_and_seq() {
        const WHY: &str = "VTDecompressionSessionDecodeFrame: OSStatus -12909";
        let rect = Rect::new(0, 0, 16, 16);
        let mut canvas = Canvas::new(16, 16);
        let mut pending = Pending::default();
        let mut vt = Grey { size: (0, 0), fail: Some(WHY) };
        let id = SurfaceId(5);

        let (resend, lines) = logged(|| applied(&mut canvas, &mut vt, &mut pending, id, &[h264(7, 0, rect)]));
        assert!(resend, "a key the decoder refuses asks for the window again");
        let warned = warnings(&lines);
        assert_eq!(warned.len(), 1, "warned once: {lines:?}");
        for part in ["SurfaceId(5)", "stream=7", "seq=0", "-12909"] {
            assert!(warned[0].contains(part), "the warn names {part}: {}", warned[0]);
        }

        vt.fail = None;
        let (resend, lines) = logged(|| applied(&mut canvas, &mut vt, &mut pending, id, &[h264(7, 1, rect), h264(7, 2, rect)]));
        assert!(!resend, "the broken stream's frames ask nothing more");
        assert_eq!(warnings(&lines), Vec::<&String>::new(), "and are thrown away with no warn");

        let (resend, lines) = logged(|| applied(&mut canvas, &mut vt, &mut pending, id, &[h264(3, 0, rect)]));
        assert!(!resend, "a late key of a stream below asks nothing");
        assert_eq!(warnings(&lines).len(), 1, "but is warned: {lines:?}");

        let _ = pending.take(&canvas);
        assert!(!applied(&mut canvas, &mut vt, &mut pending, id, &[h264(8, 0, rect)]), "a key of a stream above draws");
        assert_eq!(pending.take(&canvas).rects.iter().map(|(r, _)| *r).collect::<Vec<_>>(), [rect], "and goes up");
        assert!(canvas.pixels.iter().all(|&b| b == 0x80), "with the decoder's rows");
    }

    /// The pixel at (`x`, `y`) of a window as an upload brings it.
    #[cfg(target_os = "macos")]
    fn uploaded(upload: &Upload, x: u32, y: u32) -> Option<[u8; 4]> {
        upload.rects.iter().rev().find_map(|(r, px)| {
            let inside = x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h;
            inside.then(|| {
                let i = (((y - r.y) * r.w + (x - r.x)) * 4) as usize;
                px[i..i + 4].try_into().unwrap()
            })
        })
    }

    // The daemon sizes a window, sends a key frame of VideoToolbox's
    // stream, sizes it again bigger and sends a key of a new stream: both
    // commits come up with the patches' colours, and nothing is asked again.
    #[cfg(target_os = "macos")]
    #[test]
    fn h264_size_then_key_decodes() {
        crate::h264::warm();
        use crate::h264_tests::{patch_middles, stream, tile, PATCHES_1280, PATCHES_640};
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let ident = Identity::generate("localhost").unwrap();
        let endpoint = {
            let _in = runtime.enter();
            server::endpoint("127.0.0.1:0".parse().unwrap(), &ident).expect("a UDP socket on 127.0.0.1 (the macOS sandbox of an agent refuses it: run outside)")
        };
        let port = endpoint.local_addr().unwrap().port();
        let win = SurfaceId(9);
        let daemon = runtime.spawn(async move {
            let pending = server::hello(endpoint.accept().await.unwrap()).await.unwrap();
            let peer = pending.answer(welcomed()).await.unwrap().unwrap();
            let (mut pixels, _back) = peer.open(Ch::Surface(win)).await.unwrap();
            for (serial, (bytes, w, h)) in [(PATCHES_640, 640, 360), (PATCHES_1280, 1280, 720)].into_iter().enumerate() {
                pixels.send(&surface::ToClient::Size { id: win, width: w, height: h, scale: 1.0 }).await.unwrap();
                let key = tile(&stream(bytes), serial as u32 + 1, 0, Rect::new(0, 0, w, h));
                let update = surface::SurfaceUpdate { id: win, serial: serial as u64 + 1, tiles: vec![key], done: true, at_us: 0 };
                pixels.send(&surface::ToClient::Update(update)).await.unwrap();
            }
            peer.conn.closed().await;
        });
        let hello = Hello::new(Auth::Token("tok".into()), peer(), vec![]);
        let net = connect("127.0.0.1".into(), port, ident.fingerprint(), hello, None, || {});
        let (news, both) = news_until(&net, |m| matches!(m, FromNet::Committed { serial: 2, .. } | FromNet::Resend(_)));
        assert!(both, "both commits come up: {:?}", kinds(&news));
        assert!(!news.iter().any(|m| matches!(m, FromNet::Resend(_))), "nothing asked again: {:?}", kinds(&news));
        let commits: Vec<&Upload> = news.iter().filter_map(|m| if let FromNet::Committed { upload, .. } = m { Some(upload) } else { None }).collect();
        assert_eq!(commits.len(), 2, "{:?}", kinds(&news));
        for (upload, (w, h)) in commits.into_iter().zip([(640, 360), (1280, 720)]) {
            for (name, x, y, bgr) in patch_middles(w, h, 0) {
                let got = uploaded(upload, x, y).unwrap_or_else(|| panic!("{w}x{h}: ({x}, {y}) not uploaded"));
                let near = (0..3).all(|c| got[c].abs_diff(bgr[c]) <= 3) && got[3] == 255;
                assert!(near, "{w}x{h}: {name} at ({x}, {y}) is {got:?}, the source {bgr:?}");
            }
        }
        drop(net);
        daemon.abort();
        runtime.shutdown_background();
    }
}
