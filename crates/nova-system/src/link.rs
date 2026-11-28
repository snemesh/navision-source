// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The compositor's end of `nova-sysd`: starts the service when the system
//! state is wanted, asks it for changes and keeps what it says in a
//! [`Mirror`]. Reading the service and checking its greeting is
//! [`nova_child::Link`]'s; stopping it is the caller's call (no one wants it
//! any more).

use crate::{
    mirror::Mirror,
    state::{Change, SystemState},
    wire::{Message, Request, PROTOCOL},
};
use nova_child::{Lost, Program, Protocol};
use std::{collections::VecDeque, fs::File};

pub use nova_child::Watch;

pub const MISSING: &str = "Не найдена служба nova-sysd: пересоберите Navision";
pub const DIED: &str = "Служба nova-sysd остановилась";
pub const STOPPED: &str = "Служба nova-sysd остановлена до того, как изменение сделано";
pub const MISMATCH: &str = "Служба nova-sysd от другой сборки: пересоберите и перезапустите Navision";

/// The protocol of `nova-sysd`.
pub(crate) struct Sysd;

impl Protocol for Sysd {
    type Message = Message;
    const SERVICE: &'static str = "nova-sysd";
    const TOPIC: &'static str = "system";
    const VERSION: u32 = PROTOCOL;
    /// A state is a few hundred bytes.
    const MAX_LINE: usize = 1 << 20;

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
    /// What [`Link::state`] shows changed.
    Changed,
    /// Every part has been read since the service started.
    Known,
    /// Change `id` is made, or `error` says why not.
    Applied { id: u64, error: Option<String> },
}

pub struct Link {
    link: nova_child::Link<Sysd>,
    /// Every part has been read since the service started.
    fresh: bool,
    next_id: u64,
    mirror: Mirror,
    events: VecDeque<Event>,
}

impl Link {
    /// `watch` hands each new service's pipe to the event loop; false means
    /// it could not, and the service is given up.
    pub fn new(program: Program, watch: impl FnMut(Watch) -> bool + 'static) -> Self {
        Self { link: nova_child::Link::new(program, watch), fresh: false, next_id: 1, mirror: Mirror::default(), events: VecDeque::new() }
    }

    /// The system as last told, with the changes on their way.
    pub fn state(&self) -> &SystemState {
        self.mirror.state()
    }

    pub fn running(&self) -> bool {
        self.link.running()
    }

    /// The running service has read every part since it started.
    pub fn fresh(&self) -> bool {
        self.link.running() && self.fresh
    }

    pub fn pid(&self) -> Option<u32> {
        self.link.pid()
    }

    /// Starts the service unless it runs. False when it cannot start.
    pub fn start(&mut self) -> bool {
        match self.link.start() {
            Ok(nova_child::Started::Fresh) => {
                self.fresh = false;
                true
            }
            Ok(nova_child::Started::Already) => true,
            Err(_) => false,
        }
    }

    /// Stops the service; changes not made yet fail.
    pub fn stop(&mut self) {
        if self.link.stop(false) {
            self.lose(STOPPED);
        }
    }

