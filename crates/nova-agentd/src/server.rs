// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Unix socket: one reader and one writer thread per client, so a slow
//! client never holds up the agents or the other clients.
//!
//! The reader hands each request to the hub's actor and waits for its
//! reply; the writer drains the client's queue. A message with files has
//! them copied here first, into the session's folder ([`crate::files`]),
//! so the actor never waits for the disk. The queue is bounded
//! ([`QUEUE`] lines, and [`QUEUE_BYTES`] of lines that are not a replay): a
//! client that falls that far behind is cut off, and the window connects
//! again and asks for what it missed.

use crate::{actor::Msg, doors::Door, files};
use nova_agent::wire::{Message, Request, MAX_LINE};
use nova_child::read::Line;
use std::{
    io::{BufReader, Write},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender, SyncSender, TrySendError},
        Arc, Mutex,
    },
};

/// Lines waiting for a client, at most.
pub const QUEUE: usize = 4096;

/// Bytes of lines waiting for a client, besides the replays of journals it
/// attached to ([`Client::send_replay`]).
///
/// - Why: lines are up to 256 KB (a tool's output), so [`QUEUE`] lines
///   alone let a client that stopped reading hold a gigabyte of the
///   service's memory.
/// - What it cuts: a client this far behind on what happens now — not one
///   still reading a long replay, whose bytes are the journal already in
///   memory and finite. It is cut off and connects again for what it missed.
/// - Big work: the fastest stream (a build's output) is a few MB a second;
///   a window on a loaded machine that stalls for tens of seconds is still
///   within it.
/// - Who sees it: the window reconnects and replays, as after any cut.
pub const QUEUE_BYTES: u64 = 64 * 1024 * 1024;
/// A connected client: its id, the door it came by and the queue of lines
/// written to it.
#[derive(Clone)]
pub struct Client {
    pub phone: Option<crate::phone::authority::Permit>,
    /// Trusted per-request metadata, assigned only by the authenticated phone door.
    pub delivery: Option<nova_agent::follow::Delivery>,
    /// Phone subscribers receive full snapshots, local windows keep their delta contract.
    pub snapshots: bool,
    /// The phone's talk lease at the owner hears here that another client took the session's talk
    /// (`Request::Talk` replaced it): `Down::LeaseLost { Replaced }`. `None` for every other client.
    pub talk_taken: Option<std::sync::mpsc::Sender<u64>>,
    /// It reads `Message::NotSaid` pushed on the talk it holds: only the phone's talk lease at the owner. A window
    /// of an older build cannot read that line and would take it for the reply to its next request, so no other
    /// client is sent it.
    pub not_said: bool,
    pub id: u64,
    pub door: Door,
    /// The process that connected and its ancestors, nearest first, as the
    /// kernel says (`host::peer`): by the dispatcher's door the hub finds by
    /// it which dispatcher asks, by the user's whether an agent asks what
    /// only the user may. Empty when the kernel could not say, and in tests.
    pub chain: Arc<[u32]>,
    /// The process that connected, as the kernel said (`None` when it
    /// could not, and in tests): watchers hear which processes show a
    /// session ([`nova_agent::wire::Notice::seen_by`]).
    pub pid: Option<u32>,
    tx: SyncSender<String>,
    /// Shut down when the client cannot keep up; `None` in tests.
    socket: Option<Arc<UnixStream>>,
    /// How far behind it is, in bytes ([`QUEUE_BYTES`]).
    behind: Arc<Behind>,
}

/// Bytes queued for a client and written to it, counted from its start,
/// and where in that count its replays lie. Every line to a client is sent
/// from the hub's thread and written in order, so a replay is one run of
/// positions and what of it is not written yet is known exactly.
#[derive(Default)]
struct Behind {
    /// Bytes queued so far (the hub's thread).
    sent: AtomicU64,
    /// Bytes written so far (the writer thread; in tests nobody writes).
    written: AtomicU64,
    /// Runs of positions `[from, to)` that are replays, not written whole yet.
    replays: Mutex<Vec<(u64, u64)>>,
}

