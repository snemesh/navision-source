// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session's journal followed besides the one shown: the dispatcher's,
//! while «Разговор» talks through it, so its answers are spoken whatever
//! chat the window shows. A worker of its own (`io`, its own connection to
//! the service) starts with the first session followed; nothing runs
//! before. [`merge`] is how streamed pieces join, here and in the
//! transcript shown.

use crate::io::{self, Req, Res};
use nova_agent::{wire::Entry, Waker};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, TryRecvError},
        Arc,
    },
};

/// Put `entry` into `transcript`: a piece of the last entry joins it, an
/// entry already there is skipped. True when the transcript grew a new entry.
/// A message the CLI gave up ([`nova_agent::Event::Dropped`]) is taken back: its text
/// entries become that mark, so nothing shows, speaks or reads it as said.
pub(crate) fn merge(transcript: &mut Vec<Entry>, entry: Entry) -> bool {
    if transcript.last().is_none_or(|last| entry.seq > last.seq) {
        nova_agent::dropped::take_back(transcript, &entry.item);
    }
    match transcript.last_mut() {
        Some(last) if last.seq == entry.seq && entry.item.piece().is_some() => {
            if let Some((_, _, piece)) = entry.item.piece() {
                last.item.extend(piece);
            }
            false
        }
        Some(last) if entry.seq <= last.seq => false,
        _ => {
            transcript.push(entry);
            true
        }
    }
}

pub struct Follow {
    socket: PathBuf,
    wake: Waker,
    worker: Option<(io::Requests, Receiver<Res>)>,
    entries: Option<Receiver<(u64, Entry)>>,
    /// What the service sends by itself on this connection: quick phrases.
    pushes: Option<Receiver<nova_agent::wire::Message>>,
    /// What the service was told of the talk with the session followed:
    /// `Some(paused)` while it is on.
    told: Option<bool>,
    seen: Arc<AtomicU64>,
    /// The journal followed was read anew from its start: its seqs began
    /// again ([`crate::talk::Talk::rewound`], #1397).
    rewound: bool,
    /// The session followed.
    pub id: Option<u64>,
    pub transcript: Vec<Entry>,
}

impl Follow {
    pub(crate) fn new(socket: PathBuf, wake: Waker) -> Self {
        let seen = Arc::new(AtomicU64::new(0));
        Self { socket, wake, worker: None, entries: None, pushes: None, told: None, seen, rewound: false, id: None, transcript: Vec::new() }
    }

    /// Follow session `id` from its first entry.
    pub fn follow(&mut self, id: u64) {
        if self.id == Some(id) {
            return;
        }
        // The talk moves with it: the one followed before hears no more of it.
        if let (Some(old), Some(_)) = (self.id, self.told.take()) {
            self.ask(Req::Talk { id: old, on: false, paused: false });
        }
        self.id = Some(id);
        self.transcript.clear();
        self.seen.store(0, Ordering::Relaxed);
        let worker = self.worker.get_or_insert_with(|| io::start(self.socket.clone(), self.wake.clone(), self.seen.clone()));
        let _ = worker.0.send(Req::Attach { id });
    }

    /// Follow no session for now, the connection kept: whom the talk goes
    /// to is not made yet, and the one followed before hears no more of it,
    /// nor is heard.
    pub fn leave(&mut self) {
        let Some(old) = self.id.take() else { return };
        if self.told.take().is_some() {
            self.ask(Req::Talk { id: old, on: false, paused: false });
        }
        self.transcript.clear();
        self.seen.store(0, Ordering::Relaxed);
    }

    /// Follow nothing: the connection goes (the service no longer counts
    /// this window as the session's listener), its thread ends.
    pub fn stop(&mut self) {
        self.worker = None;
        self.entries = None;
        self.pushes = None;
        self.told = None;
        self.id = None;
        self.transcript.clear();
    }