    /// Asks for a change, starting the service if need be. It shows in
    /// [`Self::state`] at once; [`Event::Applied`] with the returned id
    /// tells how it went.
    pub fn set(&mut self, change: Change) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let sent = self.start() && self.link.send(&Request::Set { id, change: change.clone() });
        if !sent {
            self.events.push_back(Event::Applied { id, error: Some(MISSING.into()) });
            return id;
        }
        if self.mirror.ask(id, change) {
            self.events.push_back(Event::Changed);
        }
        id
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
        for message in pump.messages {
            self.message(message);
        }
        if let Some(lost) = pump.lost {
            self.lose(match lost {
                Lost::Died => DIED,
                Lost::Mismatch => MISMATCH,
            });
        }
        pump.keep
    }

    fn message(&mut self, message: Message) {
        match message {
            Message::Hello { .. } => {}
            Message::State { state } => {
                let known = state.known();
                if self.mirror.reported(*state) {
                    self.events.push_back(Event::Changed);
                }
                if known && !self.fresh {
                    self.fresh = true;
                    self.events.push_back(Event::Known);
                }
            }
            Message::Applied { id, error } => {
                if let Some(err) = &error {
                    tracing::warn!(id, %err, "system: a change was not made");
                }
                if self.mirror.applied(id) {
                    self.events.push_back(Event::Changed);
                }
                self.events.push_back(Event::Applied { id, error });
            }
        }
    }

    /// The service is gone: what waited on it hears `reason`.
    fn lose(&mut self, reason: &str) {
        self.fresh = false;
        let ids = self.mirror.lost();
        if !ids.is_empty() {
            self.events.push_back(Event::Changed);
        }
        for id in ids {
            self.events.push_back(Event::Applied { id, error: Some(reason.into()) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Part;
    use std::{cell::RefCell, rc::Rc, time::{Duration, Instant}};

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

        /// Reads what the latest service said; its events.
        fn pump(&mut self) -> Vec<Event> {
            let watch = self.pipes.borrow().last().map(|w| (w.generation, w.lines.try_clone().unwrap()));
            if let Some((generation, pipe)) = watch {
                self.link.readable(generation, &pipe);
            }
            std::thread::sleep(Duration::from_millis(5));
            self.link.events().collect()
        }

        /// Reads until `done` holds of the events so far, or five seconds pass.
        fn until(&mut self, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut seen = Vec::new();
            while !done(&seen) {
                assert!(Instant::now() < deadline, "gave up waiting; saw {seen:?}");
                seen.extend(self.pump());
            }
            seen
        }
    }

    const HELLO: &str = r#"echo '{"kind":"hello","protocol":2}'"#;

    #[test]
    fn the_state_comes_in_and_a_change_is_answered() {
        // Says hello and a full state, then answers the first request it reads.
        let script = format!(
            r#"{HELLO}; echo '{{"kind":"state","state":{{"wifi":{{"status":"missing"}},"bluetooth":{{"status":"missing"}},"sound":{{"status":"ready","value":{{"volume":40}}}},"brightness":{{"status":"missing"}},"batteries":{{"status":"ready","value":[]}},"profile":{{"status":"missing"}},"packages":{{"status":"ready","value":{{}}}},"media":{{"status":"missing"}},"draw":{{"status":"missing"}}}}}}'; read line; echo '{{"kind":"applied","id":1}}'; exec sleep 30"#
        );
        let mut rig = Rig::new(&script);
        assert!(rig.link.start());
        let seen = rig.until(|e| e.contains(&Event::Known));
        assert!(seen.contains(&Event::Changed));
        assert!(rig.link.fresh());
        assert_eq!(rig.link.state().sound.ready().unwrap().volume, 40);
        let id = rig.link.set(Change::Volume(70));
        assert_eq!(rig.link.state().sound.ready().unwrap().volume, 70, "shown at once");
        let seen = rig.until(|e| e.iter().any(|e| matches!(e, Event::Applied { .. })));
        assert!(seen.contains(&Event::Applied { id, error: None }));
        assert_eq!(rig.link.state().sound.ready().unwrap().volume, 40, "the service did not report 70: its word stands");
    }

    #[test]
    fn a_dying_service_fails_what_waited() {
        let mut rig = Rig::new(&format!("{HELLO}; read line; exit 3"));
        rig.link.start();
        let id = rig.link.set(Change::Wifi(false));
        let seen = rig.until(|e| e.iter().any(|e| matches!(e, Event::Applied { .. })));
        assert!(seen.contains(&Event::Applied { id, error: Some(DIED.into()) }));
        assert!(!rig.link.running());
        assert!(!rig.link.fresh());
    }

    #[test]
    fn another_protocol_is_refused() {
        let mut rig = Rig::new(r#"echo '{"kind":"hello","protocol":99}'; exec sleep 30"#);
        rig.link.start();
        let deadline = Instant::now() + Duration::from_secs(5);
        while rig.link.running() {
            assert!(Instant::now() < deadline, "the service was kept");
            rig.pump();
        }
        assert_eq!(rig.link.state(), &SystemState::default());
    }

    #[test]
    fn stopping_fails_changes_on_their_way() {
        let mut rig = Rig::new(&format!("{HELLO}; exec sleep 30"));
        rig.link.start();
        let id = rig.link.set(Change::Brightness(50));
        rig.link.stop();
        let seen: Vec<Event> = rig.link.events().collect();
        assert!(seen.contains(&Event::Applied { id, error: Some(STOPPED.into()) }));
        assert_eq!(rig.link.state().brightness, Part::Unknown);
    }

    #[test]
    fn a_missing_service_answers_at_once() {
        let mut link = Link::new(Program { path: "/nonexistent/nova-sysd".into(), args: Vec::new() }, |_| true);
        let id = link.set(Change::Muted(true));
        let seen: Vec<Event> = link.events().collect();
        assert_eq!(seen, vec![Event::Applied { id, error: Some(MISSING.into()) }]);
        assert!(!link.running());
    }
}
