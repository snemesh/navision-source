// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent CLIs' own sessions for the windows ([`nova_agent::history`]):
//! read on a thread of the service's own while somebody follows them
//! ([`Request::History`]), and read again when the kernel says their
//! folders changed (`nova-watch`, inotify) — nothing polls, and with no
//! window open nothing runs. Continuing one is [`Request::Resume`].
//!
//! Sessions open here are left out: a Помощник chat's CLI keeps its
//! session in the same folders (the agents' CLI folder links to the
//! user's), and it is already in the sidebar. So are the runs of programs
//! (`claude -p`, the SDK, the Помощник's own): a closed chat is in the
//! archive, and a tool's one-off prompt (Разметка, a repeating task) is no
//! conversation of the user's — before, such runs made folders of nothing
//! but «История» (2026-11-02).
//!
//! [`Request::History`]: nova_agent::wire::Request::History
//! [`Request::Resume`]: nova_agent::wire::Request::Resume

use super::{no_session, Hub};
use crate::{actor::Msg, server::Client};
use nova_agent::{
    history::{History, Past, Watched},
    wire::Message,
};
use std::sync::mpsc::{self, Sender};

/// Who follows the history, and the thread that reads it.
#[derive(Default)]
pub struct Follow {
    /// Told every new list.
    watchers: Vec<Client>,
    /// Asked before the first list was read: answered with it.
    waiting: Vec<(Client, Sender<Message>)>,
    /// The latest list as read, all of it; `None` before the first.
    last: Option<Vec<Past>>,
    /// What was told last, so a list that changed nothing a window shows
    /// is not sent again ([`shown`]).
    told: Option<Vec<Past>>,
    reader: Option<Sender<Wake>>,
    /// How many reading threads were started: a list is taken only from
    /// the one running now, not from one stopped before it read.
    readers: u64,
}

/// What wakes the reading thread.
enum Wake {
    /// A watched folder changed: read again.
    Changed,
    /// Nobody follows any more.
    Stop,
}

impl Hub {
    /// Request::History: the list now, or once it is first read; and every
    /// new one after.
    pub(super) fn follow_history(&mut self, client: &Client, reply: Sender<Message>) -> Result<Option<Message>, String> {
        if self.history.reader.is_none() {
            let reader = self.history.readers + 1;
            self.history.reader = Some(start(self.inbox.clone(), reader)?);
            self.history.readers = reader;
        }
        let now = self.history.last.as_ref().map(|all| self.not_open(all));
        if !self.history.watchers.iter().any(|c| c.id == client.id) {
            self.history.watchers.push(client.clone());
        }
        match now {
            Some(sessions) => Ok(Some(Message::History { sessions })),
            None => {
                self.history.waiting.push((client.clone(), reply));
                Ok(None)
            }
        }
    }

    /// The client is gone: when it was the last to follow, reading stops.
    pub(super) fn unfollow_history(&mut self, client: u64) {
        let h = &mut self.history;
        h.watchers.retain(|c| c.id != client);
        h.waiting.retain(|(c, _)| c.id != client);
        if h.watchers.is_empty() {
            if let Some(reader) = h.reader.take() {
                let _ = reader.send(Wake::Stop);
            }
            // The next window reads it whole again: what it sees is now.
            (h.last, h.told) = (None, None);
        }
    }

    /// Reading thread `reader` read the sessions anew.
    pub fn on_history(&mut self, reader: u64, all: Vec<Past>) {
        if self.history.reader.is_none() || reader != self.history.readers {
            // Read before it stopped: nobody follows, or a newer thread reads.
            return;
        }
        let sessions = self.not_open(&all);
        for (_, reply) in self.history.waiting.drain(..) {
            let _ = reply.send(Message::History { sessions: sessions.clone() });
        }
        self.history.last = Some(all);
        self.tell_history();
    }

    /// Tell the followers the list, when it changed what they show (a
    /// session read anew, or one opened or closed here).
    pub(super) fn tell_history(&mut self) {
        let Some(all) = &self.history.last else { return };
        let sessions = self.not_open(all);
        let now = shown(&sessions);
        if self.history.told.as_ref() == Some(&now) {
            return;
        }
        self.history.told = Some(now);
        let line = serde_json::to_string(&Message::History { sessions }).unwrap_or_default();
        self.history.watchers.retain(|c| c.send(line.clone()));
    }

    /// `all` without the CLI sessions open here.
    fn not_open(&self, all: &[Past]) -> Vec<Past> {
        // A chat's sessions on its other CLIs are its own too ([`super::switch`]).
        let legs = self.sessions.values().flat_map(|s| s.info.legs.iter().map(|l| l.session.as_str()));
        let open: std::collections::HashSet<&str> = self.sessions.values().filter_map(|s| s.info.agent_session.as_deref()).chain(legs).collect();
        all.iter().filter(|p| !open.contains(p.id.as_str()) && by_a_person(p)).cloned().collect()
    }

