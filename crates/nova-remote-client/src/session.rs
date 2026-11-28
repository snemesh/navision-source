// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A connection's life, as a state machine with no I/O: the app feeds it
//! what happened ([`Event`]) and does what it says ([`Do`]). It starts
//! over SSH, connects with the token, and when the link drops comes back
//! with the session's ticket, so the person finds the same windows; if the
//! server no longer knows the ticket, or said its desk ends, it starts
//! over SSH again. Retries
//! slow down while the server stays away and go on until the person
//! disconnects: the server and its programs are still there. SSH behind
//! an ended desk is retried only while its failure passes by itself, and
//! for [`SSH_RETRY_FOR`] at most. A link that stays down for
//! [`SSH_PROBE_AFTER`] is asked about over SSH too: `nova-remote attach`
//! starts `nova-remoted` again if it died without a word (OOM, a crash, a
//! hard reboot), and the ticket, or a new desk, finds the session there.

use crate::apps::{scene, Input, Route, Scenes};
use crate::bootstrap::{Failed, REFUSED_SSH};
use nova_remote_protocol::control::Leave;
use nova_remote_protocol::hello::{Answer, Attach, Auth, Refusal};
use nova_remote_protocol::surface::{AppFrame, SurfaceId};
use std::time::{Duration, Instant};

/// The first retry after a drop: a Wi‑Fi hiccup is over by then.
pub const FIRST_RETRY: Duration = Duration::from_millis(500);
/// The longest wait between retries: a server back after a reboot is found
/// within this, and a retry is one small packet.
pub const LAST_RETRY: Duration = Duration::from_secs(10);
/// A desk that ends sooner than this after the Mac came on it ended as
/// soon as it was up: something on the server keeps it from running.
pub const QUICK_DESK: Duration = Duration::from_secs(60);
/// How long SSH behind an ended desk is tried again before the person
/// reads why it fails: a server that reboots is back well within it.
pub const SSH_RETRY_FOR: Duration = Duration::from_secs(120);
/// How long the link stays down before SSH asks whether `nova-remoted` is
/// still there, and then again as often while it stays down. The port is
/// knocked on meanwhile as before: a Wi‑Fi hiccup or a sleeping Mac is over
/// well within it, and SSH (one `nova-remote attach`, which answers at once
/// when the service lives) is too heavy to run on every retry. A service
/// that died is found by the first ask after it, so this is how long the
/// person waits then.
pub const SSH_PROBE_AFTER: Duration = Duration::from_secs(30);
/// What `ssh` says when the machine is not there yet (it reboots, the
/// network is down): it passes by itself. Any other refusal (no key, a
/// changed host key) does not.
const PASSING_SSH: [&str; 6] =
    ["connect to host", "timed out", "Connection closed", "Connection reset", "kex_exchange_identification", "Could not resolve hostname"];
/// Quick desk ends in a row after which the Mac stops starting new ones.
const QUICK_ENDS: u32 = 3;
/// Where the person finds why the desk ends: the desk's log on the server.
const DESK_LOG: &str = "~/.local/state/nova/remote/desk.log";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Not connected, nothing under way.
    Idle,
    /// `ssh … nova-remote attach` runs.
    Ssh,
    /// QUIC connects and says hello.
    Connecting,
    Live { session: String },
    /// The link dropped; the next try is due at `at`.
    Lost { at: Instant, tries: u32 },
    /// It could not start; the reason, for the person.
    Failed(String),
}

#[derive(Debug)]
pub enum Event {
    /// The person pressed «Подключиться».
    Connect,
    /// The person pressed «Отключиться».
    Disconnect,
    Ssh(Result<Attach, Failed>),
    Answered(Answer),
    /// The server handed a new ticket for coming back.
    Ticket(String),
    /// The server says why it is ending the connection, before it does.
    Left(Leave),
    /// QUIC could not connect, or the connection ended.
    Dropped(String),
    /// A wait the session asked for is over.
    Due,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    /// Run `bootstrap::attach` on a worker thread, then send [`Event::Ssh`].
    RunSsh,
    /// Connect to the server's port, pinning `fingerprint`, and say hello
    /// with `auth`.
    Connect { port: u16, fingerprint: String, auth: Auth },
    /// Send [`Event::Due`] at this instant.
    WakeAt(Instant),
    /// Close the connection, if there is one.
    Close,
}

#[derive(Debug)]
pub struct Session {
    state: State,
    /// Where the server is, from the last SSH start.
    attach: Option<Attach>,
    /// The ticket of the session, from the last welcome.
    ticket: Option<String>,
    /// Tries since the link was last up: how long the next wait is.
    tries: u32,
    /// When the Mac last came on a desk (its welcome).
    up: Option<Instant>,
    /// Desks in a row that ended within [`QUICK_DESK`] of the Mac coming on them.
    quick_ends: u32,
    /// The SSH under way started by itself, behind an ended desk, not by
    /// the person's press: if it fails, it is tried again.
    ssh_again: bool,
    /// When the last desk ended: SSH for a new one is tried until
    /// [`SSH_RETRY_FOR`] after it.
    ended: Option<Instant>,
    /// While the link is down: when SSH next asks whether the service is
    /// still there ([`SSH_PROBE_AFTER`]).
    probe_at: Option<Instant>,
    /// When SSH started to ask after a lost link's service (the state stays
    /// `Lost`), while it runs: whatever it fails with, the port is knocked
    /// on again. The port waits for its answer for [`SSH_PROBE_AFTER`]; an
    /// ask that has not answered by then (a link that died under ssh, a
    /// server that does not answer) is knocked past, not waited on for ever,
    /// and no other ask starts while it runs.
    asked: Option<Instant>,
    /// The app windows the connection shows by their scenes.
    scenes: Scenes,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            state: State::Idle,
            attach: None,
            ticket: None,
            tries: 0,
            up: None,
            quick_ends: 0,
            ssh_again: false,
            ended: None,
            probe_at: None,
            asked: None,
            scenes: Scenes::default(),
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The desk ended and SSH for a new one is waited for or under way:
    /// the ended desk's picture is no longer what the server has.
    pub fn restarting(&self) -> bool {
        self.ended.is_some() && matches!(self.state, State::Lost { .. } | State::Ssh)
    }

    /// An app window's frame (`surface::ToClient::Scene`), into the app
    /// windows' replica; what it answers is the app's to do (a `Resend`
    /// to send). A frame of a connection that is over changes nothing.
    pub fn scene(&mut self, frame: AppFrame) -> scene::Applied {
        match self.state {
            State::Live { .. } => self.scenes.apply(frame),
            _ => scene::Applied::Waiting,
        }
    }

    /// The app windows as their last frames left them.
    pub fn scenes(&self) -> &Scenes {
        &self.scenes
    }

    /// The app windows, to draw their hints' motions with.
    pub fn scenes_mut(&mut self) -> &mut Scenes {
        &mut self.scenes
    }

    /// The person's press or wheel over app window `id` (`input` in the
    /// window's logical points), through the hints of its last frame
    /// ([`crate::apps::Motion::input`]): answered here ([`Route::Own`]) or
    /// sent to the server ([`Route::Server`]). A window with no frame here,
    /// or no connection up, leaves it to the server.
    pub fn input(&mut self, id: SurfaceId, input: Input, now: Instant) -> Route {
        if !matches!(self.state, State::Live { .. }) {
            return Route::Server;
        }
        self.scenes.window_mut(id).map_or(Route::Server, |w| w.motion_mut().input(input, now))
    }

    /// App window `id` is gone, or comes by its pixels again (`Size`): its
    /// replica goes, the parts of a frame not done yet with it.
    pub fn gone(&mut self, id: SurfaceId) {
        self.scenes.gone(id);
    }

