// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Remote Navision client with no window, for `scripts/check-remote`:
//! it speaks the wire as the macOS client does (handshake, the scene, each
//! window's tiles put together, input, a reconnect by ticket) and says
//! what it heard, one line per event. Not shipped with NovaOS:
//!
//! ```text
//! cargo build --release -p nova-remoted --example remote_probe
//! remote_probe --attach "$(nova-remote attach)" [--screen WxH@SCALE] [--packed] [--no-jpeg] [--h264]
//! ```
//!
//! It says in the hello that it decodes JPEG (`Peer.decodes`), as the
//! macOS client does: a window's video region then comes as `Tile::Jpeg`,
//! put together as the client does (`nova_remote_tiles::Canvas`).
//! `--no-jpeg`: an older client that does not, all of it without loss.
//! `--h264`: it says H.264 first (`decodes: [H264, Jpeg]`), as the Mac
//! client does: the region then comes as `Tile::H264`, decoded with
//! openh264 (`nova_remote_tiles::h264::OpenH264`, `h264-test`). A tile
//! refused that asks for the window again is a `Resend`, as the client's.
//!
//! `--packed`: say in the hello that it takes `Packed` (`Peer.takes`), as
//! the macOS client does: the model stream and each window's scene frames
//! then come as zstd with the stream's own history, and the probe unpacks
//! them as the client does (`nova-remote-app` net.rs, `Unpack`).
//!
//! Commands on stdin, one per line: `key CODE` (pressed and released),
//! `move X Y`, `click X Y`, `hide ID`, `show ID`, `dump ID PATH` (the
//! window's pixels as put together, rows of B, G, R, A), `stats` (updates
//! and bytes per window since the last `stats`), `press X Y` and `release
//! X Y` (the left button alone), `reconnect` (leave and come back with the
//! ticket, drawing what it drew; `reconnect draws`: come back as a client
//! that draws the Dock, the dragged window, the menus and NovaOS's own apps
//! itself, [`Draws::ALL`]; `reconnect pixels`: as an older client that
//! draws nothing itself, its apps' windows as pixels), `quit`.
//!
//! Lines on stdout: `welcome SESSION`, `size ID W H SCALE`,
//! `update ID SERIAL TILES BYTES` per commit shown (before it, `jpeg ID
//! SERIAL STRIPS BYTES QUALITY` when the commit carried JPEG: its strips,
//! their bytes and the lowest quality; `h264 ID SERIAL FRAMES BYTES KEYS`
//! when it carried H.264), `refused ID RESEND WHY` per tile refused,
//! `frame SCREEN SERIAL
//! PIECES BYTES PLACES…` per scene frame shown (a place is `window@x,y,w,h`),
//! `local SCREEN SERIAL DOCK MODEL MOVING EDITS` after a frame that carries
//! the client's own parts (`dock=AT`, `model=WINDOWS` when the Dock's model
//! came, `moving=WINDOW@SEQ`, `-` for what it does not carry; EDITS: the
//! pieces the frame took out and put in), `parts SCREEN SERIAL EDITS
//! PART@AT,… MODEL,…` after a frame with the slots of the other parts the
//! client draws (`-` for none) and the models that came (the menus' as
//! `Menus[KIND+…]`, the kinds open; `Control:open`, `Command:open:TEXT`,
//! `Command:launched`…),
//! `scene ID SERIAL EPOCH KIND BYTES` per app frame (`AppFrame`) done,
//! KIND `whole` or `delta` (of its first part, unpacked), BYTES of all
//! its parts on the wire, RAW of all its parts with their bodies unpacked
//! (BYTES when nothing came packed); `blob ID BYTES`, `gone ID`, `dumped ID W H`, `stats ID UPDATES BYTES`,
//! `bye REASON`, `error …`; about once a second while commits come,
//! `METRIC fps=… inflight=… bytes=… jitter=… past_reach=…` ([`Metric`]). Every commit and frame is acknowledged as shown
//! at once (an app's frame too), so the server sends as fast as it draws.

