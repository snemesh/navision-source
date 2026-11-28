// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An agent's events on their way to the hub's queue: its follower thread
//! passes on at most [`IN_FLIGHT`] of them at a time.
//!
//! The hub's queue itself stays unbounded on purpose. Threads the hub
//! waits for write to it too (the disk writer reading a journal back, git,
//! a profile's reader), so a queue that made its writers wait could make
//! the hub wait for itself. Only the follower waits here, and only for the
//! hub to take what it already sent: each [`Msg::Event`] carries a
//! [`Credit`], freed when the message is dropped, taken or thrown away
//! (a stopped generation's, or every queued one when the hub's thread is
//! gone). The hub never waits for a follower, so the wait always ends.
//!
//! While the follower waits, the agent's own queue fills
//! (`nova_agent::session::EVENTS`) and the CLI waits on its output pipe:
//! an agent faster than the hub is slowed down, not held in memory.

use crate::actor::Msg;
use nova_agent::Event;
use std::sync::{
    mpsc::{Receiver, Sender},
    Arc, Condvar, Mutex, MutexGuard, PoisonError,
};

/// How many events of one agent wait in the hub's queue at most.
///
/// - Why: an agent writes as fast as its CLI can; the hub takes events
///   one at a time between everything else it does.
/// - What it cuts: nothing is lost; the follower waits for the hub.
/// - Under load: the hub takes an event in microseconds (a journal line, a
///   line to each watcher), so a few hundred is a burst of text deltas, not
///   a backlog.
/// - Who sees it: nobody; an agent's chat goes on as the hub takes its
///   events.
pub const IN_FLIGHT: usize = 256;

/// One agent generation's events in the hub's queue.
#[derive(Default)]
struct Lane {
    queued: Mutex<usize>,
    freed: Condvar,
}

impl Lane {
    /// A place in the hub's queue, once there is one.
    fn take(self: &Arc<Self>) -> Credit {
        let queued = lock(&self.queued);
        let mut queued = self.freed.wait_while(queued, |n| *n >= IN_FLIGHT).unwrap_or_else(PoisonError::into_inner);
        *queued += 1;
        Credit(self.clone())
    }
}

/// An event's place in its agent's lane, freed when its message is dropped.
pub struct Credit(Arc<Lane>);

impl Drop for Credit {
    fn drop(&mut self) {
        *lock(&self.0.queued) -= 1;
        self.0.freed.notify_one();
    }
}

/// Pass an agent's events on to the hub's queue, tagged with its session
/// and generation; the pictures its tools give back are written to
/// `shots` first ([`crate::shots`]).
pub(super) fn forward(id: u64, generation: u32, events: Receiver<Event>, to: Sender<Msg>, shots: std::path::PathBuf) {
    let keeper = crate::shots::Keeper::new(shots);
    let spawned = std::thread::Builder::new().name(format!("nova-agentd-{id}")).spawn(move || pass(id, generation, &events, &to, keeper));
    if let Err(err) = spawned {
        tracing::error!(%err, id, "cannot follow the agent");
    }
}

fn pass(id: u64, generation: u32, events: &Receiver<Event>, to: &Sender<Msg>, mut keeper: crate::shots::Keeper) {
    let lane = Arc::new(Lane::default());
    for event in events.iter().filter_map(|e| keeper.pass(e)) {
        if to.send(Msg::Event(id, generation, event, lane.take())).is_err() {
            return;
        }
    }
}