    /// Request::Resume: session `id`, not started yet, continues the CLI's
    /// session `session` from its first message, and shows what was said
    /// there ([`super::past`]); `read_only`: it only shows it.
    pub(super) fn resume(&mut self, id: u64, session: String, title: String, read_only: bool) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if slot.agent.is_some() || slot.info.agent_session.is_some() || !slot.info.title.is_empty() {
            return Err(crate::words::chat::resume_too_late().into());
        }
        if session.trim().is_empty() {
            return Err(crate::words::chat::resume_unnamed().into());
        }
        slot.info.agent_session = Some(session);
        // A session whose folder is gone is only read: [`Slot::wake`] never starts its agent.
        slot.info.past_only = read_only;
        slot.info.title = title.trim().to_string();
        self.store.save(&slot.info, false);
        // It is open here now: no longer in the history.
        self.tell_history();
        // Its chat so far, read into the journal ([`super::past`]).
        self.read_past(id);
        Ok(())
    }
}

/// The list as a window shows it: times to the minute. Why: an agent at
/// work appends to its session file every few hundred milliseconds, and
/// each change is a new read; the sidebar shows when a session was last
/// touched no finer than minutes, so a list that differs only within the
/// minute is not sent again (a list of hundreds of sessions, several times
/// a second, to every window).
fn shown(sessions: &[Past]) -> Vec<Past> {
    const MINUTE: i64 = 60_000;
    sessions.iter().map(|p| Past { updated: p.updated / MINUTE, started: p.started / MINUTE, ..p.clone() }).collect()
}

/// Start reading on a thread of its own: a list now, and again after every
/// change of the folders it lies in, until [`Wake::Stop`].
fn start(inbox: Sender<Msg>, reader: u64) -> Result<Sender<Wake>, String> {
    let (tx, rx) = mpsc::channel();
    let changed = tx.clone();
    std::thread::Builder::new()
        .name("nova-agentd-history".into())
        .spawn(move || {
            use nova_watch::Watch;
            // A watcher that cannot start leaves one read: the list is shown, not followed.
            let watcher = nova_watch::Watcher::new(move |_| drop(changed.send(Wake::Changed)))
                .map_err(|err| tracing::warn!(%err, "history: cannot watch the CLIs' sessions; read once"))
                .ok();
            let mut history = History::of_user();
            loop {
                let started = std::time::Instant::now();
                let (mut list, watched) = history.scan();
                list.retain(continues);
                tracing::debug!(n = list.len(), took = ?started.elapsed(), "history: read");
                if let Some(w) = &watcher {
                    w.watch(watched.into_iter().map(target).collect());
                }
                if inbox.send(Msg::History(reader, list)).is_err() {
                    return;
                }
                // Sleep until something changed; all changes so far are one read.
                match rx.recv() {
                    Ok(Wake::Changed) => {
                        if rx.try_iter().any(|w| matches!(w, Wake::Stop)) {
                            return;
                        }
                    }
                    Ok(Wake::Stop) | Err(_) => return,
                }
            }
        })
        .map_err(|e| crate::words::chat::history_failed(&e))?;
    Ok(tx)
}

/// Whether a session is shown: it can be continued where it ran (its
/// folder is there), or Claude Desktop ran it on another computer — its
/// sidebar shows such a session whether the folder here is gone or not, and
/// the Помощник shows what it shows (one of this computer's without its
/// folder it does not show).
/// Never one in a temporary folder (a test's, a scratch run's: gone at the
/// next boot, and hundreds of them would bury the user's projects). Read
/// on the reading thread: a `stat` per session.
fn continues(p: &Past) -> bool {
    let cwd = std::path::Path::new(&p.cwd);
    let temporary = [std::path::PathBuf::from("/tmp"), "/var/tmp".into(), std::env::temp_dir()].iter().any(|t| cwd.starts_with(t));
    !temporary && (cwd.is_dir() || p.filed.as_ref().is_some_and(|f| f.away))
}

impl Hub {
    /// Read the history again now (a worktree was removed: its sessions
    /// can no longer be continued, and no session file changed).
    pub(super) fn reread_history(&self) {
        if let Some(reader) = &self.history.reader {
            let _ = reader.send(Wake::Changed);
        }
    }
}

fn target(w: Watched) -> nova_watch::Target {
    match w {
        Watched::Dir(p) => nova_watch::Target::dir(p),
        Watched::File(p) => nova_watch::Target::file(p),
    }
}

