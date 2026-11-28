// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One WebSocket to Soniox shared by the streams of all speeches: a task
//! on the speech runtime that opens the connection with the first stream,
//! sends what the streams say, hands each stream its audio, and closes the
//! connection once no stream has run for a while. Nothing keeps an idle
//! connection alive: Soniox drops one after ~40 s without a message, the
//! task closes it sooner and then waits, parked on its inbox, for the next
//! stream, which connects anew — so an order is never lost to a task that
//! has just ended.
//!
//! While a stream waits for its audio the connection is watched: Soniox
//! quiet for [`QUIET`] is asked whether it is there (a WebSocket Ping), and
//! no answer within [`ANSWER`] fails the connection. A Wi‑Fi drop or roam
//! leaves TCP half-open for ~15 minutes, and every speech would hang on it.
//! With no stream waiting no timer runs.
//!
//! The task never waits on a stream: audio goes to each through an
//! unbounded channel, so a listener that reads slowly never holds back the
//! other streams on the connection. What one holds is bounded by its text:
//! a stream reads at most [`super::ROTATE`] characters (about 1.5 minutes,
//! 4.3 MB of 24 kHz audio), and a speech has at most two being made; the
//! next opens only once its listener has taken the one before (#1558).

use super::frame::{self, Heard};
use crate::speech::{heard::Mark, provider::{needed_key, KeySource}};
use futures_util::{SinkExt, StreamExt};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{net::TcpStream, sync::mpsc, time::Instant};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
    MaybeTlsStream, WebSocketStream,
};

/// A chunk of a stream's audio and the characters whose sound it brought
/// ([`frame::Heard::Audio`]).
pub type Chunk = (Vec<u8>, Vec<Mark>);
/// Audio of one stream as it comes; an error ends it, so does the channel.
pub type Audio = mpsc::UnboundedSender<Result<Chunk, String>>;
/// The other end of [`Audio`]: where a stream's audio arrives.
pub type Incoming = mpsc::UnboundedReceiver<Result<Chunk, String>>;

/// What a stream asks of the connection.
pub enum Order {
    /// Open `stream` with its config; its audio goes to `audio`.
    Open { stream: String, config: String, audio: Audio },
    /// A message of an open stream (its text).
    Say { stream: String, line: String },
    /// Stream `stream` is not wanted any more: cancelled, its audio dropped.
    Cancel { stream: String },
}

/// Where and as whom to connect.
#[derive(Clone)]
pub struct Dial {
    pub url: String,
    pub key: Arc<dyn KeySource>,
    /// How long the connection stays with no stream before it is closed.
    pub idle: Duration,
    /// Soniox quiet this long while a stream waits is pinged ([`QUIET`]).
    pub quiet: Duration,
    /// How long the ping waits for an answer before the connection is given up ([`ANSWER`]).
    pub answer: Duration,
}

/// Silence of Soniox, while a stream waits for its audio, after which it is
/// pinged. Its first audio comes ~0.4 s after the text and then as it is
/// made (1.3–1.8× real time); a stream whose writer pauses hears nothing
/// new for at most the speech's gap (1.2 s) before its text ends. Five
/// seconds is well past all of that and soon enough that a dead link is
/// found while the user still waits for the answer. A live Soniox answers
/// a ping at once, so a slow one costs a small frame, never the speech.
pub const QUIET: Duration = Duration::from_secs(5);
/// How long a ping waits for its pong (or any message): one round trip,
/// under a second even on a poor link. When it fires the connection is
/// taken as half-open: every stream on it fails with [`DEAD`] (logged with
/// how long Soniox was quiet), the socket is dropped, and the next stream
/// connects anew.
pub const ANSWER: Duration = Duration::from_secs(5);
/// How long a goodbye to Soniox may take when an idle connection closes:
/// the close frame goes out at once on a live link; on a dead one the
/// socket is dropped after this, nothing waits on it.
const CLOSE_WAIT: Duration = Duration::from_secs(2);
/// How long connecting may take: the keyring, DNS, TCP and TLS, then the
/// upgrade. A dead network fails the stream with a reason; the next one tries again.
const CONNECT_WAIT: Duration = Duration::from_secs(15);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const LOST: &str = "Связь с Soniox прервалась";
/// Why the streams of a connection that stopped answering fail.
pub const DEAD: &str = "Soniox перестал отвечать: проверьте сеть";

