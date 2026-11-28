// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One channel's halves: framed CBOR messages over a QUIC stream that
//! starts with its [`StreamHead`].

use crate::Error;
use nova_remote_protocol::{wire, Channel, StreamHead};
use serde::{de::DeserializeOwned, Serialize};

/// Bytes read from a stream at a time: a batch of tiles is up to
/// `BATCH_BYTES` (4 MiB), read in a few hundred reads.
const READ: usize = 64 << 10;

/// The sending half of a channel.
#[derive(Debug)]
pub struct Sender {
    send: quinn::SendStream,
}

impl Sender {
    /// Write `msg` as one frame. Waits while the peer's flow control is
    /// full: that is the backpressure of a slow link.
    pub async fn send<T: Serialize>(&mut self, msg: &T) -> Result<(), Error> {
        let bytes = wire::frame(msg)?;
        self.send.write_all(&bytes).await?;
        Ok(())
    }

    /// Write a message already encoded as CBOR (`wire::encode`), framed:
    /// what a relay passes on without decoding it.
    pub async fn send_encoded(&mut self, body: &[u8]) -> Result<(), Error> {
        if body.len() > wire::MAX_FRAME {
            return Err(nova_remote_protocol::Error::TooLong(body.len()).into());
        }
        self.send.write_all(&(body.len() as u32).to_le_bytes()).await?;
        self.send.write_all(body).await?;
        Ok(())
    }

    /// No more messages, and wait until the peer has all of them (or
    /// stopped reading), so that closing the connection after this loses
    /// nothing. Bounded by the connection: a peer that vanished is closed
    /// by its idle timeout ([`crate::transport::IDLE`]).
    pub async fn close(mut self) {
        if self.send.finish().is_ok() {
            let _ = self.send.stopped().await;
        }
    }

    /// The stream's priority on its connection, higher first: its
    /// channel's ([`Channel::priority`]) from its opening, or what
    /// [`Sender::set_priority`] set. A closed stream has none: 0.
    pub fn priority(&self) -> i32 {
        self.send.priority().unwrap_or_else(|err| {
            tracing::debug!(%err, "remote: no priority on a closed stream");
            0
        })
    }

    /// Change the stream's priority (a window's stream when its mode
    /// changes). Only data not yet handed to the network is reordered.
    /// A closed stream has nothing left to order.
    pub fn set_priority(&self, priority: i32) {
        if let Err(err) = self.send.set_priority(priority) {
            tracing::debug!(%err, priority, "remote: priority not set on a closed stream");
        }
    }

    /// No more messages: the peer reads to the end.
    pub fn finish(mut self) {
        // A stream the peer already closed has nothing left to finish.
        let _ = self.send.finish();
    }
}

/// The receiving half of a channel.
#[derive(Debug)]
pub struct Receiver {
    recv: quinn::RecvStream,
    frames: wire::Frames,
    buf: Vec<u8>,
}

impl Receiver {
    fn new(recv: quinn::RecvStream) -> Self {
        Self { recv, frames: wire::Frames::new(), buf: vec![0; READ] }
    }

    /// The next message, or `None` when the peer finished the stream.
    /// A message of a kind this side does not know is skipped (a newer
    /// peer); a frame over the length limit ends the stream with an error.
    pub async fn next<T: DeserializeOwned>(&mut self) -> Result<Option<T>, Error> {
        loop {
            match self.frames.read::<T>() {
                Some(Ok(msg)) => return Ok(Some(msg)),
                Some(Err(err)) if err.is_fatal() => return Err(err.into()),
                Some(Err(err)) => {
                    tracing::debug!(%err, "remote: skipped a message");
                    continue;
                }
                None => {}
            }
            match self.recv.read(&mut self.buf).await? {
                Some(n) => self.frames.push(&self.buf[..n]),
                None => return Ok(None),
            }
        }
    }
}

/// Open a two-way channel: its head first, its priority set.
pub async fn open_bi(conn: &quinn::Connection, channel: Channel) -> Result<(Sender, Receiver), Error> {
    let (send, recv) = conn.open_bi().await?;
    // The head is the stream's first bytes: QUIC opens a stream at the
    // peer only when they arrive.
    let sender = head(send, channel).await?;
    Ok((sender, Receiver::new(recv)))
}

/// Open a one-way channel.
pub async fn open_uni(conn: &quinn::Connection, channel: Channel) -> Result<Sender, Error> {
    let send = conn.open_uni().await?;
    head(send, channel).await
}

