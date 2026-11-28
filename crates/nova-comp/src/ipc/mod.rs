// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control socket: `nova-ctl`, scripts and System Brain's agents list
//! and manage windows through it ([`nova_ipc`] is the protocol).
//!
//! It never holds up a frame. The listener and every client are
//! non-blocking sources of the event loop; what a client sends is read as
//! it comes, replies and events wait in a capped buffer until the client
//! takes them. A client that sends an endless line, floods, or stops
//! reading while its buffer fills up is dropped.
//!
//! A request is answered by the handler of its subsystem ([`handlers`]),
//! found in a registry built at the start; this module only reads, refuses
//! what the lock or an agent's limits forbid, and keeps replies in order.
//! Window changes become [`nova_core::Command`]s on the effect path input
//! takes ([`NovaState::exec`]), so the shell redraws exactly as it does
//! for a click. A reply that comes later (a screenshot's PNG, a folder
//! looked at) comes with [`NovaState::ipc_reply`], and the client's later
//! requests wait for it. Events reach clients through
//! [`NovaState::ipc_push`].
//!
//! Sandboxed agents have a socket of their own in their folder
//! (`crate::agent::folder`): the same protocol and handler, with what agents
//! may not do refused ([`agent`]).

mod accept;
mod agent;
mod blocking;
mod conn;
mod events;
mod handle;
mod lease;
pub(crate) mod handlers;
mod locked;
mod reply;
mod settings_watch;
mod shot;
mod tiling;
mod view;

use crate::state::NovaState;
pub(crate) use accept::Door;
use conn::{Conn, Fault};
pub use handlers::outputs::Plug;
use handle::View;
use handlers::{Answer, Asker, Registry};
use nova_core::WindowId;
use nova_ipc::{Message, Request};
use smithay::reexports::calloop::{channel::Sender, PostAction, Readiness, RegistrationToken};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

/// The user's home folder, which agents' paths are checked against.
fn home() -> std::path::PathBuf {
    std::env::var_os("HOME").map(Into::into).unwrap_or_default()
}

/// Clients at once: agents and scripts need a few, not hundreds.
const MAX_CLIENTS: usize = 64;
/// Of them through the agents' socket: agents never crowd out the user's programs.
const MAX_AGENT_CLIENTS: usize = 32;
/// Requests a client may send while a reply is still to come (a screenshot
/// being taken, a folder looked at).
const MAX_QUEUED: usize = 256;

/// A client has more requests waiting than it may: only while a reply is
/// still to come do they wait at all.
fn over_queued(waiting: bool, queued: usize) -> bool {
    waiting && queued > MAX_QUEUED
}

pub struct Ipc {
    listener: Option<RegistrationToken>,
    /// The agents' control socket (`crate::agent::folder`).
    agent_listener: Option<RegistrationToken>,
    clients: BTreeMap<u64, Client>,
    next_id: u64,
    /// What subscribers were last told.
    announced: events::Announced,
    /// Replies made off the main thread (screenshots), for client ids.
    replies: Option<Sender<(u64, Message)>>,
    /// The agents' service's answers about leases of the user's desktop ([`lease`]).
    leases: Option<Sender<lease::Leased>>,
    /// Who answers each request.
    handlers: Rc<Registry<NovaState>>,
    /// When clients watching Settings are checked next.
    settings_pace: settings_watch::Pacing,
}

impl Default for Ipc {
    fn default() -> Self {
        Self {
            listener: None,
            agent_listener: None,
            clients: BTreeMap::new(),
            next_id: 0,
            announced: Default::default(),
            replies: None,
            leases: None,
            handlers: Rc::new(handlers::registry()),
            settings_pace: Default::default(),
        }
    }
}

struct Client {
    conn: Conn,
    token: RegistrationToken,
    subscribed: bool,
    /// Requests read but not answered yet: they wait while a screenshot
    /// is being taken, so that replies keep their order.
    queue: VecDeque<Vec<u8>>,
    /// A reply that comes later is due before any other.
    waiting: bool,
    /// The socket it came through.
    door: Door,
    /// Its process, as the kernel said when it connected.
    pid: Option<u32>,
    /// The section of Settings it watches.
    settings: Option<settings_watch::Watch>,
    /// Its places to press, when it is one of NovaOS's own apps: the
    /// app id of its window, and the places in its body.
    hits: (String, Vec<nova_ipc::ShellHit>),
}

