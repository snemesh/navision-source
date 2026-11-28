// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The compositor's end of `nova-trayd`: starts the service, keeps the icons
//! it tells of, passes on clicks and menu requests. Reading the service and
//! checking its greeting is [`nova_child::Link`]'s; whether and when to
//! start the service again after it is lost is the caller's call.

use crate::{
    item::Item,
    menu::Menu,
    wire::{Message, Request, PROTOCOL},
};
use nova_child::{Program, Protocol, Started};
use std::{collections::VecDeque, fs::File};

pub use nova_child::Watch;

/// Icon size until the caller says otherwise.
const DEFAULT_PX: u32 = 36;

/// The protocol of `nova-trayd`.
pub struct Trayd;

impl Protocol for Trayd {
    type Message = Message;
    const SERVICE: &'static str = "nova-trayd";
    const TOPIC: &'static str = "tray";
    const VERSION: u32 = PROTOCOL;
    /// An icon of 128² pixels is ~90 KB of base64.
    const MAX_LINE: usize = 4 << 20;
    const READ_BUDGET: usize = 512 << 10;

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
    /// What [`Link::items`] shows changed.
    Changed,
    /// The menu of `id`, opened or changed while open.
    Menu { id: u64, menu: Menu },
    MenuFailed { id: u64, error: String },
    /// The service went away on its own (crashed, or broke the protocol):
    /// its icons are gone.
    Lost,
}

pub struct Link {
    link: nova_child::Link<Trayd>,
    /// By id, which is the order the programs came in.
    items: Vec<Item>,
    icon_px: u32,
    /// What symbolic icons are drawn in.
    ink: Option<[u8; 3]>,
    events: VecDeque<Event>,
}

impl Link {
    /// `watch` hands each new service's pipe to the event loop; false means
    /// it could not, and the service is given up.
    pub fn new(program: Program, watch: impl FnMut(Watch) -> bool + 'static) -> Self {
        Self { link: nova_child::Link::new(program, watch), items: Vec::new(), icon_px: DEFAULT_PX, ink: None, events: VecDeque::new() }
    }