impl Behind {
    /// Queue `len` bytes: a replay's or not.
    fn sent(&self, len: u64, replay: bool) {
        let from = self.sent.fetch_add(len, Ordering::Relaxed);
        if replay {
            let mut runs = self.replays.lock().unwrap_or_else(|e| e.into_inner());
            match runs.last_mut() {
                Some(last) if last.1 == from => last.1 = from + len,
                _ => runs.push((from, from + len)),
            }
        }
    }

    /// [`Behind::live`] when all queued is more than `room`; else all queued
    /// (at most `room`), without looking at the replays.
    fn live_past(&self, room: u64) -> u64 {
        let queued = self.sent.load(Ordering::Relaxed).saturating_sub(self.written.load(Ordering::Relaxed));
        if queued <= room {
            return queued;
        }
        self.live()
    }

    /// Bytes queued and not written that are not a replay's.
    fn live(&self) -> u64 {
        let written = self.written.load(Ordering::Relaxed);
        let queued = self.sent.load(Ordering::Relaxed).saturating_sub(written);
        let mut runs = self.replays.lock().unwrap_or_else(|e| e.into_inner());
        runs.retain(|r| r.1 > written);
        let replay: u64 = runs.iter().map(|r| r.1 - r.0.max(written)).sum();
        queued.saturating_sub(replay)
    }
}