    /// Take in what came. Never waits; true when the transcript changed.
    pub fn pump(&mut self) -> bool {
        let Some((_, res)) = &self.worker else { return false };
        let mut changed = false;
        while let Ok(r) = res.try_recv() {
            if let Res::Connected { entries, pushes, reset, rewound } = r {
                if let Some((_, keep)) = reset.filter(|(id, _)| self.id == Some(*id)) {
                    self.transcript.retain(|e| e.seq <= keep);
                    self.rewound |= rewound;
                }
                self.entries = Some(entries);
                self.pushes = Some(pushes);
                changed = true;
            }
        }
        if let Some(entries) = &self.entries {
            loop {
                match entries.try_recv() {
                    Ok((id, entry)) if Some(id) == self.id => {
                        merge(&mut self.transcript, entry);
                        changed = true;
                    }
                    Ok(_) => {}
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        // The service went away (a restart, most likely): the
                        // worker waits for it, connects again, attaches after
                        // what is here and tells it of the talk again. Left
                        // alone, the talk would go deaf to the answers.
                        self.entries = None;
                        self.pushes = None;
                        self.ask(Req::Reconnect);
                        break;
                    }
                }
            }
        }
        self.seen.store(self.transcript.last().map_or(0, |e| e.seq), Ordering::Relaxed);
        changed
    }
}

impl Follow {
    /// Whether the journal followed started over since the last call.
    pub fn take_rewound(&mut self) -> bool {
        std::mem::take(&mut self.rewound)
    }

    /// The service listens again: a connection lost and not made again
    /// (the service took longer than the worker waits) is asked for anew.
    pub fn service_back(&mut self) {
        if self.id.is_some() && self.entries.is_none() {
            self.ask(Req::Reconnect);
        }
    }

    /// Tell the service whether the session followed is talked with by
    /// voice (`on`) and the microphone `paused`: only a change is told.
    pub fn talk(&mut self, on: bool, paused: bool) {
        let Some(id) = self.id else { return };
        let now = on.then_some(paused);
        if self.told != now {
            self.told = now;
            self.ask(Req::Talk { id, on, paused });
        }
    }

    /// The quick phrase of the service's `turn` was said: the agent goes on from it.
    pub fn quick_said(&mut self, turn: u64, text: String) {
        if let Some(id) = self.id {
            self.ask(Req::QuickSaid { id, turn, text });
        }
    }

    /// What the service sent by itself since: quick phrases, a task that took
    /// an answer said aloud ([`nova_agent::wire::Message::VoicedTaken`]).
    pub fn take_pushes(&mut self) -> Vec<nova_agent::wire::Message> {
        let Some(pushes) = &self.pushes else { return Vec::new() };
        pushes.try_iter().collect()
    }

    fn ask(&self, req: Req) {
        if let Some((requests, _)) = &self.worker {
            let _ = requests.send(req);
        }
    }

