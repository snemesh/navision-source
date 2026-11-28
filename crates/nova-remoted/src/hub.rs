// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The daemon's one owner of state: keys, the attached client, the
//! compositor's feed, windows and their encoders. Every task tells it what
//! happened through [`Event`]s; it never waits on the network itself
//! (writes go to the client's queues, encoding to blocking threads), so a
//! slow client or a big window holds nothing else.
//!
//! While no client is attached it does nothing at all: no encoding, no
//! timers but the one that ends the daemon after [`LINGER`] (and the
//! expiry of a token handed out and not used yet).

use crate::{
    auth::{self, Keys},
    blobs::Blobs,
    client::{Client, FromClient},
    feed::{self, Feed, Program},
    pace,
    scenes::{Do, Scenes},
    surfaces::{self, Surfaces},
};
use nova_remote_feed::{SceneKind, ToCompositor, ToDaemon};
use nova_remote_link::{quinn, Pending};
use nova_remote_protocol::{
    blob::Blob,
    control::{ClientControl, Leave, ServerControl},
    hello::{self, Attach, Refusal, Welcome, OLDEST_VERSION, PROTOCOL_VERSION},
    scene::{local::HintKinds, Lenient},
    surface::{self, SurfaceId},
    Answer, Motions, Peer,
};
use std::{
    collections::HashMap,
    os::fd::OwnedFd,
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};

/// How long the daemon stays with no client and no token waiting. Why: a
/// client whose connection dropped (a laptop asleep, a new Wi-Fi) comes
/// back with its ticket, which only this running daemon knows; for that it
/// must still be here. What it cuts: a client away longer than this goes
/// through SSH again (`nova-remote attach`, which also starts the daemon),
/// a few seconds, and finds every window as it left it: the session lives
/// in the compositor, not here. Meanwhile the daemon sleeps: nothing wakes
/// it but this one timer.
pub const LINGER: Duration = Duration::from_secs(600);

/// How long after the daemon connects to the compositor a client's
/// `Welcome` waits for the compositor's `Session`. Why: the daemon connects
/// on a client's hello and the compositor says its `Session` (the session's
/// name, what it offers the client) only then; welcomed at once, the first
/// client after the daemon started would get nothing offered. What it
/// cuts: an older compositor that says no `Session` delays that first
/// welcome by this; later ones do not wait.
const SESSION_WAIT: Duration = Duration::from_millis(500);

#[derive(Debug)]
pub enum Event {
    /// A connection said hello.
    Hello(Box<Pending>),
    /// A hello was welcomed: the client's channels.
    Welcomed(Box<nova_remote_link::Peer>, u64, Vec<hello::Screen>, Peer),
    /// `nova-remote attach` asks for a token.
    Attach(oneshot::Sender<Result<Attach, String>>),
    Feed(ToDaemon, Option<OwnedFd>),
    FeedClosed(u64),
    Client(u64, FromClient),
    /// A window's commit is encoded (from a blocking thread).
    Encoded(crate::surfaces::Done),
    /// A message of window `id`'s program, on its scene socket of `tag`:
    /// its CBOR, unread, and the descriptor that came with it.
    App(SurfaceId, u64, Vec<u8>, Option<OwnedFd>),
    /// The scene socket of `tag` of window `id` closed.
    AppClosed(SurfaceId, u64),
    Quit,
}

/// What the daemon is.
pub struct Setup {
    pub port: u16,
    pub fingerprint: String,
    pub host: String,
    pub feed_path: PathBuf,
    /// The sound for a client that hears it.
    pub sound: crate::sound::Source,
}