    pub fn on(&mut self, event: Event, now: Instant) -> Vec<Do> {
        match (event, &self.state) {
            (Event::Disconnect, _) => {
                self.state = State::Idle;
                self.ticket = None;
                self.probe_at = None;
                self.asked = None;
                vec![Do::Close]
            }
            // The person's start counts the desk's quick ends anew.
            (Event::Connect, State::Idle | State::Failed(_)) => {
                self.quick_ends = 0;
                self.ended = None;
                self.probe_at = None;
                self.asked = None;
                self.ssh(false)
            }
            // The ask after a lost link's service answered: the ticket
            // comes back to the same session (a service started anew
            // refuses it, and SSH starts over for a desk).
            (Event::Ssh(Ok(attach)), State::Lost { .. }) if self.asked.is_some() => {
                self.asked = None;
                let auth = self.ticket.clone().map_or_else(|| Auth::Token(attach.token.clone()), Auth::Ticket);
                let go = Do::Connect { port: attach.port, fingerprint: attach.fingerprint.clone(), auth };
                self.attach = Some(attach);
                self.state = State::Connecting;
                vec![go]
            }
            // It failed: the machine may be away as a whole; the port is
            // knocked on again, as before the ask.
            (Event::Ssh(Err(failed)), State::Lost { .. }) if self.asked.is_some() => {
                tracing::warn!(%failed, "remote: SSH asking after the lost service failed, knocking on its port again");
                self.asked = None;
                self.lost(now)
            }
            // A late answer of the ask, while a knock past it is under way
            // or came through: where the service is now, for the next knock.
            (Event::Ssh(result), State::Connecting | State::Live { .. }) if self.asked.is_some() => {
                self.asked = None;
                if let Ok(attach) = result {
                    self.attach = Some(attach);
                    // It found the service: the next ask waits its time again.
                    self.probe_at = Some(now + SSH_PROBE_AFTER);
                }
                vec![]
            }
            (Event::Ssh(Ok(attach)), State::Ssh) => {
                let go = Do::Connect { port: attach.port, fingerprint: attach.fingerprint.clone(), auth: Auth::Token(attach.token.clone()) };
                self.attach = Some(attach);
                self.state = State::Connecting;
                vec![go]
            }
            // The machine behind an ended desk may be rebooting: wait and
            // try again, for a while; what does not pass is said at once.
            (Event::Ssh(Err(failed)), State::Ssh) if self.ssh_again && passes(&failed) && !self.retried_long(now) => {
                tracing::warn!(%failed, "remote: SSH for a new desk failed, trying again");
                self.lost(now)
            }
            (Event::Ssh(Err(failed)), State::Ssh) => {
                self.state = State::Failed(failed.to_string());
                vec![]
            }
            (Event::Answered(Answer::Welcome(welcome)), State::Connecting) => {
                self.ticket = Some(welcome.ticket);
                self.tries = 0;
                self.probe_at = None;
                self.up = Some(now);
                self.ended = None;
                // The server sends each app window whole on a new connection.
                self.scenes.reconnected();
                self.state = State::Live { session: welcome.session };
                vec![]
            }
            // The ticket is no good any more (the server restarted): start over.
            (Event::Answered(Answer::Refused(Refusal::Auth)), State::Connecting) if self.ticket.is_some() => {
                self.ticket = None;
                self.ssh(false)
            }
            (Event::Answered(Answer::Refused(refusal)), State::Connecting) => {
                self.state = State::Failed(refused(&refusal));
                vec![Do::Close]
            }
            (Event::Ticket(ticket), State::Live { .. }) => {
                self.ticket = Some(ticket);
                vec![]
            }
            // Another device took the session: coming back would take it
            // from there in turn, so this one stops and says so.
            (Event::Left(Leave::TakenOver { by }), State::Live { .. }) => {
                self.ticket = None;
                self.state = State::Failed(format!("Сеанс открыли на другом устройстве ({by})"));
                vec![Do::Close]
            }
            (Event::Left(Leave::SessionEnded), State::Live { .. }) => {
                self.ticket = None;
                self.state = State::Failed("Сеанс на сервере закончился".into());
                vec![Do::Close]
            }
            // The desk ends (it was restarted, or it went away): the ticket
            // finds no desk to come back to, and only `nova-remote attach`
            // starts one. So the drop that follows is retried over SSH, for
            // a new desk. A desk that ends as soon as it is up, again and
            // again, is not started for ever: the person reads where its log is.
            (Event::Left(Leave::Stopping), State::Live { .. }) => {
                self.ticket = None;
                self.attach = None;
                self.ended = Some(now);
                let quick = self.up.is_some_and(|up| now.saturating_duration_since(up) < QUICK_DESK);
                self.quick_ends = if quick { self.quick_ends + 1 } else { 0 };
                if self.quick_ends < QUICK_ENDS {
                    return vec![];
                }
                self.state = State::Failed(format!("Стол на сервере закрывается сразу после запуска. Журнал: {DESK_LOG}"));
                vec![Do::Close]
            }
            (Event::Left(Leave::Stopping), _) => {
                self.ticket = None;
                self.attach = None;
                self.ended = Some(now);
                vec![]
            }
            (Event::Dropped(why), State::Connecting) if self.ticket.is_none() => {
                self.state = State::Failed(format!("Не удалось подключиться: {why}"));
                vec![]
            }
            (Event::Dropped(_), State::Live { .. } | State::Connecting) => self.lost(now),
            // The ask is under way: its answer comes as `Ssh`.
            (Event::Due, State::Lost { .. }) if self.asked.is_some_and(|at| now < at + SSH_PROBE_AFTER) => vec![],
            (Event::Due, &State::Lost { tries, .. }) => match &self.attach {
                // Down for long: the service may have died without a word.
                // The state stays `Lost` (the dimmed desk) while SSH asks.
                Some(_) if self.asked.is_none() && self.probe_at.is_some_and(|at| now >= at) => {
                    tracing::info!(tries, "remote: the link stays down, asking over SSH whether the service is still there");
                    self.probe_at = Some(now + SSH_PROBE_AFTER);
                    self.tries = tries + 1;
                    self.asked = Some(now);
                    vec![Do::RunSsh]
                }
                Some(attach) => {
                    let go = Do::Connect { port: attach.port, fingerprint: attach.fingerprint.clone(), auth: self.auth() };
                    self.state = State::Connecting;
                    self.tries = tries + 1;
                    vec![go]
                }
                None => {
                    self.tries = tries + 1;
                    self.ssh(true)
                }
            },
            // Anything else is late news of something already over.
            _ => vec![],
        }
    }

    fn auth(&self) -> Auth {
        match (&self.ticket, &self.attach) {
            (Some(ticket), _) => Auth::Ticket(ticket.clone()),
            (None, Some(attach)) => Auth::Token(attach.token.clone()),
            (None, None) => Auth::Token(String::new()),
        }
    }

    /// SSH behind the ended desk has been tried for [`SSH_RETRY_FOR`].
    fn retried_long(&self, now: Instant) -> bool {
        self.ended.is_some_and(|e| now.saturating_duration_since(e) >= SSH_RETRY_FOR)
    }

    /// `again`: it starts by itself, not by the person's press.
    fn ssh(&mut self, again: bool) -> Vec<Do> {
        self.ssh_again = again;
        // This run is the one the app hears: an ask still under way is not.
        self.asked = None;
        self.state = State::Ssh;
        vec![Do::RunSsh]
    }