impl NovaState {
    /// Tell subscribers what changed since they last heard. Runs after
    /// every dispatch and costs nothing while nobody listens.
    pub fn ipc_events(&mut self) {
        if !self.ipc.clients.values().any(|c| c.subscribed) {
            return;
        }
        let events = self.ipc_changes();
        if events.is_empty() {
            return;
        }
        let lines: Vec<u8> = events.into_iter().flat_map(|event| nova_ipc::to_line(&Message::Event { event })).collect();
        let mut faulty = Vec::new();
        for (id, client) in self.ipc.clients.iter_mut().filter(|(_, c)| c.subscribed) {
            if let Err(fault) = client.conn.send(&lines) {
                faulty.push((*id, fault));
            }
        }
        for (id, fault) in faulty {
            tracing::info!(client = id, %fault, "control socket: dropping a client");
            if let Some(client) = self.ipc_drop_client(id) {
                self.loop_handle.remove(client.token);
            }
        }
    }

    fn serve_ipc(&mut self, id: u64, ready: Readiness) -> PostAction {
        match self.serve_ipc_client(id, ready) {
            Ok(true) => return PostAction::Continue,
            Ok(false) => tracing::debug!(client = id, "control socket: client done"),
            Err(fault) => tracing::info!(client = id, %fault, "control socket: dropping a client"),
        }
        self.ipc_drop_client(id);
        PostAction::Remove
    }

    /// Client `id` leaves the list, and what it held goes with it
    /// ([`Self::client_gone`]); the client, for its source to be removed.
    fn ipc_drop_client(&mut self, id: u64) -> Option<Client> {
        let client = self.ipc.clients.remove(&id);
        // A Settings app gone (closed, crashed, killed) leaves its section
        // as a change of section would: a key capture or a voice sample
        // being recorded must not outlive the window that started it.
        if let Some(section) = client.as_ref().and_then(|c| c.settings.as_ref()).map(settings_watch::Watch::section) {
            crate::settings_page::app_left(self, section);
        }
        self.client_gone(id);
        client
    }

    /// The client is gone: the share picker it opened closes, and what
    /// it started for itself stops.
    fn client_gone(&mut self, id: u64) {
        // What a section of Settings held for it lets go (Bluetooth's search).
        self.settings_pages();
        self.voice_client_gone(id);
        self.agent_client_gone(id);
        self.agent_ask_client_gone(id);
        self.record_client_gone(id);
        self.shot_forget(id);
    }

    /// Read what the client sent, answer it and send what waits; false
    /// once it is done with us.
    fn serve_ipc_client(&mut self, id: u64, ready: Readiness) -> Result<bool, Fault> {
        let Some(client) = self.ipc.clients.get_mut(&id) else { return Ok(false) };
        if ready.readable || ready.error {
            let lines = client.conn.read()?;
            client.queue.extend(lines);
            // The portal (its chooser) or an agent gave up: no one waits
            // for the answer any more, so the share picker or the gesture goes.
            let eof = client.conn.eof;
            if eof && (self.shot_waits_for(id) || self.agent_waits_for(id) || self.agent_ask_waits_for(id)) {
                if let Some(client) = self.ipc.clients.get_mut(&id) {
                    client.waiting = false;
                }
                self.client_gone(id);
            }
        }
        let more = self.ipc_answer(id)?;
        // Only what waits behind a reply still to come piles up: a script
        // piping many requests at once has them all answered above.
        if self.ipc.clients.get(&id).is_some_and(|c| over_queued(c.waiting, c.queue.len())) {
            return Err(Fault::Queued);
        }
        Ok(more)
    }