/// Starts the connection's task on the current runtime.
pub fn spawn(dial: Dial) -> mpsc::UnboundedSender<Order> {
    let (orders, inbox) = mpsc::unbounded_channel();
    tokio::spawn(run(dial, inbox));
    orders
}

async fn connect(dial: &Dial) -> Result<Socket, String> {
    let key = needed_key(&*dial.key, nova_voice::Provider::Soniox.caps()).await?;
    let mut request = dial.url.as_str().into_client_request().map_err(|_| "Неверный адрес Soniox".to_string())?;
    let bearer = format!("Bearer {}", key.trim()).parse().map_err(|_| "Некорректный ключ Soniox".to_string())?;
    request.headers_mut().insert("Authorization", bearer);
    let (socket, _) = tokio::time::timeout(CONNECT_WAIT, connect_async(request))
        .await
        .map_err(|_| {
            tracing::warn!(waited_s = CONNECT_WAIT.as_secs(), "speech: Soniox did not answer the connection");
            "Soniox не ответил: проверьте сеть".to_string()
        })?
        .map_err(|error| {
            tracing::warn!(%error, "speech: cannot connect to Soniox");
            crate::stt::soniox::connect_error(&error)
        })?;
    tracing::debug!("speech: connected to Soniox");
    Ok(socket)
}

/// The streams the connection carries: where each one's audio goes (`None`
/// once cancelled or failed: what still comes of it is dropped, and only
/// its `terminated` is awaited).
#[derive(Default)]
struct Streams(HashMap<String, Option<Audio>>);

impl Streams {
    fn give(&mut self, stream: &str, what: Result<Chunk, String>) {
        if let Some(Some(audio)) = self.0.get(stream) {
            let _ = audio.send(what);
        }
    }

    /// Whether a stream still waits for its audio.
    fn waiting(&self) -> bool {
        self.0.values().any(Option::is_some)
    }

    /// Every stream ends with `reason`: the connection is gone (and so are
    /// the cancelled ones, whose `terminated` will never come).
    fn fail(&mut self, reason: &str) {
        for (_, audio) in self.0.drain() {
            if let Some(audio) = audio {
                let _ = audio.send(Err(reason.to_string()));
            }
        }
    }
}

/// Whether Soniox is heard: when it last said anything, and when it was
/// pinged since.
struct Alive {
    heard: Instant,
    pinged: Option<Instant>,
}

impl Alive {
    fn heard(&mut self) {
        (self.heard, self.pinged) = (Instant::now(), None);
    }

    /// When to ping, or to give up on the ping sent.
    fn next(&self, dial: &Dial) -> Instant {
        match self.pinged {
            Some(at) => at + dial.answer,
            None => self.heard + dial.quiet,
        }
    }
}