    fn lost(&mut self, now: Instant) -> Vec<Do> {
        let tries = self.tries;
        let wait = FIRST_RETRY.saturating_mul(1 << tries.min(5)).min(LAST_RETRY);
        let at = now + wait;
        self.probe_at.get_or_insert(now + SSH_PROBE_AFTER);
        self.state = State::Lost { at, tries };
        vec![Do::WakeAt(at)]
    }
}

/// Whether an SSH failure passes by itself, so it is worth trying again.
fn passes(failed: &Failed) -> bool {
    match failed {
        Failed::NoServer(_) => true,
        // A refusal outweighs the passing words that come with it.
        Failed::Ssh { detail, .. } => !REFUSED_SSH.iter().any(|r| detail.contains(r)) && PASSING_SSH.iter().any(|p| detail.contains(p)),
        Failed::NoSsh(_) | Failed::Version { .. } | Failed::Garbled { .. } => false,
    }
}

fn refused(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Version(oldest, newest) => format!("Сервер говорит на версиях протокола {oldest}–{newest}: обновите сервер или приложение"),
        Refusal::Auth => "Сервер не принял вход: подключитесь заново".into(),
        Refusal::Other(why) => why.clone(),
    }
}

#[cfg(test)]
mod tests;

/// T26 (5): the session hands an app window's scene to its replica.
#[cfg(test)]
mod apps {
    use super::*;
    use nova_paint::Prim;
    use nova_remote_protocol::hello::{Peer, Welcome};
    use nova_remote_protocol::scene::{Delta, Lenient, Piece};
    use nova_remote_protocol::surface::{AppBody, SurfaceId, ToServer};

    const A: SurfaceId = SurfaceId(5);

    fn attach() -> Attach {
        Attach { port: 60001, fingerprint: "fp".into(), token: "t1".into(), versions: (1, 1), build: String::new() }
    }

    fn welcome(ticket: &str) -> Event {
        Event::Answered(Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: ticket.into(), server: Peer::default() }))
    }

    fn live(now: Instant) -> Session {
        let mut s = Session::new();
        s.on(Event::Connect, now);
        s.on(Event::Ssh(Ok(attach())), now);
        s.on(welcome("tk1"), now);
        assert_eq!(s.state(), &State::Live { session: "s".into() });
        s
    }

    fn pieces(of: &[f32]) -> Vec<Lenient<Piece>> {
        of.iter().map(|a| Lenient::Known(Piece::Prim(Prim::Opacity(*a)))).collect()
    }

    fn frame(serial: u64, epoch: u64, body: AppBody) -> AppFrame {
        AppFrame { id: A, serial, epoch, at_us: 0, size: (640.0, 480.0), scale: 2.0, motion: true, body, hints: None, done: true }
    }

    fn keeps(front: u32, middle: &[f32]) -> AppBody {
        AppBody::Delta(Delta { front, back: 0, middle: pieces(middle) })
    }

    #[test]
    fn a_live_session_hands_an_apps_frame_to_its_replica() {
        let now = Instant::now();
        let mut s = live(now);
        assert_eq!(s.scene(frame(1, 1, AppBody::Whole(pieces(&[0.1, 0.2])))), scene::Applied::Changed(vec![]));
        assert_eq!(s.scenes().window(A).expect("the window has its frame").list(), pieces(&[0.1, 0.2]));
        assert_eq!(s.scene(frame(2, 1, keeps(1, &[0.3]))), scene::Applied::Changed(vec![]));
        assert_eq!(s.scenes().window(A).unwrap().list(), pieces(&[0.1, 0.3]));
        assert_eq!(s.scene(frame(3, 1, keeps(9, &[]))), scene::Applied::Resend(ToServer::Resend { id: A }), "the app sends what the replica asks");
    }

    #[test]
    fn a_new_connection_starts_the_apps_windows_over() {
        let now = Instant::now();
        let mut s = live(now);
        assert_eq!(s.scene(frame(40, 5, AppBody::Whole(pieces(&[0.1, 0.2])))), scene::Applied::Changed(vec![]));
        s.on(Event::Dropped("timeout".into()), now);
        assert!(!matches!(s.scene(frame(41, 5, keeps(2, &[0.4]))), scene::Applied::Changed(_)), "late news of the dropped link");
        s.on(Event::Due, now + FIRST_RETRY);
        s.on(welcome("tk2"), now);
        assert_eq!(s.state(), &State::Live { session: "s".into() });
        assert!(!matches!(s.scene(frame(1, 1, keeps(2, &[0.5]))), scene::Applied::Changed(_)), "no delta on what the old connection left");
        let fresh = frame(2, 1, AppBody::Whole(pieces(&[0.7])));
        assert_eq!(s.scene(fresh), scene::Applied::Changed(vec![]), "the new server counts generations from its own start");
        assert_eq!(s.scenes().window(A).unwrap().list(), pieces(&[0.7]));
    }

    /// Guard: with no connection up, an app's frame is late news.
    #[test]
    fn an_apps_frame_with_no_live_connection_changes_nothing() {
        let now = Instant::now();
        let mut s = Session::new();
        assert_eq!(s.scene(frame(1, 1, AppBody::Whole(pieces(&[0.1])))), scene::Applied::Waiting);
        assert!(s.scenes().window(A).is_none());
        s.on(Event::Connect, now);
        assert_eq!(s.scene(frame(1, 1, AppBody::Whole(pieces(&[0.1])))), scene::Applied::Waiting, "while SSH runs");
        assert!(s.scenes().window(A).is_none());
    }
}

/// T37b: a press or a wheel over an app window drawn from
/// its scene goes through the hints of its last frame (`Session::input`);
/// a window that is gone, or comes by its pixels again, leaves the
/// replica (`Session::gone`).
#[cfg(test)]
mod t37b {
    use super::*;
    use crate::apps::motion::tests::{known, op, press, scroll, with_button};
    use nova_anim::RectF;
    use nova_remote_protocol::input::ScrollSource;
    use nova_remote_protocol::surface::Hint;
    use nova_remote_protocol::hello::{Peer, Welcome};
    use nova_remote_protocol::scene::{Delta, Lenient, Piece};
    use nova_remote_protocol::surface::AppBody;

    const A: SurfaceId = SurfaceId(5);
    const B: SurfaceId = SurfaceId(9);
    const SAVE: RectF = RectF { x: 20.0, y: 10.0, w: 80.0, h: 32.0 };