use nova_remote_link::{Client, Incoming, Sender};
use nova_remote_protocol::{
    blob::{Blob, BlobId, Want},
    control::ServerControl,
    hello::{Attach, Codec, Screen, Takes},
    input::button,
    scene::{self, local::Draws, Lenient, Piece},
    surface::{self, SurfaceId},
    wire, Answer, Auth, Channel, Hello, Input, Key, Peer, PointerMotion,
};
use nova_remote_tiles::{h264::OpenH264, Canvas};
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::{mpsc, Mutex as AsyncMutex};

fn say(line: std::fmt::Arguments) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_fmt(line);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

/// What the probe holds across reconnects.
#[derive(Default)]
struct Held {
    canvases: HashMap<u64, Canvas>,
    /// Updates and bytes per window since the last `stats`.
    counts: HashMap<u64, (u64, u64)>,
    blobs: HashSet<BlobId>,
    /// Whether the next hello says it draws its own parts.
    draws: bool,
    /// Per app window: the kind of its frame's first part, and the bytes
    /// of the parts so far on the wire and unpacked, until its last part.
    scenes: HashMap<u64, (&'static str, usize, usize)>,
    /// Whether the hello says it takes `Packed` (`--packed`).
    packed: bool,
    /// Whether the hello says it decodes JPEG (not `--no-jpeg`).
    jpeg: bool,
    /// Whether the hello says it decodes H.264 (`--h264`).
    h264: bool,
    metric: Metric,
}

/// How evenly windows' commits come, for the `METRIC` line: `fps`, the
/// commits a second (all windows); `inflight`, the most commits of one
/// window that came within one frame of 60 Hz (bunched by the way);
/// `bytes`, theirs on the wire; `jitter`, the spread (standard deviation,
/// ms) of the intervals between one window's commits as they came;
/// `past_reach`, 0: the probe does not scroll.
#[derive(Default)]
struct Metric {
    since: Option<Instant>,
    commits: u64,
    bytes: u64,
    inflight: u32,
    /// Per window: when its last commit came, and when the frame it came
    /// in began and how many came in it.
    last: HashMap<u64, (Instant, Instant, u32)>,
    gaps: Vec<f64>,
}

impl Metric {
    const FRAME: f64 = 1000.0 / 60.0;