async fn head(send: quinn::SendStream, channel: Channel) -> Result<Sender, Error> {
    // Priorities only order streams of one connection; a closed stream
    // cannot have one, and then the write below fails anyway.
    let mut sender = Sender { send };
    sender.set_priority(channel.priority());
    sender.send(&StreamHead { channel }).await?;
    Ok(sender)
}

/// A stream the peer opened, after its head is read.
pub async fn accepted_bi(send: quinn::SendStream, recv: quinn::RecvStream) -> Result<(Channel, Sender, Receiver), Error> {
    let mut receiver = Receiver::new(recv);
    let channel = read_head(&mut receiver).await?;
    let sender = Sender { send };
    sender.set_priority(channel.priority());
    Ok((channel, sender, receiver))
}

/// A one-way stream the peer opened, after its head is read.
pub async fn accepted_uni(recv: quinn::RecvStream) -> Result<(Channel, Receiver), Error> {
    let mut receiver = Receiver::new(recv);
    let channel = read_head(&mut receiver).await?;
    Ok((channel, receiver))
}

async fn read_head(receiver: &mut Receiver) -> Result<Channel, Error> {
    match receiver.next::<StreamHead>().await? {
        Some(head) => Ok(head.channel),
        None => Err(Error::Protocol("closed a stream before naming its channel".into())),
    }
}

/// A channel the peer opened: one-way channels have no `send`.
#[derive(Debug)]
pub struct Incoming {
    pub channel: Channel,
    pub send: Option<Sender>,
    pub recv: Receiver,
}

/// The next channel the peer opens, two-way or one-way.
pub async fn accept(conn: &quinn::Connection) -> Result<Incoming, Error> {
    tokio::select! {
        bi = conn.accept_bi() => {
            let (send, recv) = bi?;
            let (channel, send, recv) = accepted_bi(send, recv).await?;
            Ok(Incoming { channel, send: Some(send), recv })
        }
        uni = conn.accept_uni() => {
            let (channel, recv) = accepted_uni(uni?).await?;
            Ok(Incoming { channel, send: None, recv })
        }
    }
}

#[cfg(test)]
mod tests {
    //! A server and a client in one process over loopback: each stream
    //! has its channel's priority, and when two streams have data to send
    //! the higher one's goes first.
    //!
    //! How a race is read: the client reaches the server through a slow
    //! link (a relay that lets the server's packets through at `RATE` and
    //! drops what overflows its small queue, as a router does), so what the
    //! server has to send waits at the server, where priorities order it.
    //! The lower stream floods the link (the client reads it as it comes)
    //! and, once it is under way, the higher stream sends a burst smaller
    //! than its flow-control window, so all of the burst may go at once. The
    //! bytes the client's connection receives from the burst's first
    //! message to its last are counted: with strict priority they are the
    //! burst and little else; streams taking turns carry as much of the
    //! flood again. Counting the connection's bytes, not what a reader took,
    //! keeps a slow reader out of the result.
    //!
    //! A race runs on one thread (`#[tokio::test]`, current-thread): the
    //! server, the slow link, the client's connection and both of its
    //! readers. The client then reads in the order its connection takes the
    //! datagrams in, whatever the machine's load: a thread held up holds
    //! them all. On a runtime of several threads the flood's reader and the
    //! connection went on while the burst's reader (the test's own thread)
    //! was held: the burst lay read by the connection but not by the test,
    //! its bytes were counted as none, and the flood was read to its end (a
    //! race the wire had won failed, one it had lost passed; #1209, as #1157
    //! in `nova-remoted`).

    use super::*;
    use crate::{cert::Identity, server, Client};
    use nova_remote_protocol::{hello::Welcome, surface::SurfaceId, Answer, Auth, Hello, Peer as Who};
    use std::{
        net::SocketAddr,
        sync::{
            atomic::{AtomicU64, Ordering},
            Arc, Mutex,
        },
        time::Duration,
    };
    use tokio::{net::UdpSocket, sync::mpsc, time::Instant};

    /// One message: a piece of a big window's frame.
    const PIECE: usize = 64 << 10;
    /// What the lower stream has to say: far more than goes during the race.
    const FLOOD: usize = 4 << 20;
    /// The flood read before the burst starts: it is under way by then.
    const AHEAD: u64 = 1 << 20;
    /// The slow link's speed, bytes a second: a race takes a fraction of a
    /// second.
    const RATE: f64 = 16e6;
    /// Packets the slow link holds before it drops: about 40 KB.
    const QUEUE: usize = 32;
    /// What the slow link sends without waiting: the timer's grain.
    const TICK: Duration = Duration::from_millis(2);
    /// What the higher stream says while the lower one floods: under its
    /// flow-control window (quinn's default, 1.25 MB), so none of it waits
    /// for the client to read.
    const BURST: usize = 1 << 20;
    /// A guard against a hang, not a pace: a race takes a fraction of a
    /// second.
    const PATIENCE: Duration = Duration::from_secs(60);