    fn live(now: Instant) -> Session {
        let attach = Attach { port: 60001, fingerprint: "fp".into(), token: "t1".into(), versions: (1, 1), build: String::new() };
        let mut s = Session::new();
        s.on(Event::Connect, now);
        s.on(Event::Ssh(Ok(attach)), now);
        s.on(Event::Answered(Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: "tk".into(), server: Peer::default() })), now);
        assert_eq!(s.state(), &State::Live { session: "s".into() }, "the harness: the session is live");
        s
    }

    fn frame(id: SurfaceId, serial: u64, epoch: u64, body: AppBody, hints: Option<&[Hint]>, done: bool) -> AppFrame {
        let hints = hints.map(|h| h.iter().cloned().map(Lenient::Known).collect());
        AppFrame { id, serial, epoch, at_us: 0, size: (640.0, 480.0), scale: 2.0, motion: true, body, hints, done }
    }

    fn whole(list: &[Piece]) -> AppBody {
        AppBody::Whole(known(list))
    }

    /// Window A: a list with the glass button «save» and a list «files»
    /// scrolled over the pieces before it, both hinted.
    fn hinted(s: &mut Session) {
        let list = with_button(4, "save", SAVE);
        let hints = [press("save", SAVE), scroll("files", (0, 4))];
        assert_eq!(s.scene(frame(A, 1, 1, whole(&list), Some(&hints), true)), scene::Applied::Changed(vec![]), "the harness: A's frame is applied");
        assert_eq!(s.scenes().window(A).unwrap().motion().laid(), hints, "the harness: both hints lie on it");
    }

    /// Acceptance (1): a press or a wheel over an app window goes where
    /// its hints say ([`Motion::input`](crate::apps::Motion::input)); the
    /// kinds answer nothing themselves yet (T45, T48), so over the hinted
    /// button, the hinted list and elsewhere in the window it goes to the
    /// server, as before.
    #[test]
    fn input_over_an_apps_window_goes_through_its_hints() {
        let now = Instant::now();
        let mut s = live(now);
        hinted(&mut s);
        let over_save = (SAVE.x + SAVE.w / 2.0, SAVE.y + SAVE.h / 2.0);
        assert_eq!(s.input(A, Input::Press { pos: over_save }, now), Route::Server, "a press over the hinted button");
        assert_eq!(s.input(A, Input::Wheel { pos: (150.0, 100.0), by: (0.0, -24.0), source: ScrollSource::Finger, stop: false }, now), Route::Own, "a wheel over the hinted list");
        assert_eq!(s.input(A, Input::Press { pos: (600.0, 400.0) }, now), Route::Server, "a press over nothing hinted");
        // The input changed nothing of the window's frame.
        assert_eq!(s.scenes().window(A).unwrap().list(), known(&with_button(4, "save", SAVE)));
        assert_eq!(s.scenes().window(A).unwrap().motion().laid(), [press("save", SAVE), scroll("files", (0, 4))]);
    }

    /// Acceptance (1), the edges: input over a window the replica has no
    /// frame of (it comes by its pixels, or its first frame is still in
    /// parts), over one that is gone, and with no connection up, goes to
    /// the server: there is nothing here to answer it.
    #[test]
    fn input_over_a_window_with_no_scene_goes_to_the_server() {
        let now = Instant::now();
        let press = Input::Press { pos: (10.0, 10.0) };
        let mut idle = Session::new();
        assert_eq!(idle.input(A, press, now), Route::Server, "no connection");
        let mut s = live(now);
        assert_eq!(s.input(A, press, now), Route::Server, "no frame of A yet");
        assert_eq!(s.scene(frame(B, 1, 1, whole(&[op(0.1)]), None, false)), scene::Applied::Waiting, "the harness: B's first frame is in parts");
        assert_eq!(s.input(B, Input::Wheel { pos: (10.0, 10.0), by: (0.0, 3.0), source: ScrollSource::Wheel, stop: false }, now), Route::Server, "B's first frame is not done");
        hinted(&mut s);
        s.gone(A);
        assert_eq!(s.input(A, press, now), Route::Server, "A is gone");
    }

    /// Acceptance (2): a window that is gone (`Gone`) or comes by its
    /// pixels again (`Size`) leaves the replica: no list, no `Presented`
    /// for it, and a late delta of its old generation is not drawn on the
    /// list it had; the other windows keep theirs.
    #[test]
    fn a_window_that_is_gone_leaves_the_replica() {
        let now = Instant::now();
        let mut s = live(now);
        hinted(&mut s);
        assert_eq!(s.scene(frame(B, 1, 1, whole(&[op(0.9)]), None, true)), scene::Applied::Changed(vec![]));
        s.gone(A);
        assert!(s.scenes().window(A).is_none(), "A's replica went with it");
        assert_eq!(s.scenes().presented(A), None, "nothing to tell of A");
        assert_eq!(s.scenes().window(B).expect("B stays").list(), known(&[op(0.9)]), "B's list is its own");
        assert!(s.scenes().presented(B).is_some(), "B's frame is still told shown");
        // A frame of A late on the way, a delta on the list it had.
        let late = s.scene(frame(A, 2, 1, AppBody::Delta(Delta { front: 3, back: 0, middle: known(&[op(0.6)]) }), None, true));
        assert!(!matches!(late, scene::Applied::Changed(_)), "a delta on A's old list is not drawn: the list is gone ({late:?})");
        // A comes by its scene again: its whole frame starts it anew.
        assert_eq!(s.scene(frame(A, 3, 2, whole(&[op(0.4)]), None, true)), scene::Applied::Changed(vec![]));
        assert_eq!(s.scenes().window(A).unwrap().list(), known(&[op(0.4)]));
        assert_eq!(s.scenes().window(A).unwrap().motion().laid(), [], "the hints of the window that went went with it");
    }

    /// Acceptance (2): the parts of a frame not done yet go with the
    /// window: a part after it does not join them.
    #[test]
    fn a_window_that_is_gone_drops_its_frame_in_parts() {
        let now = Instant::now();
        let mut s = live(now);
        assert_eq!(s.scene(frame(A, 1, 1, whole(&[op(0.1), op(0.2)]), None, false)), scene::Applied::Waiting, "the harness: the first part");
        s.gone(A);
        assert!(s.scenes().window(A).is_none());
        assert_eq!(s.scene(frame(A, 1, 1, whole(&[op(0.3)]), None, true)), scene::Applied::Changed(vec![]));
        assert_eq!(s.scenes().window(A).unwrap().list(), known(&[op(0.3)]), "the part before the window went is not in its list");
    }

    /// Guard: with no connection up, a window going changes nothing and
    /// does not fail.
    #[test]
    fn a_window_gone_with_no_connection_is_nothing() {
        let mut s = Session::new();
        s.gone(A);
        assert!(s.scenes().window(A).is_none());
        assert_eq!(s.state(), &State::Idle);
    }
}

/// T65b: after the desk ends the Mac starts a new one over
/// SSH (T65). A new desk that ends as soon as it is up is not started
/// again and again: on the third quick end in a row the Mac stops and
/// says where the desk's log is. And an SSH that fails behind an ended
/// desk (the server reboots, the network is down) is tried again with a
/// growing wait, as the ticket was before T65, not once.
#[cfg(test)]
mod t65b {
    use super::*;
    use nova_remote_protocol::hello::{Peer, Welcome};

    /// The desk's log on the server, where the person finds why it ends.
    const DESK_LOG: &str = "~/.local/state/nova/remote/desk.log";
    /// How long a desk that ends as soon as it is up lives.
    const QUICK: Duration = Duration::from_secs(2);
    /// How long a desk the person works at lives: far over any «quick».
    pub(super) const LONG: Duration = Duration::from_secs(5 * 60);
    /// How long `nova-remote attach` takes.
    pub(super) const SSH_TAKES: Duration = Duration::from_secs(1);

    pub(super) fn attach(token: &str) -> Attach {
        Attach { port: 60001, fingerprint: "fp".into(), token: token.into(), versions: (1, 1), build: String::new() }
    }