    fn commit(&mut self, id: u64, bytes: usize, now: Instant) {
        let since = *self.since.get_or_insert(now);
        self.commits += 1;
        self.bytes += bytes as u64;
        let (begun, together) = match self.last.get(&id) {
            Some(&(at, begun, n)) => {
                self.gaps.push(now.saturating_duration_since(at).as_secs_f64() * 1000.0);
                if now.saturating_duration_since(begun).as_secs_f64() * 1000.0 < Self::FRAME { (begun, n + 1) } else { (now, 1) }
            }
            None => (now, 1),
        };
        self.last.insert(id, (now, begun, together));
        self.inflight = self.inflight.max(together);
        let took = now.saturating_duration_since(since).as_secs_f64();
        if took < 1.0 {
            return;
        }
        let n = self.gaps.len().max(1) as f64;
        let mean = self.gaps.iter().sum::<f64>() / n;
        let jitter = (self.gaps.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / n).sqrt();
        say(format_args!("METRIC fps={:.1} inflight={} bytes={} jitter={jitter:.2} past_reach=0", self.commits as f64 / took, self.inflight, self.bytes));
        *self = Self { since: Some(now), last: std::mem::take(&mut self.last), ..Self::default() };
    }
}

type Shared = Arc<Mutex<Held>>;
/// The senders of windows' streams (for `hide` and `show`, and to say a
/// commit was shown), and of the blob channel (to ask for pixels).
#[derive(Clone, Default)]
struct Streams {
    windows: Arc<AsyncMutex<HashMap<u64, Sender>>>,
    blobs: Arc<AsyncMutex<Option<Sender>>>,
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    let mut attach = None;
    let mut packed = false;
    let mut jpeg = true;
    let mut h264 = false;
    let mut screen = Screen { id: "probe-1".into(), width: 1280, height: 800, scale: 1.0, refresh_mhz: 60_000, primary: true };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--attach" => attach = Some(serde_json::from_str::<Attach>(args.next().as_deref().unwrap_or_default())?),
            "--screen" => {
                let v = args.next().unwrap_or_default();
                let (size, scale) = v.split_once('@').unwrap_or((&v, "1"));
                let (w, h) = size.split_once('x').ok_or_else(|| anyhow::anyhow!("--screen WxH@SCALE"))?;
                (screen.width, screen.height, screen.scale) = (w.parse()?, h.parse()?, scale.parse()?);
            }
            "--packed" => packed = true,
            "--no-jpeg" => jpeg = false,
            "--h264" => h264 = true,
            _ => anyhow::bail!("unknown option {a}"),
        }
    }
    let attach = attach.ok_or_else(|| anyhow::anyhow!("--attach JSON, as nova-remote attach prints it"))?;
    let addr = SocketAddr::from(([127, 0, 0, 1], attach.port));
    let held: Shared = Arc::new(Mutex::new(Held { packed, jpeg, h264, ..Held::default() }));
    let start = Instant::now();
    let (commands, mut rx) = mpsc::unbounded_channel::<String>();
    // Stdin on a thread of its own: it blocks.
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if commands.send(line).is_err() {
                return;
            }
        }
    });
    let mut auth = Auth::Token(attach.token.clone());
    loop {
        // Until `reconnect draws` it draws nothing itself (`Peer::draws`): the whole scene comes, as to an older client.
        let (draws, packed, jpeg, h264) = {
            let held = held.lock().expect("the probe's state");
            (if held.draws { Draws::ALL } else { Draws::default() }, held.packed, held.jpeg, held.h264)
        };
        let takes = Takes { packed, parts: false };
        // As the macOS client (`nova-remote-app` net.rs): video regions as H.264 (`--h264`), else JPEG.
        let decodes = [(h264, Codec::H264), (jpeg, Codec::Jpeg)].into_iter().filter(|(on, _)| *on).map(|(_, c)| Lenient::Known(c)).collect();
        let (name, build, os, host) = ("probe".into(), "0".into(), "linux".into(), "localhost".into());
        let me = Peer { name, build, os, host, draws, hears: vec![], takes, decodes, ..Peer::default() };
        let hello = Hello::new(auth.clone(), me, vec![screen.clone()]);
        let (answer, client) = Client::connect(addr, &attach.fingerprint, &hello).await?;
        let ticket = match answer {
            Answer::Welcome(w) => {
                say(format_args!("welcome {}", w.session));
                w.ticket
            }
            Answer::Refused(why) => {
                say(format_args!("bye refused {why:?}"));
                return Ok(());
            }
        };
        match session(client, ticket, &held, &mut rx, start).await? {
            Some(ticket) => auth = Auth::Ticket(ticket),
            None => return Ok(()),
        }
    }
}