pub struct Hub {
    setup: Setup,
    events: mpsc::UnboundedSender<Event>,
    keys: Keys,
    feed: Option<Feed>,
    client: Option<Client>,
    motions: Motions,
    surfaces: Surfaces,
    /// The programs' scenes of the attached client, and their sockets
    /// (named by a tag, so that events of an old one are told apart).
    scenes: Scenes,
    programs: HashMap<SurfaceId, (u64, Program)>,
    tags: u64,
    blobs: Blobs,
    /// The attached client's shell scene pace, the refresh of its fastest
    /// screen and its connection, for the path.
    scene: Option<(ScenePace, u32, quinn::Connection)>,
    /// Names welcomed clients, so that events of an old one are told from
    /// the current one's.
    generation: u64,
    /// Names connections of the feed the same way. A counter of its own: a
    /// client welcomed after the feed connected must not make the feed's
    /// `FeedClosed` look like an old one's.
    feed_generation: u64,
    /// The compositor's `Session` (the session's name, what it lets the
    /// client do beyond the plain input); none said yet on this feed.
    said: watch::Sender<Option<(String, hello::Offers)>>,
    /// Until when a welcome waits for the compositor's `Session`.
    session_by: Instant,
    idle_since: Instant,
}

impl Hub {
    pub fn new(setup: Setup, events: mpsc::UnboundedSender<Event>) -> Self {
        let surfaces = Surfaces::new(events.clone());
        Self {
            setup,
            events,
            keys: Keys::default(),
            feed: None,
            client: None,
            motions: Motions::default(),
            surfaces,
            scenes: Scenes::new(0, HintKinds::NONE),
            programs: HashMap::new(),
            tags: 0,
            blobs: Blobs::default(),
            scene: None,
            generation: 0,
            feed_generation: 0,
            said: watch::Sender::new(None),
            session_by: Instant::now(),
            idle_since: Instant::now(),
        }
    }