    pub(super) fn welcome(ticket: &str) -> Event {
        Event::Answered(Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: ticket.into(), server: Peer::default() }))
    }

    /// The machine the SSH goes to is not there (it reboots).
    fn down() -> Failed {
        Failed::Ssh { host: "db".into(), detail: "ssh: connect to host db port 22: Connection refused".into() }
    }

    /// The person pressed «Подключиться» at `at`: desk 1 is up.
    pub(super) fn live(at: Instant) -> Session {
        let mut s = Session::new();
        assert_eq!(s.on(Event::Connect, at), [Do::RunSsh], "the harness");
        s.on(Event::Ssh(Ok(attach("t1"))), at);
        s.on(welcome("tk1"), at);
        assert_eq!(s.state(), &State::Live { session: "s".into() }, "the harness: the session is live");
        s
    }

    /// SSH started desk `n` at `at` and the Mac is on it.
    pub(super) fn new_desk(s: &mut Session, at: Instant, n: u32) {
        let go = s.on(Event::Ssh(Ok(attach(&format!("t{n}")))), at);
        assert_eq!(go, [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Token(format!("t{n}")) }], "desk {n}'s token");
        assert!(s.on(welcome(&format!("tk{n}")), at).is_empty());
        assert_eq!(s.state(), &State::Live { session: "s".into() }, "on desk {n}");
    }

    /// The desk ends at `at`: the server says it stops, the link drops,
    /// and every wait the session asks for is waited, until it runs SSH,
    /// gives up or asks for nothing more. What it asked, and when the
    /// last of it was.
    pub(super) fn the_desk_ends(s: &mut Session, at: Instant) -> (Vec<Do>, Instant) {
        let mut did = s.on(Event::Left(Leave::Stopping), at);
        did.extend(s.on(Event::Dropped("the compositor went away".into()), at));
        let mut next = did.clone();
        let mut now = at;
        for _ in 0..8 {
            if did.contains(&Do::RunSsh) || matches!(s.state(), State::Failed(_)) {
                break;
            }
            let Some(due) = next.iter().find_map(|d| match d { Do::WakeAt(due) => Some(*due), _ => None }) else { break };
            now = due;
            next = s.on(Event::Due, now);
            did.extend(next.iter().cloned());
        }
        (did, now)
    }

    /// Desk after desk ends `QUICK` after it came up, `ends` times from
    /// desk 1 up at `at`, each new one started as the session asks; what
    /// the last end led to, and when.
    fn quick_ends(s: &mut Session, mut at: Instant, ends: u32) -> (Vec<Do>, Instant) {
        let mut last = (vec![], at);
        for n in 1..=ends {
            at += QUICK;
            last = the_desk_ends(s, at);
            if n < ends {
                assert!(last.0.contains(&Do::RunSsh), "quick end {n} still starts a new desk over SSH: {:?}, now {:?}", last.0, s.state());
                at = last.1 + SSH_TAKES;
                new_desk(s, at, n + 1);
            }
        }
        last
    }

    /// Acceptance (1): three desks in a row end as soon as they are up,
    /// each reached its welcome: the third end runs no SSH, the person
    /// reads why and where the desk's log is, and nothing starts again by
    /// itself.
    #[test]
    fn t65b_three_quick_desk_ends_stop_with_the_desk_log() {
        let start = Instant::now();
        let mut s = live(start);
        let (did, then) = quick_ends(&mut s, start, 3);
        assert!(!did.contains(&Do::RunSsh), "no fourth desk over SSH: {did:?}, now {:?}", s.state());
        let State::Failed(why) = s.state().clone() else { panic!("the Mac gives up: {:?} after {did:?}", s.state()) };
        assert!(why.contains(DESK_LOG), "the person reads where the desk's log is: {why:?}");
        assert!(why.to_lowercase().contains("стол"), "and that it is the desk that ends: {why:?}");
        assert_eq!(s.on(Event::Due, then + LAST_RETRY), [], "a late wait starts nothing");
        assert_eq!(s.on(Event::Dropped("closed".into()), then + LAST_RETRY), [], "a late drop starts nothing");
        assert_eq!(s.state(), &State::Failed(why));
    }

    /// Acceptance (1), from it: after the Mac gave up, the person's
    /// «Подключиться» counts from nothing: one quick end of the desk it
    /// starts goes to SSH again, it is not given up at once.
    #[test]
    fn t65b_connecting_after_giving_up_counts_anew() {
        let start = Instant::now();
        let mut s = live(start);
        let (_, then) = quick_ends(&mut s, start, 3);
        assert!(matches!(s.state(), State::Failed(_)), "the harness: the Mac gave up after three quick ends, now {:?}", s.state());
        let at = then + Duration::from_secs(30);
        assert_eq!(s.on(Event::Connect, at), [Do::RunSsh], "the person starts over");
        new_desk(&mut s, at + SSH_TAKES, 5);
        let (did, _) = the_desk_ends(&mut s, at + SSH_TAKES + QUICK);
        assert!(did.contains(&Do::RunSsh), "a quick end after the person's start is the first one: {did:?}, now {:?}", s.state());
    }

    /// Guard: a desk the person worked at does not end quickly, whatever
    /// came before it: its end goes to SSH as soon as after a drop, even
    /// after two quick ends.
    #[test]
    fn t65b_a_desk_that_lived_long_is_not_a_quick_end() {
        let start = Instant::now();
        let mut s = live(start);
        let (did, then) = quick_ends(&mut s, start, 2);
        assert!(did.contains(&Do::RunSsh), "the harness: the second quick end goes to SSH: {did:?}");
        let up = then + SSH_TAKES;
        new_desk(&mut s, up, 3);
        let end = up + LONG;
        assert!(s.on(Event::Left(Leave::Stopping), end).is_empty());
        assert_eq!(s.on(Event::Dropped("closed".into()), end), [Do::WakeAt(end + FIRST_RETRY)], "as soon as after a drop");
        assert_eq!(s.on(Event::Due, end + FIRST_RETRY), [Do::RunSsh], "a new desk over SSH, not given up: {:?}", s.state());
    }

    /// Acceptance (2): the desk ended and the server went away with it (it
    /// reboots): the SSH that fails is tried again, the wait growing to
    /// `LAST_RETRY` and the Mac not giving up within the minute (T65c: it
    /// gives up after about two); when the server is back,
    /// it gets the new desk's token.
    #[test]
    fn t65b_an_ssh_that_fails_behind_an_ended_desk_is_retried_slower() {
        let start = Instant::now();
        let mut s = live(start);
        let (did, mut at) = the_desk_ends(&mut s, start + LONG);
        assert!(did.contains(&Do::RunSsh), "the harness: the ended desk goes to SSH: {did:?}");
        let mut waits = Vec::new();
        for n in 1..=8 {
            let did = s.on(Event::Ssh(Err(down())), at);
            assert!(!matches!(s.state(), State::Failed(_)), "SSH {n} failed behind an ended desk: the Mac does not give up ({:?})", s.state());
            assert!(!did.contains(&Do::RunSsh), "not again at once: {did:?}");
            let Some(due) = did.iter().find_map(|d| match d { Do::WakeAt(due) => Some(*due), _ => None }) else {
                panic!("SSH {n} failed: the Mac waits and tries again: {did:?}, now {:?}", s.state())
            };
            waits.push(due - at);
            at = due;
            let again = s.on(Event::Due, at);
            assert!(again.contains(&Do::RunSsh), "SSH {n} is tried again: {again:?}, now {:?}", s.state());
            at += SSH_TAKES;
        }
        assert!(waits[0] >= FIRST_RETRY, "{waits:?}");
        assert!(waits.windows(2).all(|w| w[0] <= w[1]), "the wait grows: {waits:?}");
        assert!(waits[0] < LAST_RETRY, "it starts short: {waits:?}");
        assert_eq!(*waits.last().unwrap(), LAST_RETRY, "and stops growing at the longest: {waits:?}");
        new_desk(&mut s, at, 2);
    }

    /// Guard: the person disconnects while SSH is retried: nothing late
    /// starts it again.
    #[test]
    fn t65b_disconnecting_stops_the_ssh_retries() {
        let start = Instant::now();
        let mut s = live(start);
        let (_, at) = the_desk_ends(&mut s, start + LONG);
        s.on(Event::Ssh(Err(down())), at);
        assert_eq!(s.on(Event::Disconnect, at), [Do::Close]);
        assert_eq!(s.state(), &State::Idle);
        assert_eq!(s.on(Event::Due, at + LAST_RETRY), [], "no SSH after «Отключиться»");
        assert_eq!(s.on(Event::Ssh(Ok(attach("t2"))), at + LAST_RETRY), [], "a late SSH connects nothing");
        assert_eq!(s.state(), &State::Idle);
    }
}

