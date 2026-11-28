// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The compositor's end of `nova-mediad`: starts the service, keeps the
//! players and covers it tells of — each player with when it was told, so
//! that its position can be carried on — and passes acts on. Nothing here
//! reading the service and checking its greeting is [`nova_child::Link`]'s;
//! whether and when to start the service again after it is lost is the
//! caller's call.

use crate::{
    player::{Art, Player},
    wire::{Act, Message, Request, PROTOCOL},
};
use nova_child::{Program, Protocol, Started};
use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    time::Instant,
};

pub use nova_child::Watch;

/// The protocol of `nova-mediad`.
pub struct Mediad;

impl Protocol for Mediad {
    type Message = Message;
    const SERVICE: &'static str = "nova-mediad";
    const TOPIC: &'static str = "media";
    const VERSION: u32 = PROTOCOL;
    /// A cover of 640² pixels is ~2.2 MB of base64.
    const MAX_LINE: usize = 8 << 20;
    const READ_BUDGET: usize = 1 << 20;

    fn hello(message: &Message) -> Option<u32> {
        match message {
            Message::Hello { protocol } => Some(*protocol),
            _ => None,
        }
    }
}

/// What the caller hears from the link.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// What [`Link::players`] shows changed.
    Changed,
    /// The cover of `id` changed.
    Art { id: u64 },
    /// An act on `id` was refused.
    Failed { id: u64, error: String },
    /// The service went away on its own (crashed, or broke the protocol):
    /// its players are gone.
    Lost,
}

pub struct Link {
    link: nova_child::Link<Mediad>,
    /// By id, which is the order they came in.
    players: Vec<Player>,
    /// When each player was last told: its position is as of then.
    told: HashMap<u64, Instant>,
    art: HashMap<u64, Art>,
    sizes: (u32, u32),
    events: VecDeque<Event>,
}

impl Link {
    /// `watch` hands each new service's pipe to the event loop; false means
    /// it could not, and the service is given up.
    pub fn new(program: Program, watch: impl FnMut(Watch) -> bool + 'static) -> Self {
        Self {
            link: nova_child::Link::new(program, watch),
            players: Vec::new(),
            told: HashMap::new(),
            art: HashMap::new(),
            sizes: (288, 36),
            events: VecDeque::new(),
        }
    }

    /// The players of the session, in the order they came.
    pub fn players(&self) -> &[Player] {
        &self.players
    }

    pub fn player(&self, id: u64) -> Option<&Player> {
        self.players.iter().find(|p| p.id == id)
    }

    /// When `id` was last told, which its position is as of.
    pub fn told(&self, id: u64) -> Option<Instant> {
        self.told.get(&id).copied()
    }

    pub fn art(&self, id: u64) -> Option<&Art> {
        self.art.get(&id)
    }

    pub fn running(&self) -> bool {
        self.link.running()
    }

    pub fn pid(&self) -> Option<u32> {
        self.link.pid()
    }

    /// Starts the service unless it runs. False when it cannot start.
    pub fn start(&mut self) -> bool {
        match self.link.start() {
            Ok(Started::Fresh) => {
                let (large, small) = self.sizes;
                self.send(&Request::Configure { large, small });
                true
            }
            Ok(Started::Already) => true,
            Err(_) => false,
        }
    }

    /// Stops the service; its players go.
    pub fn stop(&mut self) {
        if self.link.stop(false) {
            self.lose(false);
        }
    }

    /// Covers are wanted this many pixels square from now on.
    pub fn configure(&mut self, large: u32, small: u32) {
        let sizes = (large.clamp(16, 1024), small.clamp(8, 256));
        if sizes != self.sizes {
            self.sizes = sizes;
            self.send(&Request::Configure { large: sizes.0, small: sizes.1 });
        }
    }

    /// Asks player `id` to do `act`; false when no service reads it.
    pub fn act(&self, id: u64, act: Act) -> bool {
        self.send(&Request::Act { id, act })
    }

    fn send(&self, request: &Request) -> bool {
        self.link.send(request)
    }