/// Whether a person started `p` (a terminal, Claude Desktop, an editor),
/// not a program.
fn by_a_person(p: &Past) -> bool {
    !matches!(p.origin, nova_agent::history::Origin::Sdk | nova_agent::history::Origin::Nova)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{history::Origin, wire::Request, Event, Provider};

    fn past(id: &str, updated: i64) -> Past {
        Past { provider: Provider::CLAUDE, id: id.into(), cwd: "/p".into(), title: format!("сессия {id}"), started: 0, updated, branch: None, origin: Origin::Terminal, named: false, filed: None, gone: false }
    }

    #[test]
    fn a_session_claude_desktop_ran_elsewhere_is_shown_though_its_folder_is_gone() {
        let gone = Past { cwd: "/nonexistent/nova/wt".into(), ..past("a", 0) };
        assert!(!continues(&gone), "nowhere to continue it");
        let filed = nova_agent::history::Filed { project: "/nonexistent/nova".into(), parent: None, hidden: false, away: false };
        assert!(!continues(&Past { filed: Some(filed.clone()), ..gone.clone() }), "this computer's: the app's sidebar drops it too");
        let filed = nova_agent::history::Filed { away: true, ..filed };
        assert!(continues(&Past { filed: Some(filed.clone()), ..gone }), "another computer's: the app's sidebar keeps it");
        let scratch = Past { cwd: std::env::temp_dir().join("x").to_string_lossy().into_owned(), filed: Some(filed), ..past("b", 0) };
        assert!(!continues(&scratch), "a temporary folder's, never");
    }

    #[test]
    fn followers_get_the_list_without_open_sessions_and_only_real_changes() {
        let mut w = World::new(scratch());
        let (tx, rx) = mpsc::sync_channel(64);
        let window = Client::new(9, tx, None);
        // As if the reader were running, the list not read yet: the reply waits.
        w.hub.history.reader = Some(mpsc::channel().0);
        let (reply, answer) = mpsc::channel();
        assert_eq!(w.hub.follow_history(&window, reply).unwrap(), None);
        let id = w.create();
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Started { session: "open".into(), model: "m".into(), cwd: "/".into() });
        let by = |id: &str, origin| Past { origin, ..past(id, 100) };
        w.hub.on_history(0, vec![past("a", 120_000), past("open", 100), by("markup", Origin::Sdk), by("codex-chat", Origin::Nova)]);
        let Message::History { sessions } = answer.try_recv().unwrap() else { panic!() };
        assert_eq!(sessions.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a"], "the session open here and programs' runs are left out");
        let pushed = || rx.try_iter().filter(|l| l.contains("\"history\"")).count();
        assert_eq!(pushed(), 1, "then followed");
        w.hub.on_history(0, vec![past("a", 121_000), past("open", 200)]);
        assert_eq!(pushed(), 0, "within the minute: nothing new to show");
        w.hub.on_history(0, vec![past("a", 190_000), past("open", 200)]);
        assert_eq!(pushed(), 1);
        // Closing the open one gives its CLI session back to the history.
        w.ask(Request::CloseTree { id, with_work: true });
        let line = rx.try_iter().find(|l| l.contains("\"history\"")).unwrap();
        assert!(line.contains("\"open\""), "{line}");
        // The last follower gone: reading stops and is forgotten.
        w.hub.drop_client(window.id);
        assert!(w.hub.history.reader.is_none() && w.hub.history.last.is_none());
        w.hub.on_history(0, vec![past("late", 1)]);
        assert!(w.hub.history.last.is_none(), "a read from before the stop is dropped");
        // A window opens at once: a new thread reads; the old one's late list is not taken.
        (w.hub.history.reader, w.hub.history.readers) = (Some(mpsc::channel().0), 1);
        w.hub.on_history(0, vec![past("late", 1)]);
        assert!(w.hub.history.last.is_none(), "the stopped thread's read is dropped");
        w.hub.on_history(1, vec![past("a", 1)]);
        assert!(w.hub.history.last.is_some());
    }

    #[test]
    fn a_fresh_session_continues_a_clis_and_only_before_its_first_message() {
        let mut w = World::new(scratch());
        let id = w.create();
        assert_eq!(w.ask(Request::Resume { id, session: "abc".into(), title: " Вход через Google ".into(), read_only: false }), Message::Ok);
        let info = w.hub.list().into_iter().find(|i| i.id == id).unwrap();
        assert_eq!((info.agent_session.as_deref(), info.title.as_str()), (Some("abc"), "Вход через Google"));
        w.ask(Request::say(id, "дальше"));
        assert_eq!(w.fakes.lock().unwrap().configs[0].resume.as_deref(), Some("abc"), "the CLI starts on that session");
        assert!(matches!(w.ask(Request::Resume { id, session: "other".into(), title: String::new(), read_only: false }), Message::Error { .. }));
        let fresh = w.create();
        assert!(matches!(w.ask(Request::Resume { id: fresh, session: " ".into(), title: String::new(), read_only: false }), Message::Error { .. }));
    }

    #[test]
    fn a_session_whose_folder_is_gone_is_read_and_never_continued() {
        let mut w = World::new(scratch());
        let id = w.create();
        assert_eq!(w.ask(Request::Resume { id, session: "abc".into(), title: "Старая".into(), read_only: true }), Message::Ok);
        let info = w.hub.list().into_iter().find(|i| i.id == id).unwrap();
        assert!(info.past_only, "the window is told: it shows the notice and no composer");
        let said = w.ask(Request::say(id, "дальше"));
        assert!(matches!(said, Message::Error { .. }), "a message is refused: {said:?}");
        assert!(w.fakes.lock().unwrap().configs.is_empty(), "no CLI starts: `--resume` from another folder would not find the session");
    }

    #[test]
    fn minutes_are_what_a_window_tells_apart() {
        assert_eq!(shown(&[past("a", 61_000)]), shown(&[past("a", 119_999)]));
        assert_ne!(shown(&[past("a", 61_000)]), shown(&[past("a", 120_000)]));
    }
}