    /// The programs in the tray, in the order they came, the passive ones too.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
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
                self.send(&Request::Configure { icon_px: self.icon_px, ink: self.ink });
                true
            }
            Ok(Started::Already) => true,
            Err(_) => false,
        }
    }

    /// Stops the service; its icons go.
    pub fn stop(&mut self) {
        if self.link.stop(false) {
            self.lose(false);
        }
    }

    /// Icons are wanted `px` pixels square from now on, symbolic ones in `ink`.
    pub fn configure(&mut self, px: u32, ink: Option<[u8; 3]>) {
        let px = px.clamp(8, 256);
        if (px, ink) != (self.icon_px, self.ink) {
            (self.icon_px, self.ink) = (px, ink);
            self.send(&Request::Configure { icon_px: px, ink });
        }
    }

    pub fn icon_px(&self) -> u32 {
        self.icon_px
    }

    /// Passes a request on; false when no service reads it.
    pub fn send(&self, request: &Request) -> bool {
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
        for message in pump.messages {
            self.message(message);
        }
        if pump.lost.is_some() {
            self.lose(true);
        }
        pump.keep
    }

    fn message(&mut self, message: Message) {
        match message {
            Message::Hello { .. } => {}
            Message::Item { mut item } => {
                if item.icon.as_ref().is_some_and(|p| !p.valid()) {
                    item.icon = None;
                }
                match self.items.binary_search_by_key(&item.id, |i| i.id) {
                    Ok(at) if self.items[at] == item => return,
                    Ok(at) => self.items[at] = item,
                    Err(at) => self.items.insert(at, item),
                }
                self.events.push_back(Event::Changed);
            }
            Message::Gone { id } => {
                if let Ok(at) = self.items.binary_search_by_key(&id, |i| i.id) {
                    self.items.remove(at);
                    self.events.push_back(Event::Changed);
                }
            }
            Message::Menu { id, menu } => self.events.push_back(Event::Menu { id, menu }),
            Message::MenuFailed { id, error } => self.events.push_back(Event::MenuFailed { id, error }),
        }
    }

    /// The service is gone or given up: its icons go with it.
    fn lose(&mut self, failed: bool) {
        if !self.items.is_empty() {
            self.items.clear();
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
    use crate::item::Status;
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

        fn pump(&mut self) -> Vec<Event> {
            let watch = self.pipes.borrow().last().map(|w| (w.generation, w.lines.try_clone().unwrap()));
            if let Some((generation, pipe)) = watch {
                self.link.readable(generation, &pipe);
            }
            std::thread::sleep(Duration::from_millis(5));
            self.link.events().collect()
        }

        fn until(&mut self, done: impl Fn(&[Event], &Link) -> bool) -> Vec<Event> {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut seen = Vec::new();
            while !done(&seen, &self.link) {
                assert!(Instant::now() < deadline, "gave up waiting; saw {seen:?}");
                seen.extend(self.pump());
            }
            seen
        }
    }

    const HELLO: &str = r#"echo '{"kind":"hello","protocol":1}'"#;

    #[test]
    fn icons_come_change_and_go() {
        // Echoes the configure it is sent first as proof, then tells of two
        // icons, changes one, takes the other away.
        let script = format!(
            r#"{HELLO}; read conf; case "$conf" in *'"icon_px":36'*) ;; *) exit 9;; esac
            echo '{{"kind":"item","item":{{"id":2,"title":"B"}}}}'
            echo '{{"kind":"item","item":{{"id":1,"title":"A","icon":{{"size":1,"rgba":"AQIDBA=="}}}}}}'
            echo '{{"kind":"item","item":{{"id":2,"title":"B","status":"passive"}}}}'
            echo '{{"kind":"item","item":{{"id":2,"title":"B","status":"passive"}}}}'
            read go; echo '{{"kind":"gone","id":1}}'; exec sleep 30"#
        );
        let mut rig = Rig::new(&script);
        assert!(rig.link.start());
        let seen = rig.until(|_, l| l.item(2).is_some_and(|i| i.status == Status::Passive));
        assert_eq!(seen.iter().filter(|e| **e == Event::Changed).count(), 3, "the same line twice is one change");
        assert_eq!(rig.link.items().iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2], "in the order they came");
        assert_eq!(rig.link.item(1).unwrap().icon.as_ref().unwrap().rgba, [1, 2, 3, 4]);
        rig.link.send(&Request::OpenMenu { id: 1 });
        rig.until(|_, l| l.item(1).is_none());
        assert_eq!(rig.link.items().len(), 1);
    }

    #[test]
    fn menus_are_passed_on() {
        let script = format!(r#"{HELLO}; read conf; echo '{{"kind":"menu","id":4,"menu":{{"revision":2,"items":[{{"id":1,"label":"Открыть"}}]}}}}'; echo '{{"kind":"menu_failed","id":5,"error":"no"}}'; exec sleep 30"#);
        let mut rig = Rig::new(&script);
        rig.link.start();
        let seen = rig.until(|e, _| e.iter().any(|e| matches!(e, Event::MenuFailed { .. })));
        let Some(Event::Menu { id: 4, menu }) = seen.first() else { panic!("{seen:?}") };
        assert_eq!(menu.items[0].label, "Открыть");
    }

    #[test]
    fn a_dying_service_takes_its_icons() {
        let script = format!(r#"{HELLO}; echo '{{"kind":"item","item":{{"id":1}}}}'; read conf; read more; exit 3"#);
        let mut rig = Rig::new(&script);
        rig.link.start();
        rig.until(|_, l| !l.items().is_empty());
        rig.link.configure(48, None);
        let seen = rig.until(|e, _| e.contains(&Event::Lost));
        assert!(seen.contains(&Event::Changed) && rig.link.items().is_empty());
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
        assert!(!rig.link.send(&Request::OpenMenu { id: 1 }), "nobody reads");
        let mut missing = Link::new(Program { path: "/nonexistent/nova-trayd".into(), args: Vec::new() }, |_| true);
        assert!(!missing.start());
    }
}