    /// What happened since the last call, in order.
    pub fn events(&mut self) -> std::collections::vec_deque::Drain<'_, Event> {
        self.events.drain(..)
    }

    /// The pipe of service `generation` is readable: takes in what it says,
    /// up to a budget. False: stop watching that pipe, its service is gone
    /// or replaced.
    pub fn readable(&mut self, generation: u64, pipe: &File) -> bool {
        let pump = self.link.readable(generation, pipe);
        let now = Instant::now();
        for message in pump.messages {
            self.message(message, now);
        }
        if pump.lost.is_some() {
            self.lose(true);
        }
        pump.keep
    }

    fn message(&mut self, message: Message, now: Instant) {
        match message {
            Message::Hello { .. } => {}
            Message::Player { player } => {
                self.told.insert(player.id, now);
                match self.players.binary_search_by_key(&player.id, |p| p.id) {
                    Ok(at) => self.players[at] = player,
                    Err(at) => self.players.insert(at, player),
                }
                self.events.push_back(Event::Changed);
            }
            Message::Art { id, mut art } => {
                for px in [&mut art.large, &mut art.small] {
                    if px.as_ref().is_some_and(|p| !p.valid()) {
                        *px = None;
                    }
                }
                if self.art.get(&id) != Some(&art) {
                    self.art.insert(id, art);
                    self.events.push_back(Event::Art { id });
                }
            }
            Message::Gone { id } => {
                self.art.remove(&id);
                self.told.remove(&id);
                if let Ok(at) = self.players.binary_search_by_key(&id, |p| p.id) {
                    self.players.remove(at);
                    self.events.push_back(Event::Changed);
                }
            }
            Message::Failed { id, error } => self.events.push_back(Event::Failed { id, error }),
        }
    }

    /// The service is gone or given up: its players go with it.
    fn lose(&mut self, failed: bool) {
        self.art.clear();
        self.told.clear();
        if !self.players.is_empty() {
            self.players.clear();
            self.events.push_back(Event::Changed);
        }
        if failed {
            self.events.push_back(Event::Lost);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Status;
    use std::{cell::RefCell, rc::Rc, time::Duration};

    /// A link to `sh -c script`, with the pipes it handed out.
    struct Rig {
        link: Link,
        pipes: Rc<RefCell<Vec<Watch>>>,
    }

    impl Rig {
        fn new(script: &str) -> Self {
            let pipes = Rc::new(RefCell::new(Vec::new()));
            let handed = pipes.clone();
            let program = Program { path: "sh".into(), args: vec!["-c".into(), script.into()] };
            let link = Link::new(program, move |w| {
                handed.borrow_mut().push(w);
                true
            });
            Self { link, pipes }
        }

        fn until(&mut self, done: impl Fn(&[Event], &Link) -> bool) -> Vec<Event> {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut seen = Vec::new();
            while !done(&seen, &self.link) {
                assert!(Instant::now() < deadline, "gave up waiting; saw {seen:?}");
                let watch = self.pipes.borrow().last().map(|w| (w.generation, w.lines.try_clone().unwrap()));
                if let Some((generation, pipe)) = watch {
                    self.link.readable(generation, &pipe);
                }
                std::thread::sleep(Duration::from_millis(5));
                seen.extend(self.link.events());
            }
            seen
        }
    }

    const HELLO: &str = r#"echo '{"kind":"hello","protocol":1}'"#;

    #[test]
    fn players_and_covers_come_change_and_go() {
        // Proves the configure it is sent first, then tells of two players,
        // a cover, a refusal, and takes one away when asked to act.
        let script = format!(
            r#"{HELLO}; read conf; case "$conf" in *'"large":288'*) ;; *) exit 9;; esac
            echo '{{"kind":"player","player":{{"id":2,"name":"Firefox"}}}}'
            echo '{{"kind":"player","player":{{"id":1,"name":"YouTube Music","title":"Numb","status":"playing"}}}}'
            echo '{{"kind":"art","id":1,"art":{{"small":{{"size":1,"rgba":"AQIDBA=="}},"large":{{"size":2,"rgba":"AQ=="}}}}}}'
            echo '{{"kind":"art","id":1,"art":{{"small":{{"size":1,"rgba":"AQIDBA=="}}}}}}'
            echo '{{"kind":"failed","id":2,"error":"no"}}'
            read act; case "$act" in *'"do":"next"'*) echo '{{"kind":"gone","id":2}}';; esac; exec sleep 30"#
        );
        let mut rig = Rig::new(&script);
        assert!(rig.link.start());
        let seen = rig.until(|e, _| e.iter().any(|e| matches!(e, Event::Failed { .. })));
        assert_eq!(rig.link.players().iter().map(|p| p.id).collect::<Vec<_>>(), [1, 2], "in id order");
        assert_eq!(rig.link.player(1).unwrap().status, Status::Playing);
        assert!(rig.link.told(1).is_some());
        let art = rig.link.art(1).unwrap();
        assert!(art.large.is_none(), "a broken picture is dropped");
        assert_eq!(art.small.as_ref().unwrap().rgba, [1, 2, 3, 4]);
        assert_eq!(seen.iter().filter(|e| matches!(e, Event::Art { id: 1 })).count(), 1, "the same cover twice is one change");
        assert!(rig.link.act(2, Act::Next));
        rig.until(|_, l| l.player(2).is_none());
        assert!(rig.link.told(2).is_none());
    }

    #[test]
    fn a_dying_service_takes_its_players() {
        let script = format!(r#"{HELLO}; echo '{{"kind":"player","player":{{"id":1}}}}'; read conf; read more; exit 3"#);
        let mut rig = Rig::new(&script);
        rig.link.start();
        rig.until(|_, l| !l.players().is_empty());
        rig.link.configure(600, 44);
        let seen = rig.until(|e, _| e.contains(&Event::Lost));
        assert!(seen.contains(&Event::Changed) && rig.link.players().is_empty());
        assert!(!rig.link.running());
    }

    #[test]
    fn another_protocol_or_no_hello_is_refused() {
        for script in [r#"echo '{"kind":"hello","protocol":99}'; exec sleep 30"#, r#"echo '{"kind":"gone","id":1}'; exec sleep 30"#] {
            let mut rig = Rig::new(script);
            rig.link.start();
            rig.until(|e, _| e.contains(&Event::Lost));
            assert!(!rig.link.running());
        }
    }

    #[test]
    fn stopping_is_not_losing() {
        let mut rig = Rig::new(&format!("{HELLO}; exec sleep 30"));
        rig.link.start();
        rig.link.stop();
        assert!(!rig.link.events().any(|e| e == Event::Lost));
        assert!(!rig.link.act(1, Act::Play), "nobody reads");
        let mut missing = Link::new(Program { path: "/nonexistent/nova-mediad".into(), args: Vec::new() }, |_| true);
        assert!(!missing.start());
    }
}