/// T65c: after the desk ends the Mac tries SSH again only
/// while the failure looks like it passes by itself (no connection, a
/// time-out, no server installed yet); a refused key or a server of
/// another protocol version is said at once. Even a failure that passes
/// is tried for about two minutes at most, at the longest wait, and then
/// the person reads the last attempt's reason. A desk counts as ending
/// quickly within a minute of the Mac coming on it.
#[cfg(test)]
mod t65c {
    use super::t65b::{live, new_desk, the_desk_ends, LONG, SSH_TAKES};
    use super::*;

    const DESK_LOG: &str = "~/.local/state/nova/remote/desk.log";
    /// A desk that ends half a minute after it came up: its agent or portal
    /// gave up on its own time-out. Quick, though not within seconds.
    const HALF_MINUTE: Duration = Duration::from_secs(30);
    /// A desk that lived a minute and a half: past «quick».
    const MINUTE_AND_HALF: Duration = Duration::from_secs(90);
    /// `ssh` giving up on a machine that does not answer (`ConnectTimeout`).
    const SSH_TIMES_OUT: Duration = Duration::from_secs(crate::bootstrap::CONNECT_TIMEOUT_S as u64);
    /// About two minutes: retrying must not stop much sooner…
    const NOT_BEFORE: Duration = Duration::from_secs(90);
    /// …nor go on much past it (two minutes, counted from the end or from
    /// the first failure, then a last wait and a last SSH).
    const NOT_AFTER: Duration = Duration::from_secs(160);

    /// The machine does not answer: try `n`, told apart by its port.
    fn timed_out(n: u32) -> Failed {
        Failed::Ssh { host: "db".into(), detail: format!("ssh: connect to host db port {}: Operation timed out", 2200 + n) }
    }

    /// The SSH agent gives no key (the password manager is locked).
    fn no_key() -> Failed {
        Failed::Ssh { host: "db".into(), detail: "user@db: Permission denied (publickey).".into() }
    }

    /// The desk ended at `end` and its SSH runs: the session's first step.
    fn ended(end: Instant) -> (Session, Instant) {
        let mut s = live(end - LONG);
        let (did, at) = the_desk_ends(&mut s, end);
        assert!(did.contains(&Do::RunSsh), "the harness: the ended desk goes to SSH: {did:?}, now {:?}", s.state());
        (s, at)
    }

    fn wake(did: &[Do]) -> Option<Instant> {
        did.iter().find_map(|d| match d {
            Do::WakeAt(at) => Some(*at),
            _ => None,
        })
    }

    /// SSH fails with `failed(n)` on try `n` (each taking `takes`) until
    /// the session gives up or `until` is reached; the waits it asked for,
    /// when it gave up and after how many tries, if it did, and the time.
    fn retry(s: &mut Session, mut at: Instant, takes: Duration, until: Instant, failed: impl Fn(u32) -> Failed) -> (Vec<Duration>, Option<(Instant, u32)>, Instant) {
        let mut waits = Vec::new();
        for n in 1..=200 {
            at += takes;
            let did = s.on(Event::Ssh(Err(failed(n))), at);
            if matches!(s.state(), State::Failed(_)) {
                assert!(did.iter().all(|d| !matches!(d, Do::RunSsh | Do::WakeAt(_))), "giving up starts nothing: {did:?}");
                return (waits, Some((at, n)), at);
            }
            let Some(due) = wake(&did) else { panic!("SSH {n} failed for a while: the Mac waits or gives up: {did:?}, now {:?}", s.state()) };
            waits.push(due - at);
            at = due;
            if at >= until {
                return (waits, None, at);
            }
            let again = s.on(Event::Due, at);
            // Giving up when the wait is over is as good as on the failure.
            if matches!(s.state(), State::Failed(_)) {
                assert!(!again.contains(&Do::RunSsh), "giving up starts nothing: {again:?}");
                return (waits, Some((at, n)), at);
            }
            assert!(again.contains(&Do::RunSsh), "SSH {n} is tried again: {again:?}, now {:?}", s.state());
        }
        (waits, None, at)
    }

    /// Acceptance (3): desks that end half a minute after they came up
    /// end quickly: on the third in a row the Mac stops with the desk's log.
    #[test]
    fn t65c_a_desk_that_ends_within_a_minute_ends_quickly() {
        let start = Instant::now();
        let mut s = live(start);
        let mut at = start;
        for n in 1..=3 {
            at += HALF_MINUTE;
            let (did, then) = the_desk_ends(&mut s, at);
            if n == 3 {
                assert!(!did.contains(&Do::RunSsh), "no fourth desk over SSH: {did:?}, now {:?}", s.state());
                break;
            }
            assert!(did.contains(&Do::RunSsh), "end {n} still starts a new desk: {did:?}, now {:?}", s.state());
            at = then + SSH_TAKES;
            new_desk(&mut s, at, n + 1);
        }
        let State::Failed(why) = s.state() else { panic!("three desks that lived half a minute: the Mac gives up, now {:?}", s.state()) };
        assert!(why.contains(DESK_LOG), "with the desk's log: {why:?}");
    }

    /// Guard (3): a desk that lived a minute and a half did not end
    /// quickly: after two quick ends its end still goes to SSH.
    #[test]
    fn t65c_a_desk_that_lived_past_a_minute_is_not_a_quick_end() {
        let start = Instant::now();
        let mut s = live(start);
        let mut at = start;
        for n in 1..=3 {
            at += if n == 3 { MINUTE_AND_HALF } else { Duration::from_secs(2) };
            let (did, then) = the_desk_ends(&mut s, at);
            assert!(did.contains(&Do::RunSsh), "end {n} starts a new desk: {did:?}, now {:?}", s.state());
            at = then + SSH_TAKES;
            new_desk(&mut s, at, n + 1);
        }
    }

    /// Acceptance (2): behind an ended desk, the server speaks another
    /// protocol version (it was updated): that does not pass by itself,
    /// the person reads it at once.
    #[test]
    fn t65c_another_version_behind_an_ended_desk_is_said_at_once() {
        let (mut s, at) = ended(Instant::now() + LONG);
        let version = Failed::Version { host: "db".into(), oldest: 9, newest: 9, older: "приложение" };
        let did = s.on(Event::Ssh(Err(version.clone())), at + SSH_TAKES);
        assert_eq!(wake(&did), None, "no wait to try again: {did:?}");
        assert_eq!(s.state(), &State::Failed(version.to_string()), "the version's words, as on a first start");
        assert_eq!(s.on(Event::Due, at + LAST_RETRY), [], "nothing starts by itself");
    }

    /// Acceptance (2): behind an ended desk, SSH lets the Mac in with no
    /// key: the person reads why at once, as before T65b.
    #[test]
    fn t65c_a_refused_key_behind_an_ended_desk_is_said_at_once() {
        let (mut s, at) = ended(Instant::now() + LONG);
        let did = s.on(Event::Ssh(Err(no_key())), at + SSH_TAKES);
        assert_eq!(wake(&did), None, "no wait to try again: {did:?}");
        let State::Failed(why) = s.state() else { panic!("a refused key is said at once, now {:?}", s.state()) };
        assert!(why.contains("Permission denied"), "with ssh's own words: {why:?}");
        assert_eq!(s.on(Event::Due, at + LAST_RETRY), [], "nothing starts by itself");
    }