/// Clients' ids, unique over all the doors.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl Client {
    pub fn new(id: u64, tx: SyncSender<String>, socket: Option<Arc<UnixStream>>) -> Client {
        Client { phone: None, delivery: None, snapshots: false, talk_taken: None, not_said: false, id, door: Door::Full, chain: Arc::new([]),
            pid: None, tx, socket, behind: Arc::default() }
    }

    /// The same client, come by `door`.
    pub fn behind(self, door: Door) -> Client {
        Client { door, ..self }
    }

    /// The same client, its process `pid`.
    pub fn with_pid(self, pid: Option<u32>) -> Client {
        Client { pid, ..self }
    }

    /// The same client, its process and ancestors `chain`.
    pub fn with_chain(self, chain: Vec<u32>) -> Client {
        Client { chain: chain.into(), ..self }
    }

    /// A phone subscriber drained a queued batch; release its backpressure bytes.
    pub fn consumed(&self, line: &str) {
        self.behind.written.fetch_add(line.len() as u64 + 1, Ordering::Relaxed);
    }

    /// Queue a line (or several, joined by newlines, which count as one).
    /// False when the client is gone, or so far behind that its queue is
    /// full ([`QUEUE`], [`QUEUE_BYTES`]); then it is cut off. One line
    /// longer than the bound goes when nothing else waits.
    pub fn send(&self, line: String) -> bool {
        let live = self.behind.live_past(QUEUE_BYTES.saturating_sub(line.len() as u64));
        if live > 0 && live + line.len() as u64 > QUEUE_BYTES {
            tracing::warn!(client = self.id, bytes = live, "the client does not keep up; cut off");
            return self.cut_off();
        }
        self.queue(line, false)
    }

    /// Queue a piece of a journal's replay ([`crate::hub`]'s attach): its
    /// bytes do not count against [`QUEUE_BYTES`], only its lines against
    /// [`QUEUE`].
    pub fn send_replay(&self, line: String) -> bool {
        self.queue(line, true)
    }

    fn queue(&self, line: String, replay: bool) -> bool {
        let len = line.len() as u64 + 1;
        match self.tx.try_send(line) {
            Ok(()) => {
                self.behind.sent(len, replay);
                true
            }
            Err(TrySendError::Full(_)) => {
                tracing::warn!(client = self.id, "the client does not keep up; cut off");
                self.cut_off()
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// Shut its socket: the window connects again. False, for the caller.
    fn cut_off(&self) -> bool {
        if let Some(socket) = &self.socket {
            let _ = socket.shutdown(Shutdown::Both);
        }
        false
    }
}

/// Serve the clients coming by `door`; `state`: the service's folder,
/// where each session's attached files go (`<state>/<id>/files/`).
pub fn serve(listener: UnixListener, door: Door, hub: Sender<Msg>, state: PathBuf) {
    let state: Arc<Path> = state.into();
    nova_child::accept::serve_logged("a client", listener.incoming(), |stream| {
        let (hub, state) = (hub.clone(), state.clone());
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        if let Err(err) = std::thread::Builder::new().name(format!("nova-agentd-client-{id}")).spawn(move || client(id, door, stream, &hub, &state)) {
            tracing::warn!(%err, "cannot serve a client");
        }
    });
}

fn client(id: u64, door: Door, stream: UnixStream, hub: &Sender<Msg>, state: &Path) {
    let (Ok(mut out), Ok(socket)) = (stream.try_clone(), stream.try_clone()) else { return };
    let (tx, rx) = mpsc::sync_channel::<String>(QUEUE);
    let behind = Arc::new(Behind::default());
    let written = behind.clone();
    let writer = std::thread::Builder::new().name(format!("nova-agentd-write-{id}")).spawn(move || {
        for mut line in rx {
            line.push('\n');
            if out.write_all(line.as_bytes()).is_err() {
                let _ = out.shutdown(Shutdown::Both);
                return;
            }
            written.written.fetch_add(line.len() as u64, Ordering::Relaxed);
        }
    });
    if writer.is_err() {
        return;
    }
    // Which dispatcher's or task's tools connect: read once, while the
    // caller still runs; a caller the kernel cannot name is nobody's.
    let peer = crate::host::peer::of(&stream).ok();
    // The user's door too: what only the user may ask (a dispatcher's autopilot)
    // is refused to a caller that descends from an agent.
    let chain = peer.as_ref().map(|p| p.chain()).unwrap_or_default();
    let pid = peer.map(|p| p.pid);
    let me = Client { behind, ..Client::new(id, tx, Some(Arc::new(socket))) }.behind(door).with_chain(chain).with_pid(pid);
    for line in nova_child::read::lines(BufReader::new(stream), MAX_LINE) {
        let line = match line {
            Line::Text(line) => line,
            Line::TooLong(len) => {
                let message = crate::words::chat::request_too_long(MAX_LINE >> 20, len >> 20);
                if !me.send(serde_json::to_string(&Message::Error { message }).unwrap_or_default()) {
                    break;
                }
                continue;
            }
        };
        let reply = match serde_json::from_str::<Request>(&line) {
            // Files are copied for the user's clients only; the hub refuses
            // them on the dispatcher's door before anything is read.
            Ok(Request::Say { id, text, attachments, follow, aside, reaction, .. }) if !attachments.is_empty() && door == Door::Full => {
                match say_with(hub, state, id, text, &attachments, follow, (aside, reaction)) {
                    Some(reply) => reply,
                    None => break,
                }
            }
            // Phone access may ask the person about the owner's keys: waited for here, on the user's own door only
            // (the hub refuses it on the others).
            // Whose lease a process works under: its ancestors read here, off the actor, never taken from the wire.
            Ok(Request::UserDesk { act: nova_agent::user_desk::Act::Lease { pid, .. } }) => {
                let act = nova_agent::user_desk::Act::Lease { pid, chain: crate::host::peer::chain_of(pid) };
                match ask(hub, |reply| Msg::Request { client: me.clone(), req: Request::UserDesk { act }, reply }) {
                    Some(reply) => reply,
                    None => break,
                }
            }
            Ok(Request::PhoneAccess) if door == Door::Full => Message::PhoneAccess { access: crate::phone::access(hub, state) },
            Ok(req) => match ask(hub, |reply| Msg::Request { client: me.clone(), req, reply }) {
                Some(reply) => reply,
                None => break,
            },
            Err(err) => Message::Error { message: format!("bad request: {err}") },
        };
        if !me.send(serde_json::to_string(&reply).unwrap_or_default()) {
            break;
        }
    }
    let _ = hub.send(Msg::Gone(id));
}

/// Hand a message to the actor and wait for its reply; `None` when the
/// actor is gone.
fn ask(hub: &Sender<Msg>, msg: impl FnOnce(Sender<Message>) -> Msg) -> Option<Message> {
    let (reply, answer) = mpsc::channel();
    hub.send(msg(reply)).ok()?;
    Some(answer.recv().unwrap_or_else(|_| Message::Error { message: "nova-agentd is stopping".into() }))
}

/// A message with files: copied into session `id`'s folder here, then the
/// message goes to the actor with the copies. A refused message leaves no
/// copies behind, and no folder this made for them: the actor is the one
/// who knows whether session `id` is, and a folder left for one that is not
/// (erased in another window) would count as a session at the next start
/// (`Store::last_id`).
fn say_with(
    hub: &Sender<Msg>,
    state: &Path,
    id: u64,
    text: String,
    attachments: &[String],
    follow: nova_agent::follow::Follow,
    carried: (Option<nova_agent::aside::Carried>, Option<nova_agent::reaction::Reaction>),
) -> Option<Message> {
    let session = state.join(id.to_string());
    let was = session.exists();
    let reply = say_stored(hub, &session.join("files"), id, text, attachments, follow, carried);
    if !was && !matches!(reply, Some(Message::Ok)) {
        // Only what is empty goes: `remove_dir` takes nothing with something in it.
        let _ = std::fs::remove_dir(session.join("files"));
        let _ = std::fs::remove_dir(&session);
    }
    reply
}

/// [`say_with`], the copies in `dir`.
fn say_stored(
    hub: &Sender<Msg>,
    dir: &Path,
    id: u64,
    text: String,
    attachments: &[String],
    follow: nova_agent::follow::Follow,
    (aside, reaction): (Option<nova_agent::aside::Carried>, Option<nova_agent::reaction::Reaction>),
) -> Option<Message> {
    let mut stored = match files::store(dir, attachments) {
        Ok(stored) => stored,
        Err(message) => return Some(Message::Error { message }),
    };
    // A chat on another computer reads them there.
    let (tell, folder) = mpsc::channel();
    hub.send(Msg::Folder { id, reply: tell }).ok()?;
    let cwd = folder.recv().ok().flatten().unwrap_or_default();
    if let Some(r) = nova_agent::remote::of(&cwd) {
        if let Err(message) = files::send_to(r, id, &mut stored) {
            files::remove(&stored);
            return Some(Message::Error { message });
        }
    }
    let reply = ask(hub, |reply| Msg::Say { id, text, files: stored.clone(), follow, aside, reaction, reply });
    if !matches!(reply, Some(Message::Ok)) {
        files::remove(&stored);
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_with_files_reaches_the_actor_with_the_copies() {
        let state = std::env::temp_dir().join(format!("nova-agentd-server-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        std::fs::create_dir_all(&state).unwrap();
        let src = state.join("shot.png");
        std::fs::write(&src, b"\x89PNG\r\n\x1a\n....").unwrap();
        let (hub, inbox) = mpsc::channel();
        let actor = std::thread::spawn(move || {
            let mut answers = vec![Message::Ok, Message::Error { message: "no session 9".into() }].into_iter();
            for msg in inbox {
                if let Msg::Say { id, text, files, reply, .. } = msg {
                    let picture = files[0].picture.as_ref().map(|p| p.media_type);
                    assert_eq!((id, text.as_str(), picture), (7, "что тут?", Some("image/png")));
                    let _ = reply.send(answers.next().unwrap());
                }
            }
        });
        let attached = [src.to_string_lossy().into_owned()];
        assert_eq!(say_with(&hub, &state, 7, "что тут?".into(), &attached, Default::default(), (None, None)), Some(Message::Ok));
        assert!(state.join("7/files/shot.png").is_file(), "copied into the session's folder");
        assert!(matches!(say_with(&hub, &state, 7, "что тут?".into(), &attached, Default::default(), (None, None)), Some(Message::Error { .. })));
        assert!(!state.join("7/files/shot-2.png").exists(), "a refused message leaves no copy");
        let refused = say_with(&hub, &state, 7, "x".into(), &[state.to_string_lossy().into_owned()], Default::default(), (None, None));
        assert!(matches!(refused, Some(Message::Error { message }) if message.contains("папка")), "a folder never reaches the actor");
        drop(hub);
        actor.join().unwrap();
        let _ = std::fs::remove_dir_all(state);
    }

    #[test]
    fn a_refused_message_with_files_leaves_no_folder_of_a_session_that_is_not() {
        let state = crate::journal::tests::scratch();
        std::fs::create_dir_all(state.join("7/files")).unwrap();
        let src = state.join("note.txt");
        std::fs::write(&src, b"hello").unwrap();
        let (hub, inbox) = mpsc::channel();
        let actor = std::thread::spawn(move || {
            for msg in inbox {
                match msg {
                    Msg::Folder { reply, .. } => drop(reply.send(None)),
                    Msg::Say { id, reply, .. } => drop(reply.send(Message::Error { message: format!("no session {id}") })),
                    _ => {}
                }
            }
        });
        let attached = [src.to_string_lossy().into_owned()];
        // Session 4242 was erased in another window; session 7 is, and refuses for a reason of its own.
        for id in [4242, 7] {
            let refused = say_with(&hub, &state, id, "x".into(), &attached, Default::default(), (None, None));
            assert!(matches!(refused, Some(Message::Error { .. })), "{refused:?}");
        }
        drop(hub);
        actor.join().unwrap();
        assert!(!state.join("4242").exists(), "no folder comes back for a session that is gone");
        assert!(state.join("7/files").is_dir(), "a session's own folder stays");
        assert_eq!(crate::journal::Store::new_for_test(state.clone()).last_id(), 7, "the next session's number is not moved by it");
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn the_dispatchers_door_answers_its_tasks_never_itself() {
        use crate::hub::world::{approval, World};
        use nova_agent::{client::Client as Agentd, wire::Role, Autonomy, Decision, Event, Provider};
        let dir = crate::journal::tests::scratch();
        nova_agent::wire::private_dir(&dir).unwrap();
        let (w, inbox) = World::detached(dir.join("state"));
        let (fakes, hub) = (w.fakes.clone(), w.inbox.clone());
        let (started, starts) = mpsc::channel();
        fakes.lock().unwrap().starts = Some(started);
        std::thread::spawn(move || crate::actor::run(w.hub, inbox));
        let doors = crate::doors::Doors::around(&dir.join("agent.sock"));
        for (socket, door) in [(&doors.full, Door::Full), (&doors.dispatch, Door::Dispatcher)] {
            let (listener, hub, state) = (crate::doors::Doors::bind(socket).unwrap(), hub.clone(), dir.join("state"));
            std::thread::spawn(move || serve(listener, door, hub, state));
        }
        let created = |m: Message| match m {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        };
        let (mut user, entries) = Agentd::connect(&doors.full, None).unwrap();
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let chat = created(user.request(&Request::Create { provider: Provider::CLAUDE, cwd: cwd.clone(), model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: None }).unwrap());
        // The user turned its tasks down to asking (by default they ask nothing).
        let d = created(user.request(&Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Ask), project: None }).unwrap());
        user.request(&Request::Attach { id: d, after: 0 }).unwrap();
        user.request(&Request::say(d, "поставь задачу")).unwrap();
        assert_eq!(starts.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), 1,
            "the dispatcher's fake CLI is ready before its task is created");

        // The dispatcher's tools, by its door.
        let (mut tools, _) = Agentd::connect(&doors.dispatch, None).unwrap();
        let task = |autonomy| Request::Create { provider: Provider::CLAUDE, cwd: cwd.clone(), model: None, autonomy, profile: None, role: Role::Chat, parent: Some(d) };
        assert!(tools.request(&task(Autonomy::Auto)).is_err(), "freer than the user chose");
        let t = created(tools.request(&task(Autonomy::Ask)).unwrap());
        tools.request(&Request::say(t, "прогони тесты")).unwrap();
        user.request(&Request::Attach { id: t, after: 0 }).unwrap();
        // Say acknowledges queueing, not CLI startup. Wait on fake startup
        // events; no scheduling assumption about the executor or socket.
        assert_eq!(starts.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), 2);
        let voices = fakes.lock().unwrap().voices.clone();
        voices[0].send(approval("d1")).unwrap();
        voices[1].send(approval("t1")).unwrap();
        let mut asked = Vec::new();
        while asked.len() < 2 {
            let (id, entry) = entries.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            if let nova_agent::wire::Item::Agent { event: Event::Approval(a) } = entry.item {
                asked.push((id, a.id));
            }
        }

        let answer = |id, approval: &str| Request::Answer { id, approval: approval.into(), decision: Decision::Allow };
        let own = tools.request(&answer(d, "d1")).unwrap_err().to_string();
        assert!(own.contains(crate::hub::REFUSED), "{own}");
        // Off autopilot, a task's card is the user's alone, whatever they told the dispatcher (#1782, `hub/autopilot/users_answer`).
        user.request(&Request::say(d, "разреши ей тесты")).unwrap();
        assert!(tools.request(&answer(t, "t1")).is_err(), "a word to the dispatcher is no answer to the card");
        assert_eq!(user.request(&answer(t, "t1")).unwrap(), Message::Ok, "the user's door answers it");
        assert_eq!(fakes.lock().unwrap().answers, [("t1".to_string(), Decision::Allow)]);
        for refused in [Request::Configure { id: t, model: None, autonomy: Some(Autonomy::Auto) }, Request::say(chat, "x"), Request::Close { id: d }, Request::Attach { id: t, after: 0 }] {
            assert!(tools.request(&refused).is_err(), "{refused:?}");
        }
        // Phone access opens the computer to a phone: asked at the user's own door, never by an agent's tools.
        let refusal = tools.request(&Request::PhoneAccess).unwrap_err().to_string();
        assert!(refusal.contains("phone access is the user's own"), "{refusal}");
        let Message::Sessions { sessions, .. } = tools.request(&Request::List).unwrap() else { panic!() };
        let mut seen: Vec<u64> = sessions.iter().map(|s| s.id).collect();
        seen.sort();
        let mut want = [d, t, chat];
        want.sort();
        assert_eq!(seen, want, "the user's chat is seen (only seen: telling it is refused above)");
        assert_eq!(user.request(&answer(d, "d1")).unwrap(), Message::Ok, "the user's door answers it");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_client_that_does_not_read_is_cut_off() {
        let (a, b) = UnixStream::pair().unwrap();
        let (tx, _rx) = mpsc::sync_channel(2);
        let client = Client::new(1, tx, Some(Arc::new(a)));
        assert!(client.send("1".into()) && client.send("2\n3".into()));
        assert!(!client.send("4".into()), "the queue is full");
        let mut buf = [0u8; 1];
        assert_eq!(std::io::Read::read(&mut &b, &mut buf).unwrap(), 0, "its socket is shut down");
    }

    #[test]
    fn a_client_behind_by_bytes_is_cut_off_but_not_for_a_long_replay() {
        let (a, b) = UnixStream::pair().unwrap();
        let (tx, _rx) = mpsc::sync_channel(QUEUE);
        let client = Client::new(1, tx, Some(Arc::new(a)));
        // As the hub replays a journal: pieces of 256 KB.
        let piece = || "x".repeat(256 * 1024);
        for _ in 0..(2 * QUEUE_BYTES as usize / (256 * 1024)) {
            assert!(client.send_replay(piece()), "a replay twice the bound goes");
        }
        assert!(client.send("y".repeat(QUEUE_BYTES as usize + 1)), "one line past the bound goes when nothing else waits");
        // The writer took the replay and that line.
        client.behind.written.store(client.behind.sent.load(Ordering::Relaxed), Ordering::Relaxed);
        let mb = || "z".repeat(1 << 20);
        for _ in 0..(QUEUE_BYTES >> 20) - 1 {
            assert!(client.send(mb()));
        }
        assert!(!client.send(mb()), "a client this far behind on live lines is cut off");
        let mut buf = [0u8; 1];
        assert_eq!(std::io::Read::read(&mut &b, &mut buf).unwrap(), 0, "its socket is shut down");
    }

    #[test]
    fn replays_not_written_are_known_exactly() {
        let behind = Behind::default();
        behind.sent(10, false);
        behind.sent(100, true);
        behind.sent(100, true);
        behind.sent(5, false);
        assert_eq!(behind.live(), 15);
        behind.written.store(150, Ordering::Relaxed);
        assert_eq!(behind.live(), 5, "half the replay written: what is left of it is not live");
        behind.written.store(215, Ordering::Relaxed);
        assert_eq!(behind.live(), 0);
        assert!(behind.replays.lock().unwrap().is_empty(), "written replays are forgotten");
    }
}