/// One connection, until `reconnect` (the ticket to come back with) or the
/// end (`None`).
async fn session(client: Client, mut ticket: String, held: &Shared, rx: &mut mpsc::UnboundedReceiver<String>, start: Instant) -> anyhow::Result<Option<String>> {
    let Client { conn, control: (_control_out, mut control_in), .. } = client;
    let streams = Streams::default();
    let mut input = nova_remote_link::stream::open_uni(&conn, Channel::Input).await?;
    let mut seq = 0u32;
    let mut control_open = true;
    let time = || start.elapsed().as_millis() as u32;
    loop {
        tokio::select! {
            incoming = nova_remote_link::stream::accept(&conn) => match incoming {
                Ok(incoming) => {
                    let (held, streams) = (held.clone(), streams.clone());
                    tokio::spawn(async move {
                        if let Err(err) = channel(incoming, held, streams).await {
                            say(format_args!("error stream: {err}"));
                        }
                    });
                }
                Err(err) => {
                    say(format_args!("bye {err}"));
                    return Ok(None);
                }
            },
            msg = control_in.next::<ServerControl>(), if control_open => match msg {
                Ok(Some(ServerControl::Ticket(t))) => ticket = t,
                Ok(Some(ServerControl::Bye(why))) => say(format_args!("bye {why:?}")),
                // Closed: the connection's end comes as the accept's error.
                Ok(None) | Err(_) => control_open = false,
            },
            line = rx.recv() => {
                let Some(line) = line else { return Ok(None) };
                let words: Vec<&str> = line.split_whitespace().collect();
                let num = |i: usize| words.get(i).and_then(|w| w.parse::<f64>().ok()).unwrap_or(0.0);
                // Ids as they are: a surface's name can be past what an f64 holds exactly.
                let id = || words.get(1).and_then(|w| w.parse::<u64>().ok()).unwrap_or(0);
                match words.first().copied() {
                    Some("key") => {
                        let key = Key(num(1) as u32);
                        input.send(&Input::Key { key, pressed: true, time: time() }).await?;
                        input.send(&Input::Key { key, pressed: false, time: time() }).await?;
                    }
                    Some("move") => {
                        seq += 1;
                        conn.send_datagram(wire::encode(&PointerMotion { seq, x: num(1), y: num(2), time: time() })?.into())?;
                    }
                    Some("click") => {
                        for pressed in [true, false] {
                            input.send(&Input::Button { button: button::LEFT, pressed, x: num(1), y: num(2), time: time() }).await?;
                        }
                    }
                    Some(word @ ("press" | "release")) => {
                        input.send(&Input::Button { button: button::LEFT, pressed: word == "press", x: num(1), y: num(2), time: time() }).await?;
                    }
                    Some(word @ ("hide" | "show")) => {
                        let id = id();
                        match streams.windows.lock().await.get_mut(&id) {
                            Some(send) => send.send(&surface::ToServer::Visible { id: SurfaceId(id), visible: word == "show" }).await?,
                            None => say(format_args!("error no window {id}")),
                        }
                    }
                    Some("dump") => {
                        let id = id();
                        let path = words.get(2).copied().unwrap_or("/dev/null");
                        let held = held.lock().expect("the probe's state");
                        match held.canvases.get(&id) {
                            Some(c) => {
                                std::fs::write(path, &c.pixels)?;
                                say(format_args!("dumped {id} {} {}", c.width, c.height));
                            }
                            None => say(format_args!("error no window {id}")),
                        }
                    }
                    Some("stats") => {
                        let mut held = held.lock().expect("the probe's state");
                        for (id, (updates, bytes)) in held.counts.drain() {
                            say(format_args!("stats {id} {updates} {bytes}"));
                        }
                        say(format_args!("stats end"));
                    }
                    Some("reconnect") => {
                        let mut held = held.lock().expect("the probe's state");
                        match words.get(1).copied() {
                            Some("draws") => held.draws = true,
                            Some("pixels") => held.draws = false,
                            _ => {}
                        }
                        // Parts of a frame the connection did not finish never finish.
                        held.scenes.clear();
                        drop(held);
                        conn.close(0u32.into(), b"reconnect");
                        return Ok(Some(ticket));
                    }
                    Some("quit") => {
                        conn.close(0u32.into(), b"bye");
                        return Ok(None);
                    }
                    _ => say(format_args!("error unknown command {line}")),
                }
            }
        }
    }
}