    /// Guard (2): what passes by itself (the machine reboots, the network
    /// is down, the server is being installed) is tried again.
    #[test]
    fn t65c_a_failure_that_passes_by_itself_is_tried_again() {
        let passing = [
            Failed::Ssh { host: "db".into(), detail: "ssh: connect to host db port 22: Connection refused".into() },
            Failed::Ssh { host: "db".into(), detail: "ssh: connect to host db port 22: Operation timed out".into() },
            Failed::Ssh { host: "db".into(), detail: "ssh: connect to host db port 22: No route to host".into() },
            Failed::Ssh { host: "db".into(), detail: "ssh: connect to host db port 22: Network is unreachable".into() },
            Failed::NoServer("db".into()),
        ];
        for failed in passing {
            let (mut s, at) = ended(Instant::now() + LONG);
            let did = s.on(Event::Ssh(Err(failed.clone())), at + SSH_TAKES);
            assert!(!matches!(s.state(), State::Failed(_)), "{failed:?} is tried again, not given up: {:?}", s.state());
            assert!(wake(&did).is_some(), "{failed:?}: a wait, then SSH again: {did:?}");
        }
    }

    /// Acceptance (2): the machine stays away: SSH is tried at the longest
    /// wait for about two minutes after the desk ended, whether `ssh`
    /// fails at once or on its time-out, then the person reads the last
    /// attempt's reason.
    #[test]
    fn t65c_retries_give_up_after_about_two_minutes_with_the_last_reason() {
        for takes in [SSH_TAKES, SSH_TIMES_OUT] {
            let end = Instant::now() + LONG;
            let (mut s, at) = ended(end);
            let (waits, gave_up, last) = retry(&mut s, at, takes, end + 2 * NOT_AFTER, timed_out);
            let Some((gave_up, tries)) = gave_up else { panic!("SSH taking {takes:?}: the Mac gives up at last, still {:?} {:?} after the desk ended", s.state(), last - end) };
            let after = gave_up - end;
            assert!(after >= NOT_BEFORE, "SSH taking {takes:?}: not given up before about two minutes: {after:?}");
            assert!(after <= NOT_AFTER, "SSH taking {takes:?}: given up about two minutes after: {after:?}");
            assert!(waits.iter().all(|w| *w <= LAST_RETRY), "{waits:?}");
            assert_eq!(waits.last(), Some(&LAST_RETRY), "at the longest wait: {waits:?}");
            let State::Failed(why) = s.state().clone() else { unreachable!() };
            let last_reason = format!("port {}", 2200 + tries);
            assert!(why.contains(&last_reason), "SSH taking {takes:?}: the last attempt's reason ({last_reason}) in {why:?}");
            assert!(why.contains("timed out"), "{why:?}");
            assert_eq!(s.on(Event::Due, gave_up + LAST_RETRY), [], "nothing starts by itself");
            assert_eq!(s.on(Event::Connect, gave_up + LAST_RETRY), [Do::RunSsh], "«Повторить» starts over");
        }
    }

    /// Guard (2): the two minutes are of one stretch away: a desk that came
    /// up and lived between them gives the next retries their time anew.
    #[test]
    fn t65c_a_desk_that_came_up_gives_the_retries_their_time_anew() {
        let end = Instant::now() + LONG;
        let (mut s, at) = ended(end);
        let (_, gave_up, at) = retry(&mut s, at, SSH_TAKES, end + Duration::from_secs(80), timed_out);
        assert_eq!(gave_up, None, "the harness: 80 s of retries is not two minutes");
        assert!(s.on(Event::Due, at).contains(&Do::RunSsh), "the harness: SSH again");
        let up = at + SSH_TAKES;
        new_desk(&mut s, up, 2);
        let end = up + LONG;
        let (did, at) = the_desk_ends(&mut s, end);
        assert!(did.contains(&Do::RunSsh), "the harness: the second desk ends, SSH: {did:?}");
        let (_, gave_up, _) = retry(&mut s, at, SSH_TAKES, end + Duration::from_secs(80), timed_out);
        assert_eq!(gave_up, None, "80 s away after a desk that lived: not given up yet ({:?})", s.state());
    }

    /// Guard: the person's own «Подключиться» says an SSH failure at once,
    /// as before: nobody waits on a machine they just typed in.
    #[test]
    fn t65c_the_persons_start_says_a_passing_failure_at_once() {
        let mut s = Session::new();
        let now = Instant::now();
        assert_eq!(s.on(Event::Connect, now), [Do::RunSsh]);
        assert_eq!(s.on(Event::Ssh(Err(timed_out(1))), now + SSH_TAKES), []);
        assert_eq!(s.state(), &State::Failed(timed_out(1).to_string()));
    }
}

/// T65e: behind an ended desk, a refusal among `ssh`'s words is said at
/// once, whatever passing words come with it; the retry is not printed.
#[cfg(test)]
mod t65e {
    use super::t65b::{live, the_desk_ends, LONG, SSH_TAKES};
    use super::*;
    use crate::bootstrap::Ran;

    /// The desk ended and its SSH runs.
    fn ended() -> (Session, Instant) {
        let end = Instant::now() + LONG;
        let mut s = live(end - LONG);
        let (did, at) = the_desk_ends(&mut s, end);
        assert!(did.contains(&Do::RunSsh), "the harness: the ended desk goes to SSH: {did:?}, now {:?}", s.state());
        (s, at)
    }

    /// What `ssh` printing `stderr` and giving up (255) comes to, as the app reads it.
    fn ssh_said(stderr: &str) -> Failed {
        crate::bootstrap::read("db", &Ran { code: Some(255), stdout: String::new(), stderr: stderr.into() }).expect_err("ssh gave up")
    }

    fn said_at_once(failed: Failed, words: &str) {
        let (mut s, at) = ended();
        let did = s.on(Event::Ssh(Err(failed.clone())), at + SSH_TAKES);
        assert!(did.iter().all(|d| !matches!(d, Do::WakeAt(_) | Do::RunSsh)), "{failed:?}: no wait to try again: {did:?}");
        let State::Failed(why) = s.state() else { panic!("{failed:?} is said at once, now {:?}", s.state()) };
        assert!(why.contains(words), "with the refusal's words ({words}): {why:?}");
    }

    /// Acceptance: no key, then «Connection closed»: the refusal outweighs it.
    #[test]
    fn t65e_a_refused_key_with_connection_closed_is_said_at_once() {
        said_at_once(ssh_said("user@db: Permission denied (publickey).\nConnection closed by 192.0.2.36 port 22\n"), "Permission denied");
    }

    /// Acceptance: Tailscale SSH's policy, then «Connection closed».
    #[test]
    fn t65e_a_tailnet_refusal_with_connection_closed_is_said_at_once() {
        let failed = ssh_said("tailnet policy does not permit you to SSH to this node\nConnection closed by 100.101.102.103 port 22\n");
        said_at_once(failed, "does not permit");
    }

    /// Acceptance: a reason that has both words in it is a refusal too.
    #[test]
    fn t65e_refusal_words_outweigh_passing_ones_in_one_reason() {
        let failed = Failed::Ssh { host: "db".into(), detail: "user@db: Permission denied (publickey).\nConnection closed by 192.0.2.36 port 22".into() };
        said_at_once(failed, "Permission denied");
    }

    /// Guard: a server too busy to talk (MaxStartups, booting) closes the
    /// connection: that passes by itself and is tried again.
    #[test]
    fn t65e_a_busy_server_closing_the_connection_is_tried_again() {
        let failed = ssh_said("kex_exchange_identification: read: Connection reset by peer\nConnection closed by 192.0.2.36 port 22\n");
        let (mut s, at) = ended();
        let did = s.on(Event::Ssh(Err(failed.clone())), at + SSH_TAKES);
        assert!(!matches!(s.state(), State::Failed(_)), "{failed:?} is tried again: {:?}", s.state());
        assert!(did.iter().any(|d| matches!(d, Do::WakeAt(_))), "a wait, then SSH again: {did:?}");
    }