    /// Run until told to quit or idle past [`LINGER`].
    pub async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Event>) {
        loop {
            let deadline = self.deadline();
            let event = tokio::select! {
                event = rx.recv() => event,
                () = sleep_until(deadline), if deadline.is_some() => {
                    if self.client.is_some() {
                        for msg in self.surfaces.tick() {
                            self.to_feed(msg);
                        }
                        self.scene_pace();
                        if let Some((_, _, conn)) = &self.scene {
                            self.scenes.path(pace::Path::from(&conn.stats().path));
                        }
                        let dos = self.scenes.tick(Instant::now());
                        self.act(dos);
                        continue;
                    }
                    if self.idle() {
                        tracing::info!(after = ?LINGER, "remote: no client and nothing waiting, leaving");
                        return;
                    }
                    continue;
                }
            };
            match event {
                Some(Event::Quit) | None => return,
                Some(event) => self.handle(event).await,
            }
        }
    }

    fn idle(&mut self) -> bool {
        self.client.is_none() && !self.keys.waiting(Instant::now()) && self.idle_since.elapsed() >= LINGER
    }

    /// When to look again whether the daemon is idle, or, while a client is
    /// attached, when the pace of its windows waits for time.
    fn deadline(&self) -> Option<Instant> {
        if self.client.is_some() {
            return [self.surfaces.wake(), self.scenes.wake()].into_iter().flatten().min();
        }
        let linger = self.idle_since + LINGER;
        Some(self.keys.next_expiry().map_or(linger, |t| t.max(linger)))
    }

    async fn handle(&mut self, event: Event) {
        match event {
            Event::Attach(reply) => {
                let made = auth::secret().map_err(|e| e.to_string()).map(|token| {
                    self.keys.add_token(token.clone(), Instant::now());
                    Attach {
                        port: self.setup.port,
                        fingerprint: self.setup.fingerprint.clone(),
                        token,
                        versions: (OLDEST_VERSION, PROTOCOL_VERSION),
                        build: env!("CARGO_PKG_VERSION").into(),
                    }
                });
                let _ = reply.send(made);
            }
            Event::Hello(pending) => self.hello(*pending).await,
            Event::Welcomed(peer, generation, screens, who) => self.welcomed(*peer, generation, screens, who),
            Event::Feed(msg, fd) => self.heard_feed(msg, fd),
            Event::FeedClosed(generation) if generation == self.feed_generation => {
                self.feed = None;
                if let Some(client) = self.client.take() {
                    tracing::warn!("remote: the compositor went away; the client will reconnect");
                    client.control(ServerControl::Bye(Leave::Stopping));
                    self.surfaces.clear();
                    self.end_scenes();
                    self.scene = None;
                    self.idle_since = Instant::now();
                }
            }
            Event::FeedClosed(_) => {}
            Event::Client(generation, what) if self.client.as_ref().is_some_and(|c| c.generation == generation) => self.heard_client(what),
            Event::Client(..) => {}
            Event::Encoded(done) => {
                for msg in self.surfaces.encoded(done, self.client.as_mut()) {
                    self.to_feed(msg);
                }
            }
            Event::App(id, tag, bytes, fd) if self.programs.get(&id).is_some_and(|(t, _)| *t == tag) => {
                let dos = self.scenes.heard(id, &bytes, fd, &mut self.blobs, Instant::now());
                self.act(dos);
            }
            Event::App(..) => {}
            Event::AppClosed(id, tag) if self.programs.get(&id).is_some_and(|(t, _)| *t == tag) => {
                self.programs.remove(&id);
                let dos = self.scenes.close(id, &mut self.blobs);
                self.act(dos);
            }
            Event::AppClosed(..) => {}
            Event::Quit => {}
        }
    }

    /// Check a hello and answer it on a task of its own (an answer is a
    /// network write, and a refusal waits for the client to close).
    async fn hello(&mut self, pending: Pending) {
        let refuse = |why: Refusal| Answer::Refused(why);
        let hello = &pending.hello;
        let answer = match hello::agree(hello.versions, (OLDEST_VERSION, PROTOCOL_VERSION)) {
            Err(why) => Err(refuse(why)),
            Ok(version) => match self.keys.check(&hello.auth, Instant::now()) {
                None => Err(refuse(Refusal::Auth)),
                Some(proof) => match self.ensure_feed().await {
                    Err(why) => Err(refuse(Refusal::Other(why))),
                    Ok(()) => Ok((version, proof)),
                },
            },
        };
        let (version, proof) = match answer {
            Ok(ok) => ok,
            Err(refusal) => {
                tracing::info!(from = %pending.remote, ?refusal, "remote: refused a client");
                tokio::spawn(async move {
                    let _ = pending.answer(refusal).await;
                });
                return;
            }
        };
        let Ok(ticket) = auth::secret() else {
            tokio::spawn(async move {
                let _ = pending.answer(refuse(Refusal::Other("на сервере нет случайных чисел".into()))).await;
            });
            return;
        };
        self.keys.renew_ticket(ticket.clone());
        self.generation += 1;
        let generation = self.generation;
        tracing::info!(from = %pending.remote, host = %pending.hello.client.host, by = ?proof, "remote: client welcomed");
        let (screens, who) = (pending.hello.screens.clone(), pending.hello.client.clone());
        let events = self.events.clone();
        let (mut said, by, host) = (self.said.subscribe(), self.session_by, self.setup.host.clone());
        tokio::spawn(async move {
            match tokio::time::timeout_at(by.into(), said.wait_for(Option::is_some)).await {
                Ok(Ok(_)) => {}
                Ok(Err(err)) => tracing::warn!(%err, "remote: the daemon is stopping while a welcome waits for the compositor's session"),
                Err(_) => tracing::info!(after = ?SESSION_WAIT, "remote: the compositor said no session; welcoming with nothing offered"),
            }
            let (session, offers) = said.borrow().clone().unwrap_or_else(|| (host.clone(), hello::Offers::default()));
            let welcome = Welcome {
                version,
                session,
                ticket,
                server: Peer {
                    name: "nova-remoted".into(),
                    build: env!("CARGO_PKG_VERSION").into(),
                    os: os(),
                    host,
                    offers,
                    motion: hello::MOTION.into(),
                    ..Peer::default()
                },
            };
            match pending.answer(Answer::Welcome(welcome)).await {
                Ok(Some(peer)) => {
                    let _ = events.send(Event::Welcomed(Box::new(peer), generation, screens, who));
                }
                Ok(None) => {}
                Err(err) => tracing::info!(%err, "remote: a welcomed client left during its welcome"),
            }
        });
    }

    fn welcomed(&mut self, peer: nova_remote_link::Peer, generation: u64, screens: Vec<hello::Screen>, who: Peer) {
        if generation != self.generation {
            // Another client was welcomed after this one: it has the session.
            peer.conn.close(0u32.into(), b"taken over");
            return;
        }
        if let Some(old) = self.client.take() {
            tracing::info!(old = %old.host, new = %who.host, "remote: session taken over");
            old.control(ServerControl::Bye(Leave::TakenOver { by: who.host.clone() }));
        }
        self.surfaces.clear();
        // Frames in flight are counted by the screen the client presents on.
        let refresh = surfaces::refresh_mhz(&screens);
        self.surfaces.pace(refresh, peer.conn.clone());
        // A video region goes as JPEG only to a client that decodes it.
        self.surfaces.decodes(&who.decodes);
        // The compositor names the scenes this client takes anew.
        self.end_scenes();
        // The apps' hints move on the client's clock: not with other motion code (`draws_to_leave`).
        self.scenes = Scenes::new(refresh, who.draws_to_leave().hints);
        self.scenes.path(pace::Path::from(&peer.conn.stats().path));
        self.scene = Some((ScenePace::default(), refresh, peer.conn.clone()));
        self.motions = Motions::default();
        self.client = Some(Client::start(peer, generation, who.host.clone(), &who.hears, &self.setup.sound, self.events.clone()).taking(who.takes));
        // Programs' scenes: this daemon takes them (`scenes`).
        self.to_feed(ToCompositor::Attached { client: who, screens, daemon: nova_remote_feed::Features { blob_fds: true, scenes: true } });
        // After `Attached`, which starts the compositor's scenes at one frame ahead.
        self.scene_pace();
    }

    /// Tell the compositor the shell scene's pace if the path or the
    /// client's screens changed it.
    fn scene_pace(&mut self) {
        let Some((pace, refresh, conn)) = self.scene.as_mut() else { return };
        if let Some(msg) = pace.follow(pace::Path::from(&conn.stats().path), *refresh) {
            self.to_feed(msg);
        }
    }

    /// Connect to the compositor if not yet: a client is pointless without it.
    async fn ensure_feed(&mut self) -> Result<(), String> {
        if self.feed.is_some() {
            return Ok(());
        }
        self.feed_generation += 1;
        match feed::connect(&self.setup.feed_path, self.feed_generation, self.events.clone()).await {
            Ok(feed) => {
                self.feed = Some(feed);
                // A compositor met anew: nothing of the last one's scenes.
                self.programs.clear();
                self.scenes.clear(&mut self.blobs);
                // A compositor met anew says its own `Session`.
                self.said.send_replace(None);
                self.session_by = Instant::now() + SESSION_WAIT;
                Ok(())
            }
            Err(err) => {
                tracing::warn!(%err, path = %self.setup.feed_path.display(), "remote: no compositor to attach to");
                Err("NovaOS на сервере не запущена в режиме Remote Navision (nova-comp --backend remote).".into())
            }
        }
    }

    fn to_feed(&self, msg: ToCompositor) {
        if let Some(feed) = &self.feed {
            feed.send(msg);
        }
    }

    /// Do what the scenes say.
    fn act(&mut self, dos: Vec<Do>) {
        for d in dos {
            match d {
                Do::Client { id, msg, priority } => {
                    if let Some(client) = self.client.as_mut() {
                        client.scene(id, msg, priority);
                    }
                }
                Do::Compositor(msg) => self.to_feed(msg),
                Do::App(id, msg) => match self.programs.get(&id) {
                    Some((_, program)) => program.send(msg),
                    None => tracing::debug!(window = id.0, ?msg, "remote: a word for a program whose socket is gone"),
                },
            }
        }
    }

    /// No client: every scene ends, its socket closed, its pins let go.
    fn end_scenes(&mut self) {
        self.programs.clear();
        self.scenes.clear(&mut self.blobs);
    }

    /// The compositor named window `id` a scene and handed its program's socket.
    fn scene_opened(&mut self, id: SurfaceId, kind: Lenient<SceneKind>, fd: Option<OwnedFd>) {
        let Some(socket) = fd else {
            tracing::warn!(window = id.0, "remote: a scene came without its program's socket; the window goes as pixels");
            return;
        };
        if self.client.is_none() || !matches!(kind, Lenient::Known(SceneKind::App)) {
            tracing::debug!(window = id.0, ?kind, attached = self.client.is_some(), "remote: a scene not taken; its socket closed");
            return;
        }
        self.tags += 1;
        match feed::program(id, self.tags, socket, self.events.clone()) {
            Ok(program) => {
                self.programs.insert(id, (self.tags, program));
                let dos = self.scenes.open(id, Instant::now());
                self.act(dos);
            }
            Err(err) => tracing::warn!(window = id.0, %err, "remote: a program's scene socket does not open; the window goes as pixels"),
        }
    }

    fn heard_feed(&mut self, msg: ToDaemon, fd: Option<OwnedFd>) {
        match msg {
            ToDaemon::Session { name, build, offers } => {
                tracing::info!(%name, %build, ?offers, "remote: compositor session");
                self.said.send_replace(Some((name, offers)));
            }
            ToDaemon::Model(cbor) => {
                if let Some(client) = &self.client {
                    client.model(cbor);
                }
            }
            ToDaemon::Blob { id, bytes } => self.blobs.put(id, bytes),
            ToDaemon::Scene { id, kind } => self.scene_opened(id, kind, fd),
            ToDaemon::SceneCommit { id, serial, seq } => {
                let dos = self.scenes.commit(id, serial, seq, Instant::now());
                self.act(dos);
            }
            other => {
                match &other {
                    ToDaemon::Surface { id, width, height, scale, .. } => self.scenes.size(*id, *width, *height, *scale),
                    ToDaemon::Commit { id, serial, .. } => {
                        let dos = self.scenes.pixels(*id, *serial, Instant::now());
                        self.act(dos);
                    }
                    ToDaemon::Gone { id } => {
                        self.programs.remove(id);
                        let dos = self.scenes.close(*id, &mut self.blobs);
                        self.act(dos);
                    }
                    _ => {}
                }
                for msg in self.surfaces.heard_feed(other, fd, self.client.as_mut()) {
                    self.to_feed(msg);
                }
            }
        }
    }

    fn heard_client(&mut self, what: FromClient) {
        match what {
            FromClient::Lost(why) => {
                tracing::info!(%why, "remote: client gone");
                self.client = None;
                self.surfaces.clear();
                self.end_scenes();
                self.scene = None;
                self.idle_since = Instant::now();
                self.to_feed(ToCompositor::Detached);
            }
            FromClient::Control(ClientControl::Screens(screens)) => {
                let allows = self.surfaces.refresh(&screens);
                if let Some((_, refresh, _)) = self.scene.as_mut() {
                    *refresh = surfaces::refresh_mhz(&screens);
                }
                self.scenes.refresh(surfaces::refresh_mhz(&screens));
                self.to_feed(ToCompositor::Screens(screens));
                for allow in allows {
                    self.to_feed(allow);
                }
                self.scene_pace();
            }
            FromClient::Control(ClientControl::Bye) => {
                tracing::info!("remote: client left");
                if let Some(client) = self.client.take() {
                    client.control(ServerControl::Bye(Leave::SessionEnded));
                }
                self.surfaces.clear();
                self.end_scenes();
                self.scene = None;
                self.idle_since = Instant::now();
                self.to_feed(ToCompositor::Detached);
            }
            FromClient::Input(input) => {
                let dos = self.scenes.input(input, Instant::now());
                self.act(dos);
            }
            FromClient::Pointer(motion) => {
                if self.motions.take(&motion) {
                    let dos = self.scenes.pointer(motion);
                    self.act(dos);
                }
            }
            FromClient::Surface(msg) => {
                let allows = self.surfaces.heard_client(&msg);
                let presented = matches!(msg, surface::ToServer::Presented { .. });
                if let Some((_, _, conn)) = self.scene.as_ref().filter(|_| presented) {
                    self.scenes.path(pace::Path::from(&conn.stats().path));
                }
                let dos = self.scenes.client(&msg, Instant::now());
                self.act(dos);
                self.to_feed(ToCompositor::Surface(msg));
                for allow in allows {
                    self.to_feed(allow);
                }
                if presented {
                    self.scene_pace();
                }
            }
            FromClient::Model(cbor) => {
                self.to_feed(ToCompositor::Model(cbor));
                self.scene_pace();
            }
            FromClient::Want(ids) => {
                if let Some(client) = &self.client {
                    for id in ids {
                        client.blob(match self.blobs.get(&id) {
                            Some(bytes) => Blob::Bytes { id, bytes },
                            None => Blob::Missing(id),
                        });
                    }
                }
            }
        }
    }
}