fn lock(m: &Mutex<usize>) -> MutexGuard<'_, usize> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{actor, hub::world::World, journal::tests::scratch};
    use std::{
        sync::mpsc::{self, TryRecvError},
        time::Duration,
    };

    const WAIT: Duration = Duration::from_secs(5);

    fn text(n: usize) -> Event {
        Event::Text { id: "t".into(), delta: n.to_string() }
    }

    fn number(msg: &Msg) -> usize {
        match msg {
            Msg::Event(_, _, Event::Text { delta, .. }, _) => delta.parse().unwrap(),
            _ => panic!("not an event"),
        }
    }

    #[test]
    fn a_hub_that_does_not_take_events_holds_only_a_lane_of_them() {
        let (agent, events) = mpsc::channel();
        for n in 0..3 * IN_FLIGHT {
            agent.send(text(n)).unwrap();
        }
        let (inbox, hub) = mpsc::channel();
        forward(1, 1, events, inbox, std::env::temp_dir().join("nova-agentd-follow-shots"));
        // Taken but not yet done with: their credits are held.
        let held: Vec<Msg> = (0..IN_FLIGHT).map(|_| hub.recv_timeout(WAIT).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(200));
        assert!(matches!(hub.try_recv(), Err(TryRecvError::Empty)), "the follower waits");
        assert_eq!(held.iter().map(number).collect::<Vec<_>>(), (0..IN_FLIGHT).collect::<Vec<_>>());
        // Done with them: the rest come, in order, none lost.
        drop(held);
        let rest: Vec<usize> = (0..2 * IN_FLIGHT).map(|_| number(&hub.recv_timeout(WAIT).unwrap())).collect();
        assert_eq!(rest, (IN_FLIGHT..3 * IN_FLIGHT).collect::<Vec<_>>());
    }

    #[test]
    fn a_tools_picture_reaches_the_hub_as_a_file_already_written() {
        let dir = scratch();
        let (agent, events) = mpsc::channel();
        let png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 7];
        let shot = nova_agent::shot::Shot { path: String::new(), media_type: "image/png".into(), bytes: png.clone() };
        agent.send(Event::Shots { id: "s1".into(), shots: vec![shot] }).unwrap();
        let (inbox, hub) = mpsc::channel();
        forward(3, 1, events, inbox, crate::shots::dir_of(&dir.join("3.jsonl")));
        let Msg::Event(3, 1, Event::Shots { shots, .. }, _) = hub.recv_timeout(WAIT).unwrap() else { panic!("not the shots") };
        assert_eq!(std::path::Path::new(&shots[0].path), dir.join("3/shots/s1-1.png"));
        assert_eq!(std::fs::read(&shots[0].path).unwrap(), png, "on disk before the hub has it");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_follower_waiting_for_a_gone_hub_ends() {
        let (agent, events) = mpsc::channel();
        for n in 0..2 * IN_FLIGHT {
            agent.send(text(n)).unwrap();
        }
        let (inbox, hub) = mpsc::channel();
        forward(1, 1, events, inbox, std::env::temp_dir().join("nova-agentd-follow-shots"));
        // Nothing taken: a lane's worth waits in the queue, the follower
        // waits for room.
        std::thread::sleep(Duration::from_millis(200));
        // The queued messages go with the queue, and their credits with
        // them: the follower wakes, finds no hub and lets the agent go.
        drop(hub);
        let deadline = std::time::Instant::now() + WAIT;
        while agent.send(text(0)).is_ok() {
            assert!(std::time::Instant::now() < deadline, "the follower ended");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_hub_frees_the_credits_of_events_it_throws_away() {
        // No such session: the hub drops each event, and its credit with it.
        let dir = scratch();
        let (w, inbox_rx) = World::detached(dir.clone());
        let inbox = w.inbox.clone();
        let hub = std::thread::spawn(move || actor::run(w.hub, inbox_rx));
        let (agent, events) = mpsc::channel();
        for n in 0..4 * IN_FLIGHT {
            agent.send(text(n)).unwrap();
        }
        drop(agent);
        let (done, followed) = mpsc::channel();
        let to = inbox.clone();
        std::thread::spawn(move || {
            pass(404, 1, &events, &to, crate::shots::Keeper::new(std::env::temp_dir().join("nova-agentd-follow-shots")));
            let _ = done.send(());
        });
        followed.recv_timeout(WAIT).expect("every event went through the hub");
        let (stop, stopped) = mpsc::channel();
        inbox.send(Msg::Stop(stop)).unwrap();
        stopped.recv_timeout(WAIT).unwrap();
        hub.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