    /// Acceptance: the word on retrying goes to the app's journal
    /// (tracing), not to stderr, which is nowhere when the app is opened
    /// from Finder. (That it reaches the journal: nova-remote-app's journal tests.)
    #[test]
    fn t65e_the_retry_is_not_printed_to_stderr() {
        let source = include_str!("session.rs");
        let code = source.split("#[cfg(test)]").next().unwrap_or(source);
        for print in [concat!("eprint", "ln!"), concat!("eprint", "!(")] {
            assert!(!code.contains(print), "the session writes through tracing, not {print}");
        }
    }
}

/// `nova-remoted` died without a word (OOM, a crash, a hard reboot): the
/// port finds nobody, and SSH, asked after a while, starts the service
/// again; a link down for a moment is not asked about.
#[cfg(test)]
mod dead_service {
    use super::t65b::{attach, live, welcome};
    use super::*;

    /// Drops the link at `start` and answers every wait and connect with
    /// the port finding nobody, until SSH runs: when it ran.
    fn knock_until_ssh(s: &mut Session, start: Instant, give_up: Duration) -> Option<Instant> {
        let mut did = s.on(Event::Dropped("timed out".into()), start);
        let mut now = start;
        while now < start + give_up {
            if did.contains(&Do::RunSsh) {
                return Some(now);
            }
            let due = did.iter().find_map(|d| match d { Do::WakeAt(due) => Some(*due), _ => None });
            let Some(due) = due else { panic!("asked for nothing more: {did:?}, {:?}", s.state()) };
            now = due;
            did = s.on(Event::Due, now);
            if did.iter().any(|d| matches!(d, Do::Connect { .. })) {
                did = s.on(Event::Dropped("timed out".into()), now);
            }
        }
        None
    }

    #[test]
    fn a_dead_service_is_asked_after_over_ssh_and_its_session_comes_back() {
        let start = Instant::now();
        let mut s = live(start);
        let ran = knock_until_ssh(&mut s, start, Duration::from_secs(3600)).expect("an hour of the same port: SSH never asked");
        assert!(ran - start <= SSH_PROBE_AFTER + LAST_RETRY, "asked {:?} after the drop", ran - start);
        assert!(matches!(s.state(), State::Lost { .. }), "the dimmed desk stays while SSH asks: {:?}", s.state());
        assert!(s.on(Event::Due, ran + LAST_RETRY).is_empty(), "no knock while the ask is under way");
        // `nova-remote attach` started the service again: the ticket asks for the session.
        let go = s.on(Event::Ssh(Ok(attach("t2"))), ran);
        assert_eq!(go, [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Ticket("tk1".into()) }]);
        assert!(s.on(welcome("tk2"), ran).is_empty());
        assert_eq!(s.state(), &State::Live { session: "s".into() });
    }

    #[test]
    fn a_service_started_anew_refuses_the_ticket_and_ssh_brings_a_desk() {
        let start = Instant::now();
        let mut s = live(start);
        let ran = knock_until_ssh(&mut s, start, Duration::from_secs(3600)).unwrap();
        s.on(Event::Ssh(Ok(attach("t2"))), ran);
        assert_eq!(s.on(Event::Answered(Answer::Refused(Refusal::Auth)), ran), [Do::RunSsh]);
        let go = s.on(Event::Ssh(Ok(attach("t3"))), ran);
        assert_eq!(go, [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Token("t3".into()) }]);
    }

    #[test]
    fn a_failed_ask_knocks_on_the_port_again_and_asks_again_later() {
        let start = Instant::now();
        let mut s = live(start);
        let first = knock_until_ssh(&mut s, start, Duration::from_secs(3600)).unwrap();
        // The machine has no key for us any more, say: not a reason to stop the retries.
        let refused = Failed::Ssh { host: "db".into(), detail: "Permission denied (publickey)".into() };
        let did = s.on(Event::Ssh(Err(refused)), first);
        assert!(matches!(s.state(), State::Lost { .. }), "still retrying: {:?}", s.state());
        let Some(Do::WakeAt(at)) = did.first().cloned() else { panic!("{did:?}") };
        let go = s.on(Event::Due, at);
        assert!(matches!(go.as_slice(), [Do::Connect { auth: Auth::Ticket(_), .. }]), "the port again: {go:?}");
        let again = knock_until_ssh(&mut s, at, Duration::from_secs(3600)).unwrap();
        assert!(again - first >= SSH_PROBE_AFTER, "asked again only {:?} later", again - first);
    }

    /// The ask hangs: ssh never ends (a link that died under it, a server
    /// whose `nova-remote attach` does not answer). The port is knocked on
    /// again once the ask had its time, and no second ask starts while the
    /// first runs; its late answer is where the next knock goes.
    #[test]
    fn an_ask_that_never_answers_does_not_stop_the_knocking() {
        let start = Instant::now();
        let mut s = live(start);
        let ran = knock_until_ssh(&mut s, start, Duration::from_secs(3600)).unwrap();
        // The app wakes the session when it asked to (`Live::due`); while
        // the ask runs nothing is asked for, and it looks every second.
        let (mut now, mut wake, mut knocks) = (ran, None, 0);
        while now < ran + Duration::from_secs(3600) {
            now = wake.take().unwrap_or(now + Duration::from_secs(1));
            let mut did = s.on(Event::Due, now);
            assert!(!did.contains(&Do::RunSsh), "a second ask while the first still runs: {did:?}");
            if did.iter().any(|d| matches!(d, Do::Connect { .. })) {
                assert!(now - ran >= SSH_PROBE_AFTER, "knocked {:?} into the ask", now - ran);
                knocks += 1;
                did = s.on(Event::Dropped("timed out".into()), now);
            }
            if let Some(w) = did.iter().find_map(|d| match d { Do::WakeAt(w) => Some(*w), _ => None }) {
                wake = Some(w);
            }
        }
        assert!(knocks > 100, "an hour of a hung ask: {knocks} knocks on the port");
        // It answers at last, with the service on another port.
        let go = s.on(Event::Due, now);
        assert!(matches!(go.as_slice(), [Do::Connect { .. }]), "the harness: a knock under way: {go:?}");
        let mut moved = attach("t2");
        moved.port = 60002;
        assert!(s.on(Event::Ssh(Ok(moved)), now).is_empty());
        s.on(Event::Dropped("timed out".into()), now);
        let mut next = None;
        while next.is_none() {
            now += Duration::from_secs(1);
            next = s.on(Event::Due, now).into_iter().find(|d| matches!(d, Do::Connect { .. } | Do::RunSsh));
        }
        assert!(matches!(next, Some(Do::Connect { port: 60002, .. })), "the next knock goes where the ask said: {next:?}");
    }

    #[test]
    fn a_short_drop_is_not_asked_about() {
        let start = Instant::now();
        let mut s = live(start);
        let did = s.on(Event::Dropped("timed out".into()), start);
        let Some(Do::WakeAt(at)) = did.first().cloned() else { panic!("{did:?}") };
        assert!(matches!(s.on(Event::Due, at).as_slice(), [Do::Connect { .. }]));
        assert!(s.on(welcome("tk2"), at).is_empty());
        // The next drop, well after: the wait for SSH starts anew.
        let later = at + Duration::from_secs(600);
        let ran = knock_until_ssh(&mut s, later, Duration::from_secs(3600)).unwrap();
        assert!(ran - later >= SSH_PROBE_AFTER, "SSH {:?} after the second drop", ran - later);
    }
}