    /// A test's ends of the connection: what the service pushes, and what
    /// the window asks of it.
    #[cfg(test)]
    pub(crate) fn tap(&mut self) -> (std::sync::mpsc::Sender<nova_agent::wire::Message>, Receiver<io::Asked>) {
        let (requests, asked) = io::Requests::tapped(self.wake.clone());
        let (push, pushes) = std::sync::mpsc::channel();
        self.worker = Some((requests, std::sync::mpsc::channel().1));
        self.pushes = Some(pushes);
        // A new connection: the service has been told nothing on it.
        self.told = None;
        (push, asked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{wire::Item, Event};

    #[test]
    fn pieces_join_and_replays_are_skipped() {
        let mut t = Vec::new();
        let text = |seq, d: &str| Entry { seq, at: 0, item: Item::Agent { event: Event::Text { id: "m".into(), delta: d.into() } } };
        assert!(merge(&mut t, Entry { seq: 1, at: 0, item: Item::user("привет") }));
        assert!(merge(&mut t, text(2, "Здрав")));
        assert!(!merge(&mut t, text(2, "ствуйте")));
        assert!(!merge(&mut t, Entry { seq: 1, at: 0, item: Item::user("привет") }), "a replay");
        assert_eq!(t.len(), 2);
        assert!(matches!(&t[1].item, Item::Agent { event: Event::Text { delta, .. } } if delta == "Здравствуйте"));
    }

    /// «Проверю, почему в рев» (15.11.2026, #1684): Codex gave the message
    /// up for a quick phrase's note; the window kept it as said.
    #[test]
    fn a_message_the_cli_gave_up_is_taken_back() {
        let mut t = Vec::new();
        let text = |seq, id: &str, d: &str| Entry { seq, at: 0, item: Item::Agent { event: Event::Text { id: id.into(), delta: d.into() } } };
        let dropped = |seq, id: &str| Entry { seq, at: 0, item: Item::Agent { event: Event::Dropped { id: id.into() } } };
        merge(&mut t, Entry { seq: 1, at: 0, item: Item::user("две одинаковые задачи?") });
        merge(&mut t, text(2, "m1", "Проверю, почему"));
        merge(&mut t, text(2, "m1", " в рев"));
        assert!(merge(&mut t, dropped(3, "m1")));
        merge(&mut t, text(4, "m2", "Это разные задачи."));
        let texts: Vec<&str> = t.iter().filter_map(|e| e.item.piece().map(|(_, _, d)| d)).collect();
        assert_eq!(texts, ["Это разные задачи."], "{t:?}");
        assert_eq!(t[1].item, Item::Agent { event: Event::Dropped { id: "m1".into() } }, "its seq stays, as a mark");
        assert!(!merge(&mut t, dropped(3, "m2")), "a replay of the mark takes nothing back");
        assert!(matches!(&t[3].item, Item::Agent { event: Event::Text { .. } }));
    }

    /// A follow of a service that is not there; nothing wakes a window.
    fn follow() -> Follow {
        Follow::new("/nonexistent/nova-brain-follow.sock".into(), Arc::new(|| {}))
    }

    #[test]
    fn a_lost_service_is_connected_again_and_the_journal_goes_on() {
        let mut f = follow();
        f.id = Some(3);
        let (_push, asked) = f.tap();
        let (tx, rx) = std::sync::mpsc::channel();
        f.entries = Some(rx);
        tx.send((3, Entry { seq: 1, at: 0, item: Item::user("привет") })).unwrap();
        assert!(f.pump() && f.transcript.len() == 1);
        assert!(asked.try_recv().is_err(), "nothing asked while the service is there");
        // nova-agentd restarts: its end of the connection goes.
        drop(tx);
        f.pump();
        assert!(matches!(asked.try_recv(), Ok((Req::Reconnect, _))), "the worker connects again by itself");
        assert_eq!(f.transcript.len(), 1, "what was heard stays");
        // The service came back later than the worker waited: the listing asks again.
        f.service_back();
        assert!(matches!(asked.try_recv(), Ok((Req::Reconnect, _))));
        // Connected again: nothing more is asked.
        let (_tx, rx) = std::sync::mpsc::channel::<(u64, Entry)>();
        f.entries = Some(rx);
        f.service_back();
        assert!(asked.try_recv().is_err());
    }

    /// #1397: the service came back with fewer entries: the journal is read
    /// anew, and talk is told once that its seqs began again.
    #[test]
    fn a_journal_read_anew_is_told_once() {
        let mut f = follow();
        f.id = Some(3);
        let (_push, _asked) = f.tap();
        let (tx, rx) = std::sync::mpsc::channel();
        f.worker.as_mut().unwrap().1 = rx;
        let connected = |reset, rewound| {
            let (entries, pushes) = (std::sync::mpsc::channel().1, std::sync::mpsc::channel().1);
            Res::Connected { entries, pushes, reset, rewound }
        };
        f.transcript = vec![Entry { seq: 1, at: 0, item: Item::user("а") }, Entry { seq: 2, at: 0, item: Item::user("б") }];
        tx.send(connected(Some((3, 1)), false)).unwrap();
        f.pump();
        assert!(!f.take_rewound() && f.transcript.len() == 1, "a reconnect: the last entry comes again");
        tx.send(connected(Some((3, 0)), true)).unwrap();
        f.pump();
        assert!(f.transcript.is_empty() && f.take_rewound());
        assert!(!f.take_rewound(), "told once");
        tx.send(connected(Some((9, 0)), true)).unwrap();
        f.pump();
        assert!(!f.take_rewound(), "another session's journal");
    }

    #[test]
    fn nothing_runs_before_a_session_is_followed() {
        let mut f = follow();
        assert!(!f.pump() && f.worker.is_none());
        f.follow(3);
        assert!(f.worker.is_some() && f.id == Some(3));
        f.stop();
        assert!(f.worker.is_none() && f.id.is_none(), "stopped: no connection, no thread");
    }
}