    /// Answer the client's requests in order until one waits for a
    /// screenshot, then send what waits; false once it is done with us.
    fn ipc_answer(&mut self, id: u64) -> Result<bool, Fault> {
        loop {
            let Some(client) = self.ipc.clients.get_mut(&id) else { return Ok(false) };
            if client.waiting {
                break;
            }
            let Some(line) = client.queue.pop_front() else { break };
            if let Some(reply) = self.ipc_request(id, &line) {
                let Some(client) = self.ipc.clients.get_mut(&id) else { return Ok(false) };
                client.conn.send(&reply)?;
            }
        }
        let Some(client) = self.ipc.clients.get_mut(&id) else { return Ok(false) };
        client.conn.flush()?;
        // A client that shut its side is done once it has its replies,
        // subscribed or not: a vanished subscriber must not linger.
        Ok(!(client.conn.eof && client.conn.pending() == 0 && client.queue.is_empty() && !client.waiting))
    }

    /// The reply to a request; `None` when it comes later, with
    /// [`Self::ipc_reply`].
    fn ipc_request(&mut self, id: u64, line: &[u8]) -> Option<Vec<u8>> {
        let asker = Asker { id, door: self.ipc_door(id) };
        let answer = match serde_json::from_slice::<Request>(line) {
            Err(err) => Answer::error(format!("bad request: {err}")),
            Ok(req) => match self.ipc_refusal(id, asker.door, &req) {
                Some(message) => Answer::error(message),
                // The user's own desktop: a dispatcher's lease first ([`lease`]), else the window.
                None if self.ipc_asks(asker.door, &req) && matches!(req, Request::UserDesk { .. }) => self.ipc_user_desk(asker, req),
                None if self.ipc_asks(asker.door, &req) => self.ipc_ask(asker, req),
                None => self.ipc_dispatch(asker, req),
            },
        };
        match answer {
            Answer::Now(msg) => Some(nova_ipc::to_line(&msg)),
            Answer::Later => None,
        }
    }

    /// Why `req` is refused before any handler sees it: the lock hides the
    /// desktop, or an agent may not ask it (the request, else a path in it).
    fn ipc_refusal(&self, id: u64, door: Door, req: &Request) -> Option<String> {
        if self.lock.hides_desktop() && !locked::allowed(req) && !(self.has_virtual_input() && locked::test_device(req)) {
            tracing::info!(client = id, ?req, "control socket: refused while locked");
            return Some(locked::REFUSED.into());
        }
        if door != Door::Agent {
            return None;
        }
        if let Some(why) = agent::refusal(req) {
            tracing::info!(client = id, ?req, why, "control socket: refused to an agent");
            return Some(format!("{}: {why}", agent::REFUSED));
        }
        let why = agent::path_refusal(req, &home())?;
        tracing::info!(client = id, ?req, why, "control socket: a path refused to an agent");
        Some(format!("{}: {why}", agent::REFUSED))
    }

    /// Whether the user is asked before `req` runs: an agent's request that
    /// is the user's call, and the user's own desktop for whoever asks
    /// ([`agent::asked_of_all`]) where a person sits at it.
    fn ipc_asks(&self, door: Door, req: &Request) -> bool {
        match agent::asked_of_all(req) {
            true => self.agent_ask.person(),
            false => door == Door::Agent && agent::asked(req).is_some(),
        }
    }

    /// An agent's request the user decides (`agent::asked`): it waits for
    /// the user's yes or no in a window of its own (`crate::agent::ask`),
    /// then runs as any other, or is refused saying the user declined.
    fn ipc_ask(&mut self, asker: Asker, req: Request) -> Answer {
        let why = agent::asked(&req).unwrap_or_default();
        let shortcuts = View::shortcuts(&*self);
        let shortcut = |name: &str, mac: bool| {
            let table = if mac { nova_ipc::ShortcutTable::Mac } else { nova_ipc::ShortcutTable::Pc };
            shortcuts.iter().find(|s| s.action == name && s.table == table).map(|s| (s.label.clone(), s.chords.clone()))
        };
        let Some(words) = crate::agent::ask::words(&req, shortcut) else { return Answer::error(format!("{}: {why}", agent::REFUSED)) };
        if let Err(err) = self.agent_ask_check(&req) {
            return Answer::error(err);
        }
        let pid = self.ipc.clients.get(&asker.id).and_then(|c| c.pid);
        let asked = self.agent_ask(asker.id, pid, &words, move |state, allowed| {
            if !allowed {
                tracing::info!(client = asker.id, ?req, "control socket: the user declined an agent's request");
                return state.ipc_reply(asker.id, Message::Error { message: format!("the user declined: {why}") });
            }
            if let Answer::Now(msg) = state.ipc_dispatch(asker, req) {
                state.ipc_reply(asker.id, msg);
            }
        });
        match asked {
            Ok(()) => {
                self.ipc_waiting(asker.id, true);
                Answer::Later
            }
            // Not a refusal: busy, or the window would not start; said as it is.
            Err(err) => Answer::error(err),
        }
    }