/// The shell scene's pace as the compositor was told it
/// (`Pace{scene_frames}`), one per client: [`crate::pace::frames`] of the
/// path's least RTT and the Mac's screen. The least RTT, not the smoothed
/// one: a queue in the network must not send more frames into it.
#[derive(Default)]
pub(crate) struct ScenePace {
    told: Option<u32>,
}

impl ScenePace {
    /// The path is `path` and the Mac's screen refreshes at `refresh_mhz`
    /// (0: unknown) now: the `Pace` to tell the compositor, if it is not
    /// what it was told.
    pub fn follow(&mut self, path: pace::Path, refresh_mhz: u32) -> Option<ToCompositor> {
        let scene_frames = pace::frames(path.min_rtt, refresh_mhz);
        if self.told == Some(scene_frames) {
            return None;
        }
        self.told = Some(scene_frames);
        Some(ToCompositor::Pace { scene_frames })
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    if let Some(at) = deadline {
        tokio::time::sleep_until(at.into()).await;
    }
}

/// "ubuntu 26.04", from os-release.
fn os() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let field = |key: &str| release.lines().find_map(|l| l.strip_prefix(key)).map(|v| v.trim_matches('"').to_string()).unwrap_or_default();
    format!("{} {}", field("ID="), field("VERSION_ID=")).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pace::{self, Path};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// quinn's smoothed RTT and its least RTT.
    fn path(rtt: u64, min_rtt: u64) -> Path {
        Path { rtt: ms(rtt), min_rtt: ms(min_rtt), cwnd: 1 << 20 }
    }