    fn welcome() -> Answer {
        Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: "t".into(), server: Who::default() })
    }

    /// A link from the client to `server` that lets the server's packets
    /// through at `RATE` and drops what overflows `QUEUE`; the client's
    /// pass as they are. Its address, for the client.
    async fn slow_link(server: SocketAddr) -> SocketAddr {
        let outer = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let inner = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        inner.connect(server).await.unwrap();
        let addr = outer.local_addr().unwrap();
        let client = Arc::new(Mutex::new(None::<SocketAddr>));
        let (up_out, up_in, up_client) = (outer.clone(), inner.clone(), client.clone());
        tokio::spawn(async move {
            let mut buf = vec![0; 1 << 16];
            while let Ok((n, from)) = up_out.recv_from(&mut buf).await {
                *up_client.lock().unwrap() = Some(from);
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
                let to = *client.lock().unwrap();
                if let Some(to) = to {
                    let _ = outer.send_to(&packet, to).await;
                }
            }
        });
        addr
    }

    /// A welcomed connection: the server's side (with its endpoint, which
    /// must outlive it) and the client, over a slow link if `slow`.
    async fn pair() -> (server::Peer, quinn::Endpoint, Client) {
        connect(false).await
    }

    async fn connect(slow: bool) -> (server::Peer, quinn::Endpoint, Client) {
        let id = Identity::generate("localhost").unwrap();
        let ep = server::endpoint("127.0.0.1:0".parse().unwrap(), &id).unwrap();
        let mut addr = ep.local_addr().unwrap();
        if slow {
            addr = slow_link(addr).await;
        }
        let accepting = tokio::spawn(async move {
            let pending = server::hello(ep.accept().await.unwrap()).await.unwrap();
            let peer = pending.answer(welcome()).await.unwrap().expect("welcomed");
            (peer, ep)
        });
        let hello = Hello::new(Auth::Token("tok".into()), Who::default(), vec![]);
        let (answer, client) = Client::connect(addr, &id.fingerprint(), &hello).await.unwrap();
        assert_eq!(answer, welcome());
        let (peer, ep) = accepting.await.unwrap();
        (peer, ep, client)
    }

    /// The server's half of `channel` as the daemon opens it: `Audio` one-way,
    /// the rest two-way (the receiving half kept, so the stream stays whole).
    async fn open(conn: &quinn::Connection, channel: Channel) -> (Sender, Option<Receiver>) {
        if channel == Channel::Audio {
            (open_uni(conn, channel).await.unwrap(), None)
        } else {
            let (send, recv) = open_bi(conn, channel).await.unwrap();
            (send, Some(recv))
        }
    }

    /// Write `total` bytes in pieces of `PIECE`, then finish.
    async fn write(mut send: Sender, total: usize, fill: char) {
        let piece = fill.to_string().repeat(PIECE);
        for _ in 0..total / PIECE {
            if send.send(&piece).await.is_err() {
                return;
            }
        }
        send.finish();
    }

    /// What the client's connection received while the burst went through.
    struct Race {
        /// Bytes received on the connection from the burst's first message
        /// to its last.
        during: u64,
        /// The lower stream's bytes read by the end of the burst.
        flood_read: u64,
    }

    /// The server floods `low` and then sends `BURST` on `high`, raised to
    /// `raise` first if given; see the module's comment for how it is read.
    async fn race(low: Channel, high: Channel, raise: Option<i32>) -> Race {
        let (peer, _ep, client) = connect(true).await;
        // Both streams open (their heads arrived) on an idle link: a
        // window's stream exists before its mode changes.
        let (flood, flood_back) = open(&peer.conn, low).await;
        let (burst, burst_back) = open(&peer.conn, high).await;
        // One-way and two-way streams are accepted in either order.
        let (one, two) = (client.accept().await.unwrap(), client.accept().await.unwrap());
        let (mut flood_in, burst_in) = if one.channel == low { (one, two) } else { (two, one) };
        assert_eq!((flood_in.channel, burst_in.channel), (low, high));

        let flooding = tokio::spawn(write(flood, FLOOD, 'f'));
        let flood_read = Arc::new(AtomicU64::new(0));
        let (counted, (ahead, under_way)) = (flood_read.clone(), tokio::sync::oneshot::channel());
        tokio::spawn(async move {
            let mut ahead = Some(ahead);
            while let Ok(Some(msg)) = flood_in.recv.next::<String>().await {
                if counted.fetch_add(msg.len() as u64, Ordering::SeqCst) + msg.len() as u64 >= AHEAD {
                    if let Some(tx) = ahead.take() {
                        let _ = tx.send(());
                    }
                }
            }
        });
        under_way.await.expect("the flood never got under way");

        if let Some(priority) = raise {
            burst.set_priority(priority);
        }
        let bursting = tokio::spawn(write(burst, BURST, 'b'));
        let mut recv = burst_in.recv;
        let (mut got, mut first) = (0, None);
        while got < BURST {
            let msg: String = recv.next().await.unwrap().expect("the burst ended early");
            got += msg.len();
            first.get_or_insert_with(|| client.conn.stats().udp_rx.bytes);
        }
        let during = client.conn.stats().udp_rx.bytes - first.expect("the burst had messages");
        let flood_read = flood_read.load(Ordering::SeqCst);
        flooding.abort();
        bursting.abort();
        drop((flood_back, burst_back));
        client.close().await;
        Race { during, flood_read }
    }

    /// `high`'s burst went through while `low` still had data, and without
    /// taking turns with it.
    fn assert_first(race: &Race, high: &str, low: &str) {
        assert!(
            race.flood_read < FLOOD as u64,
            "{high} finished only after {low} had sent all it had ({} of {FLOOD} bytes): {high} waited for {low}",
            race.flood_read
        );
        let most = BURST as u64 * 3 / 2;
        assert!(
            race.during < most,
            "{} bytes reached the client while {BURST} of {high} went through (at most {most} if {high} goes first): {high} took turns with {low}",
            race.during
        );
    }

    async fn within<T>(test: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(PATIENCE, test).await.expect("the race never ended")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn every_channel_opens_with_its_priority() {
        let (peer, _ep, client) = pair().await;
        // The client's own: keys and buttons.
        let input = client.input().await.unwrap();
        assert_eq!(input.priority(), 40, "Input");
        // The server's, in the daemon's order.
        let wanted = [
            (Channel::Model, 20),
            (Channel::Audio, 15),
            (Channel::Surface(SurfaceId(7)), 10),
            (Channel::Blobs, 0),
        ];
        let mut kept = Vec::new();
        for (channel, priority) in wanted {
            let (send, back) = open(&peer.conn, channel).await;
            assert_eq!(send.priority(), priority, "the server's half of {channel:?}");
            kept.push((send, back));
            // The client's half of a two-way channel writes at the same
            // priority: a window's feedback goes below the interface's.
            let incoming = client.accept().await.unwrap();
            assert_eq!(incoming.channel, channel);
            if let Some(send) = &incoming.send {
                assert_eq!(send.priority(), priority, "the client's half of {channel:?}");
            }
        }
        client.close().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn set_priority_changes_a_streams_priority() {
        let (peer, _ep, client) = pair().await;
        let (send, _back) = open(&peer.conn, Channel::Surface(SurfaceId(3))).await;
        assert_eq!(send.priority(), 10);
        // A window drawn as a scene: above sound, below the interface.
        send.set_priority(18);
        assert_eq!(send.priority(), 18);
        // A whole frame of it written below sound again.
        send.set_priority(10);
        assert_eq!(send.priority(), 10);
        client.close().await;
    }

    #[tokio::test]
    async fn higher_priority_goes_first() {
        // The interface's frame under a window's pixels.
        let race = within(race(Channel::Surface(SurfaceId(1)), Channel::Model, None)).await;
        assert_first(&race, "Model", "the window's pixels");
    }

    #[tokio::test]
    async fn sound_does_not_starve_under_pixels() {
        let race = within(race(Channel::Surface(SurfaceId(1)), Channel::Audio, None)).await;
        assert_first(&race, "the sound", "the window's pixels");
    }

    #[tokio::test]
    async fn pixels_go_before_pictures() {
        let race = within(race(Channel::Blobs, Channel::Surface(SurfaceId(1)), None)).await;
        assert_first(&race, "the window's pixels", "pictures");
    }

    #[tokio::test]
    async fn a_raised_stream_goes_first_from_then_on() {
        // A window's stream raised above the interface's flood: what it
        // writes after the change goes first.
        let race = within(race(Channel::Model, Channel::Surface(SurfaceId(2)), Some(30))).await;
        assert_first(&race, "the raised window", "Model");
    }
}