    /// Have `req` answered by its subsystem's handler. The client waits
    /// while it runs, so a reply that comes before it returns keeps its
    /// place; one answered now stops the wait.
    fn ipc_dispatch(&mut self, asker: Asker, req: Request) -> Answer {
        let registry = Rc::clone(&self.ipc.handlers);
        let Some(handler) = registry.find(&req) else {
            tracing::warn!(client = asker.id, ?req, "control socket: no handler");
            return Answer::error("no handler for this request");
        };
        tracing::debug!(client = asker.id, handler = handler.name(), ?req, "control request");
        self.ipc_waiting(asker.id, true);
        let answer = handler.handle(self, asker, req);
        if matches!(answer, Answer::Now(_)) {
            self.ipc_waiting(asker.id, false);
        }
        answer
    }

    fn ipc_waiting(&mut self, id: u64, waiting: bool) {
        if let Some(client) = self.ipc.clients.get_mut(&id) {
            client.waiting = waiting;
        }
    }

    /// The socket client `id` came through.
    fn ipc_door(&self, id: u64) -> Door {
        self.ipc.clients.get(&id).map_or(Door::Own, |c| c.door)
    }

    /// The reply a client waited for: send it, then answer what it sent
    /// in the meantime.
    pub(crate) fn ipc_reply(&mut self, id: u64, msg: Message) {
        let Some(client) = self.ipc.clients.get_mut(&id) else { return };
        client.waiting = false;
        let result = client.conn.send_large(&nova_ipc::to_line(&msg)).and_then(|()| self.ipc_answer(id));
        match result {
            Ok(true) => return,
            Ok(false) => tracing::debug!(client = id, "control socket: client done"),
            Err(fault) => tracing::info!(client = id, %fault, "control socket: dropping a client"),
        }
        if let Some(client) = self.ipc_drop_client(id) {
            self.loop_handle.remove(client.token);
        }
    }

    /// Client `id` hears of every change from now on. Earlier
    /// subscribers first hear what changed before, so the new one starts
    /// from the state as it is now.
    pub(crate) fn ipc_subscribe(&mut self, id: u64) {
        if self.ipc.clients.values().any(|c| c.subscribed) {
            self.ipc_events();
        } else {
            self.ipc.announced = Default::default();
            self.ipc_changes();
        }
        if let Some(client) = self.ipc.clients.get_mut(&id) {
            client.subscribed = true;
        }
    }

    /// Push `event` to the subscribed clients (`subscribers`) and to client
    /// `also`, subscribed or not; a client that cannot take it is dropped.
    pub(crate) fn ipc_push(&mut self, event: nova_ipc::Event, subscribers: bool, also: Option<u64>) {
        let line = nova_ipc::to_line(&Message::Event { event });
        let mut faulty = Vec::new();
        for (id, client) in self.ipc.clients.iter_mut().filter(|(id, c)| (subscribers && c.subscribed) || also == Some(**id)) {
            if let Err(fault) = client.conn.send(&line) {
                faulty.push((*id, fault));
            }
        }
        for (id, fault) in faulty {
            tracing::info!(client = id, %fault, "control socket: dropping a client");
            if let Some(client) = self.ipc_drop_client(id) {
                self.loop_handle.remove(client.token);
            }
        }
    }