    fn told(scene_frames: u32) -> Option<ToCompositor> {
        Some(ToCompositor::Pace { scene_frames })
    }

    /// T24. The compositor hears the shell scene's frames ahead
    /// (`Pace{scene_frames}`) by the formula of the windows' pace
    /// (`pace::frames` of the least RTT and the Mac's screen): at once for
    /// a new client, again whenever the least RTT or the Mac's screen
    /// changes it, and not on every event that reads the path.
    #[test]
    fn pace_follows_rtt() {
        let (wifi, wifi_fast, home) = (pace::frames(ms(30), 60_000), pace::frames(ms(30), 120_000), pace::frames(ms(2), 60_000));
        assert!(wifi > 2 && wifi_fast != wifi && home != wifi, "the cases differ: {wifi}, {wifi_fast}, {home}");
        let mut scene = ScenePace::default();
        assert_eq!(scene.follow(path(30, 30), 60_000), told(wifi), "a new client: the compositor is told at once");
        assert_eq!(scene.follow(path(30, 30), 60_000), None, "the same pace is not told again on every event");
        assert_eq!(scene.follow(path(90, 30), 60_000), None, "a queue in the network (srtt grows, the least RTT stays) does not raise it");
        assert_eq!(scene.follow(path(30, 30), 120_000), told(wifi_fast), "the Mac's screen went to 120 Hz: more frames ahead");
        assert_eq!(scene.follow(path(30, 30), 0), told(wifi), "an unknown refresh counts as 60 Hz");
        assert_eq!(scene.follow(path(2, 2), 0), told(home), "the least RTT fell: fewer frames ahead");
        assert_eq!(scene.follow(path(2, 2), 60_000), None, "60 Hz said at last: the same pace");
        assert_eq!(ScenePace::default().follow(path(2, 2), 60_000), told(home), "the next client is told even what the last one was");
    }
}