/// A channel the server opened.
async fn channel(incoming: Incoming, held: Shared, streams: Streams) -> anyhow::Result<()> {
    let Incoming { channel, send, mut recv } = incoming;
    #[allow(unused_mut)] // sent on in the model's branch, kept by the others
    let mut send = send.ok_or_else(|| anyhow::anyhow!("{channel:?} came one-way"))?;
    match channel {
        Channel::Surface(SurfaceId(id)) => {
            streams.windows.lock().await.insert(id, send);
            // The window's stream's own zstd history (`--packed`).
            let mut unpack = Unpack::default();
            // The window's H.264 stream, one session per key frame.
            let mut decoder = OpenH264::new();
            let (mut tiles, mut bytes) = (0usize, 0usize);
            // The commit's H.264 so far: frames, bytes, key frames.
            let (mut frames, mut h264_bytes, mut keys) = (0usize, 0usize, 0usize);
            // The commit's JPEG so far: strips, bytes, the lowest quality.
            let (mut strips, mut jpeg_bytes, mut quality) = (0usize, 0usize, u8::MAX);
            while let Some(msg) = recv.next::<surface::ToClient>().await? {
                match msg {
                    surface::ToClient::Size { id: SurfaceId(id), width, height, scale } => {
                        held.lock().expect("the probe's state").canvases.insert(id, Canvas::new(width, height));
                        say(format_args!("size {id} {width} {height} {scale}"));
                    }
                    surface::ToClient::Update(update) => {
                        bytes += wire::encode(&update).map_or(0, |b| b.len());
                        tiles += update.tiles.len();
                        let mut resend = false;
                        {
                            let mut held = held.lock().expect("the probe's state");
                            let Some(canvas) = held.canvases.get_mut(&update.id.0) else { anyhow::bail!("an update before its size") };
                            for tile in &update.tiles {
                                match canvas.apply_with(tile, &mut decoder) {
                                    Ok(()) => {}
                                    Err(err) if err.asks_resend() || matches!(tile, surface::Tile::H264 { .. }) => {
                                        say(format_args!("refused {} {} {err}", update.id.0, err.asks_resend()));
                                        resend |= err.asks_resend();
                                    }
                                    Err(err) => return Err(err.into()),
                                }
                                match tile {
                                    surface::Tile::Jpeg { quality: q, data, .. } => {
                                        (strips, jpeg_bytes, quality) = (strips + 1, jpeg_bytes + data.len(), quality.min(*q));
                                    }
                                    surface::Tile::H264 { sps, pps, data, .. } => {
                                        (frames, h264_bytes) = (frames + 1, h264_bytes + sps.len() + pps.len() + data.len());
                                        keys += usize::from(!sps.is_empty());
                                    }
                                    _ => {}
                                }
                            }
                            if update.done {
                                let count = held.counts.entry(update.id.0).or_default();
                                count.0 += 1;
                                count.1 += bytes as u64;
                                held.metric.commit(update.id.0, bytes, Instant::now());
                            }
                        }
                        if resend {
                            if let Some(send) = streams.windows.lock().await.get_mut(&update.id.0) {
                                send.send(&surface::ToServer::Resend { id: update.id }).await?;
                            }
                        }
                        if update.done {
                            if strips > 0 {
                                say(format_args!("jpeg {} {} {strips} {jpeg_bytes} {quality}", update.id.0, update.serial));
                            }
                            if frames > 0 {
                                say(format_args!("h264 {} {} {frames} {h264_bytes} {keys}", update.id.0, update.serial));
                            }
                            say(format_args!("update {} {} {tiles} {bytes}", update.id.0, update.serial));
                            (tiles, bytes, strips, jpeg_bytes, quality) = (0, 0, 0, 0, u8::MAX);
                            (frames, h264_bytes, keys) = (0, 0, 0);
                            if let Some(send) = streams.windows.lock().await.get_mut(&update.id.0) {
                                send.send(&surface::ToServer::Presented { id: update.id, serial: update.serial }).await?;
                            }
                        }
                    }
                    surface::ToClient::Gone { id } => say(format_args!("gone {}", id.0)),
                    surface::ToClient::Scene(mut frame) => {
                        let bytes = wire::encode(&frame).map_or(0, |b| b.len());
                        if let surface::AppBody::Packed(packed) = &frame.body {
                            let cbor = unpack.unpack(packed).map_err(|err| {
                                anyhow::anyhow!("a packed scene frame of window {} (serial {}) does not unpack in its stream's history: {err}", frame.id.0, frame.serial)
                            })?;
                            frame.body = match wire::decode::<surface::AppBody>(&cbor) {
                                Ok(surface::AppBody::Packed(inner)) => {
                                    anyhow::bail!("a packed scene frame of window {} holds a packed body ({} bytes)", frame.id.0, inner.len())
                                }
                                Ok(body) => body,
                                Err(err) => anyhow::bail!("a packed scene frame of window {} does not read ({} bytes): {err}", frame.id.0, cbor.len()),
                            };
                        }
                        let raw = wire::encode(&frame).map_or(0, |b| b.len());
                        let kind = match frame.body {
                            surface::AppBody::Whole(_) => "whole",
                            surface::AppBody::Delta(_) => "delta",
                            surface::AppBody::Packed(_) => "packed",
                        };
                        let (kind, bytes, raw) = {
                            let mut held = held.lock().expect("the probe's state");
                            let part = held.scenes.entry(frame.id.0).or_insert((kind, 0, 0));
                            part.1 += bytes;
                            part.2 += raw;
                            let got = *part;
                            if frame.done {
                                held.scenes.remove(&frame.id.0);
                            }
                            got
                        };
                        if frame.done {
                            say(format_args!("scene {} {} {} {kind} {bytes} {raw}", frame.id.0, frame.serial, frame.epoch));
                            if let Some(send) = streams.windows.lock().await.get_mut(&frame.id.0) {
                                send.send(&surface::ToServer::Presented { id: frame.id, serial: frame.serial }).await?;
                            }
                        }
                    }
                }
            }
        }
        Channel::Model => {
            let mut lists: HashMap<String, Vec<Lenient<Piece>>> = HashMap::new();
            // The model stream's own zstd history (`--packed`).
            let mut unpack = Unpack::default();
            while let Some(msg) = recv.next::<scene::ToClient>().await? {
                let frame = match msg {
                    scene::ToClient::Frame(frame) => frame,
                    scene::ToClient::Packed(bytes) => {
                        let cbor = unpack
                            .unpack(&bytes)
                            .map_err(|err| anyhow::anyhow!("a packed model message ({} bytes) does not unpack in the stream's history: {err}", bytes.len()))?;
                        match wire::decode::<scene::ToClient>(&cbor) {
                            Ok(scene::ToClient::Frame(frame)) => frame,
                            Ok(scene::ToClient::Packed(inner)) => anyhow::bail!("a packed model message holds a packed one ({} bytes)", inner.len()),
                            Err(err) => {
                                tracing::debug!(%err, len = cbor.len(), "probe: skipped a packed model message it does not read");
                                continue;
                            }
                        }
                    }
                };
                let bytes = wire::encode(&frame).map_or(0, |b| b.len());
                let list = lists.entry(frame.screen.clone()).or_default();
                // Pieces the frame changed: those it takes out and those it puts in.
                let edits = list.len().saturating_sub((frame.prims.front + frame.prims.back) as usize) + frame.prims.middle.len();
                if frame.prims.apply(list).is_err() {
                    send.send(&scene::ToServer::Resync { screen: frame.screen.clone() }).await?;
                    continue;
                }
                let want: Vec<BlobId> = {
                    let mut held = held.lock().expect("the probe's state");
                    let mut want = Vec::new();
                    for piece in list.iter().filter_map(Lenient::known) {
                        if let Piece::Bitmap { bitmap, .. } = piece {
                            if held.blobs.insert(bitmap.blob) {
                                want.push(bitmap.blob);
                            }
                        }
                    }
                    want
                };
                if !want.is_empty() {
                    if let Some(blobs) = streams.blobs.lock().await.as_mut() {
                        blobs.send(&Want::Blobs(want)).await?;
                    }
                }
                let places: Vec<String> = frame
                    .places
                    .iter()
                    .map(|p| format!("{}@{},{},{},{}", p.window.0, p.rect.x, p.rect.y, p.rect.w, p.rect.h))
                    .collect();
                say(format_args!("frame {} {} {} {bytes} {}", frame.screen, frame.serial, list.len(), places.join(" ")));
                if frame.dock.is_some() || frame.moving.is_some() {
                    let dock = frame.dock.as_ref().map_or("-".into(), |d| format!("dock={}", d.at));
                    let model = frame.dock.as_ref().and_then(|d| d.model.as_ref()).map_or("-".into(), |m| format!("model={}", m.windows.len()));
                    let moving = frame.moving.as_ref().map_or("-".into(), |m| format!("moving={}@{}", m.window.0, m.seq));
                    say(format_args!("local {} {} {dock} {model} {moving} {edits}", frame.screen, frame.serial));
                }
                if !frame.slots.is_empty() || !frame.models.is_empty() {
                    // Where each part goes, and the models that came (a menu's by its kinds open).
                    let slots: Vec<String> = frame.slots.iter().map(|s| format!("{:?}@{}", s.part, s.at)).collect();
                    let models: Vec<String> = frame.models.iter().map(model_name).collect();
                    let (slots, models) = (or_dash(slots.join(",")), or_dash(models.join(",")));
                    say(format_args!("parts {} {} {edits} {slots} {models}", frame.screen, frame.serial));
                }
                send.send(&scene::ToServer::Shown { screen: frame.screen, serial: frame.serial }).await?;
            }
        }
        Channel::Blobs => {
            *streams.blobs.lock().await = Some(send);
            while let Some(blob) = recv.next::<Blob>().await? {
                match blob {
                    Blob::Bytes { id, bytes } if id.matches(&bytes) => say(format_args!("blob {} {}", id.hex(), bytes.len())),
                    Blob::Bytes { id, .. } => say(format_args!("error blob {} does not match its hash", id.hex())),
                    Blob::Missing(id) => say(format_args!("blob {} missing", id.hex())),
                    Blob::Part { hash, part, of, .. } => tracing::debug!(blob = hash.hex(), part, of, "probe: a part of a blob, not joined"),
                }
            }
        }
        other => say(format_args!("error unexpected channel {other:?}")),
    }
    Ok(())
}