async fn run(dial: Dial, mut inbox: mpsc::UnboundedReceiver<Order>) {
    let mut socket: Option<Socket> = None;
    let mut streams = Streams::default();
    let mut quiet_since = Instant::now();
    let mut was_busy = false;
    let mut alive = Alive { heard: Instant::now(), pinged: None };
    loop {
        let idle_until = quiet_since + dial.idle;
        let (open, busy) = (socket.is_some(), streams.waiting());
        tokio::select! {
            // Orders first: a stream is never failed with its order waiting.
            biased;
            order = inbox.recv() => {
                // Every sender is gone: no stream can be asked for any more.
                let Some(order) = order else { break };
                if let Err(reason) = take(order, &dial, &mut socket, &mut streams).await {
                    tracing::warn!(reason, "speech: lost the Soniox connection");
                    socket = None;
                    streams.fail(&reason);
                }
            }
            message = async { socket.as_mut().expect("guarded").next().await }, if open => {
                alive.heard();
                match message {
                    Some(Ok(Message::Text(text))) => match frame::read(text.as_str()) {
                        Ok((stream, Heard::Audio(bytes, marks))) => streams.give(&stream, Ok((bytes, marks))),
                        Ok((stream, Heard::Error(why))) => {
                            streams.give(&stream, Err(why));
                            // Its audio is over; `terminated` only frees the id. A
                            // stream already gone (a cancel that crossed its end) stays gone.
                            if let Some(audio) = streams.0.get_mut(&stream) {
                                *audio = None;
                            }
                        }
                        Ok((stream, Heard::Terminated)) => drop(streams.0.remove(&stream)),
                        Ok((_, Heard::Nothing)) => {}
                        Err(why) => tracing::warn!(why, "speech: unreadable message from Soniox"),
                    },
                    Some(Ok(Message::Close(_))) | None => {
                        socket = None;
                        streams.fail(LOST);
                    }
                    // A pong among them: Soniox is there.
                    Some(Ok(_)) => {}
                    Some(Err(error)) => {
                        tracing::warn!(%error, "speech: the Soniox connection broke");
                        socket = None;
                        streams.fail(LOST);
                    }
                }
            }
            () = tokio::time::sleep_until(alive.next(&dial)), if open && busy => {
                let quiet_ms = alive.heard.elapsed().as_millis();
                if alive.pinged.is_none() {
                    tracing::info!(quiet_ms, "speech: Soniox is quiet while a stream waits, pinging it");
                    alive.pinged = Some(Instant::now());
                    if let Err(reason) = ping(&mut socket).await {
                        tracing::warn!(reason, "speech: lost the Soniox connection");
                        socket = None;
                        streams.fail(&reason);
                    }
                } else {
                    tracing::warn!(quiet_ms, answer_ms = dial.answer.as_millis(), "speech: Soniox did not answer a ping, dropping the connection");
                    socket = None;
                    streams.fail(DEAD);
                }
            }
            () = tokio::time::sleep_until(idle_until), if open && !busy => {
                if let Some(mut socket) = socket.take() {
                    tracing::debug!("speech: no speech for a while, closing the Soniox connection");
                    if tokio::time::timeout(CLOSE_WAIT, socket.close(None)).await.is_err() {
                        tracing::debug!(waited_s = CLOSE_WAIT.as_secs(), "speech: Soniox took no goodbye, dropping the socket");
                    }
                }
                // Cancelled streams' `terminated` is not waited for; the
                // task stays, and the next stream connects again.
                streams.0.clear();
            }
        }
        let busy = streams.waiting();
        // A stream starts waiting: Soniox is timed from now.
        if busy && !was_busy {
            alive.heard();
        }
        // Quiet from the moment the last stream ended.
        if busy || was_busy {
            quiet_since = Instant::now();
        }
        was_busy = busy;
    }
    streams.fail(LOST);
}

/// Carries out one order; an error means the connection is lost.
async fn take(order: Order, dial: &Dial, socket: &mut Option<Socket>, streams: &mut Streams) -> Result<(), String> {
    match order {
        Order::Open { stream, config, audio } => {
            if socket.is_none() {
                match connect(dial).await {
                    Ok(s) => *socket = Some(s),
                    Err(reason) => {
                        // Only this stream fails; the next one tries again.
                        let _ = audio.send(Err(reason));
                        return Ok(());
                    }
                }
            }
            streams.0.insert(stream, Some(audio));
            send(socket, config).await
        }
        Order::Say { stream, line } => match streams.0.get(&stream) {
            Some(Some(_)) => send(socket, line).await,
            _ => Ok(()),
        },
        Order::Cancel { stream } => match streams.0.get_mut(&stream) {
            Some(audio @ Some(_)) => {
                *audio = None;
                send(socket, frame::cancel(&stream)).await
            }
            _ => Ok(()),
        },
    }
}

async fn send(socket: &mut Option<Socket>, line: String) -> Result<(), String> {
    let Some(s) = socket.as_mut() else { return Err(LOST.into()) };
    s.send(Message::text(line)).await.map_err(|_| LOST.to_string())
}

async fn ping(socket: &mut Option<Socket>) -> Result<(), String> {
    let Some(s) = socket.as_mut() else { return Err(LOST.into()) };
    s.send(Message::Ping(Default::default())).await.map_err(|_| LOST.to_string())
}