    /// Events from what subscribers were told to the state as it is.
    fn ipc_changes(&mut self) -> Vec<nova_ipc::Event> {
        let mut announced = std::mem::take(&mut self.ipc.announced);
        let d = self.wm.desktop();
        let mut seen = Vec::new();
        for id in d.all_windows() {
            let Some(w) = d.window(id) else { continue };
            let ready = announced.knows(id.0) || self.ipc_ready(id);
            seen.push(events::Seen { id: id.0, title: &w.title, workspace: w.workspace + 1, ready });
        }
        let focus = d.focused().map(|id| id.0);
        let events = announced.update(&seen, focus, d.active_workspace() + 1, |id| handle::window_info(&*self, WindowId(id)));
        self.ipc.announced = announced;
        events
    }

    /// A Wayland window has committed its first state; X11 windows join once mapped.
    fn ipc_ready(&self, id: WindowId) -> bool {
        self.wm.window(id).is_some_and(|w| w.toplevel().map_or(w.is_x11(), crate::windows::wm::initial_configure_sent))
    }
}

/// The user's own desktop by a dispatcher's lease, before the window ([`lease`]).
impl NovaState {
    /// `Request::UserDesk` where a person sits: the service first, then the window.
    fn ipc_user_desk(&mut self, asker: Asker, req: Request) -> Answer {
        let Some(pid) = self.ipc.clients.get(&asker.id).and_then(|c| c.pid) else { return self.ipc_no_lease(asker, req) };
        let Some(tx) = self.ipc_lease_channel() else { return self.ipc_no_lease(asker, req) };
        let socket = nova_agent::wire::socket_path();
        let asked = req.clone();
        let sent = crate::fs::offload::run("nova-comp-lease", move || {
            let lease = lease::ask(&socket, pid, lease::now_ms());
            let _ = tx.send(lease::Leased { asker, req: asked, lease });
        });
        if let Err(err) = sent {
            tracing::warn!(%err, "user desk: cannot ask the agents' service about a lease; the user is asked");
            return self.ipc_no_lease(asker, req);
        }
        self.ipc_waiting(asker.id, true);
        Answer::Later
    }

    /// No lease: the window asks the user, as always; a check while lent is refused.
    fn ipc_no_lease(&mut self, asker: Asker, req: Request) -> Answer {
        match req {
            Request::UserDesk { lent: true, .. } => Answer::error(lease::NO_LEASE),
            req => self.ipc_ask(asker, req),
        }
    }

    /// The channel the service's answers come back on, made with the first question.
    fn ipc_lease_channel(&mut self) -> Option<smithay::reexports::calloop::channel::Sender<lease::Leased>> {
        if let Some(tx) = &self.ipc.leases {
            return Some(tx.clone());
        }
        let (tx, rx) = smithay::reexports::calloop::channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let smithay::reexports::calloop::channel::Event::Msg(leased) = event {
                state.ipc_leased(leased);
            }
        });
        match inserted {
            Ok(_) => {
                self.ipc.leases = Some(tx.clone());
                Some(tx)
            }
            Err(err) => {
                tracing::warn!(error = %err.error, "user desk: cannot hear the agents' service; the user is asked");
                None
            }
        }
    }

    /// The service answered: lent by the lease, else as without one.
    fn ipc_leased(&mut self, lease::Leased { asker, req, lease }: lease::Leased) {
        if !self.ipc.clients.contains_key(&asker.id) {
            return;
        }
        let answer = match lease {
            Some(lease) => {
                tracing::info!(client = asker.id, task = lease.task, dispatcher = lease.by, until = lease.until, why = lease.why,
                    "agents: the user's own desktop is lent to an agent by its dispatcher's lease");
                Answer::Now(Message::UserDeskLent { task: lease.task, until: lease.until, why: lease.why })
            }
            None => self.ipc_no_lease(asker, req),
        };
        if let Answer::Now(msg) = answer {
            self.ipc_reply(asker.id, msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_requests_behind_a_pending_reply_are_capped() {
        assert!(!over_queued(false, 1000), "a script piping many requests has them answered at once");
        assert!(!over_queued(true, MAX_QUEUED), "up to the cap while a screenshot is taken");
        assert!(over_queued(true, MAX_QUEUED + 1));
    }
}