/// One stream's zstd with its history, as the client reads it
/// (`nova-remote-app` net.rs): the daemon flushes the stream's one zstd
/// frame at the end of every message, so each unpacks whole on arrival.
#[derive(Default)]
struct Unpack(Option<zstd::stream::write::Decoder<'static, Vec<u8>>>);

impl Unpack {
    fn unpack(&mut self, packed: &[u8]) -> std::io::Result<Vec<u8>> {
        let decoder = match self.0.take() {
            Some(decoder) => decoder,
            None => zstd::stream::write::Decoder::new(Vec::new())?,
        };
        let decoder = self.0.insert(decoder);
        decoder.write_all(packed)?;
        decoder.flush()?;
        Ok(std::mem::take(decoder.get_mut()))
    }
}

/// A part's model, named for a `parts` line: the menus' with the kinds open,
/// the control centre's and the command bar's with what they show.
fn model_name(model: &scene::local::Model) -> String {
    use scene::local::command::BarState;
    match model {
        scene::local::Model::Menus(m) => format!("Menus[{}]", m.open.iter().map(|o| format!("{:?}", o.kind())).collect::<Vec<_>>().join("+")),
        scene::local::Model::Control(c) => format!("Control:{}", if c.open { "open" } else { "closed" }),
        scene::local::Model::Command(c) => match c.state {
            BarState::Open => format!("Command:open:{}", c.text.replace([' ', ','], "_")),
            BarState::Closed => "Command:closed".into(),
            BarState::Launched => "Command:launched".into(),
        },
        other => format!("{:?}", other.part()),
    }
}

fn or_dash(s: String) -> String {
    if s.is_empty() { "-".into() } else { s }
}
