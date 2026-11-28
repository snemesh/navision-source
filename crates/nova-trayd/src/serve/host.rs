// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The host thread's handling of events: registrations into the watcher's
//! book and the tray, programs leaving, changes read again, requests passed
//! to the tray. When another watcher already runs, this service is only a
//! host of it, and takes the watcher's place when it goes.

use crate::{
    tray::Tray,
    event::Event,
    icon::Icons,
    sni::{bus, Sni},
    watcher::{object as watcher, parse_service, ItemKey, Registry},
};
use nova_tray::wire::Message;
use std::sync::{Arc, Mutex};
use zbus::{fdo::RequestNameFlags, zvariant::OwnedValue};

/// Whose watcher the items are registered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// This service is `org.kde.StatusNotifierWatcher`.
    Own,
    /// Another program is; this service is only a host.
    Foreign,
}

pub struct Host {
    tray: Tray<Sni, Icons>,
    book: Registry,
    /// The book's list, as the watcher object shows it.
    services: Arc<Mutex<Vec<String>>>,
    host_name: String,
    mode: Mode,
}

impl Host {
    pub fn new(tray: Tray<Sni, Icons>, services: Arc<Mutex<Vec<String>>>, host_name: String) -> Self {
        Self { tray, book: Registry::default(), services, host_name, mode: Mode::Foreign }
    }

    fn bus(&mut self) -> &mut bus::Bus {
        &mut self.tray.source_mut().bus
    }

    /// Becomes the watcher, or the host of the one already there.
    pub fn start(&mut self) -> Vec<Message> {
        if self.take_watcher() {
            return Vec::new();
        }
        tracing::info!("another StatusNotifierWatcher runs: serving as its host");
        self.mode = Mode::Foreign;
        self.bus().add_match(&bus::watcher_rule(watcher::NAME));
        self.bus().add_match(&bus::owner_rule(watcher::NAME));
        let host_name = self.host_name.clone();
        if let Err(err) = self.bus().call(watcher::NAME, watcher::PATH, watcher::INTERFACE, "RegisterStatusNotifierHost", &(host_name,)) {
            tracing::warn!(%err, "the other watcher did not take this host");
        }
        let listed = self
            .bus()
            .call(watcher::NAME, watcher::PATH, "org.freedesktop.DBus.Properties", "Get", &(watcher::INTERFACE, "RegisteredStatusNotifierItems"))
            .and_then(|r| r.body().deserialize::<OwnedValue>().map_err(|e| e.to_string()))
            .and_then(|v| Vec::<String>::try_from(v).map_err(|e| e.to_string()));
        match listed {
            Ok(services) => services.iter().flat_map(|s| self.register("", s)).collect(),
            Err(err) => {
                tracing::warn!(%err, "cannot read the other watcher's items");
                Vec::new()
            }
        }
    }

    /// Takes `org.kde.StatusNotifierWatcher` if no one has it.
    fn take_watcher(&mut self) -> bool {
        let flags = RequestNameFlags::DoNotQueue.into();
        match self.bus().conn.request_name_with_flags(watcher::NAME, flags) {
            Ok(_) => {
                tracing::info!("serving as the StatusNotifierWatcher");
                if self.mode == Mode::Foreign {
                    self.bus().remove_match(&bus::watcher_rule(watcher::NAME));
                    self.bus().remove_match(&bus::owner_rule(watcher::NAME));
                }
                self.mode = Mode::Own;
                self.publish();
                self.bus().emit(watcher::PATH, watcher::INTERFACE, "StatusNotifierHostRegistered", &());
                true
            }
            Err(zbus::Error::NameTaken) => false,
            Err(err) => {
                tracing::warn!(%err, "cannot ask for the watcher's name");
                false
            }
        }
    }

    /// Handles a batch of events; returns what to tell the compositor and
    /// whether the service is done. Changes of items are read once per
    /// batch, after everything else.
    pub fn handle(&mut self, batch: Vec<Event>) -> (Vec<Message>, bool) {
        let mut out = Vec::new();
        let mut done = false;
        let mut changed: Vec<ItemKey> = Vec::new();
        let mut menus: Vec<ItemKey> = Vec::new();
        for event in batch {
            match event {
                Event::Request(request) => out.extend(self.tray.request(request)),
                Event::InputClosed => done = true,
                Event::Register { sender, service } => out.extend(self.register(&sender, &service)),
                Event::HostRegistered => {
                    if self.mode == Mode::Own {
                        self.bus().emit(watcher::PATH, watcher::INTERFACE, "StatusNotifierHostRegistered", &());
                    }
                }
                Event::OwnerChanged { name, new_owner } if new_owner.is_empty() => {
                    if name == watcher::NAME && self.mode == Mode::Foreign {
                        self.take_watcher();
                    } else {
                        out.extend(self.owner_left(&name));
                    }
                }
                Event::OwnerChanged { .. } => {}
                Event::ItemChanged { sender, path } => {
                    let key = ItemKey { owner: sender, path };
                    if self.book.contains(&key) && !changed.contains(&key) {
                        changed.push(key);
                    }
                }
                Event::MenuChanged { sender, path } => {
                    if let Some(key) = self.tray.source().menu_owner(&sender, &path) {
                        if !menus.contains(&key) {
                            menus.push(key);
                        }
                    }
                }
                Event::WatcherRegistered(service) if self.mode == Mode::Foreign => out.extend(self.register("", &service)),
                Event::WatcherUnregistered(service) if self.mode == Mode::Foreign => {
                    if let Some((key, _)) = self.book.remove_service(&service) {
                        out.extend(self.forget(&key));
                    }
                }
                Event::WatcherRegistered(_) | Event::WatcherUnregistered(_) => {}
            }
        }
        for key in changed.iter().filter(|k| self.book.contains(k)) {
            out.extend(self.tray.refresh(key));
        }
        for key in &menus {
            out.extend(self.tray.menu_changed(key));
        }
        (out, done)
    }

    /// `RegisterStatusNotifierItem(service)` from `sender` (empty: listed by
    /// another watcher).
    fn register(&mut self, sender: &str, service: &str) -> Vec<Message> {
        let Some(target) = parse_service(service, sender) else {
            tracing::warn!(service, sender, "a registration that leads nowhere");
            return Vec::new();
        };
        let owner = match self.bus().owner(&target.name) {
            Ok(owner) => owner,
            Err(err) => {
                tracing::warn!(service, %err, "a registration of no one on the bus");
                return Vec::new();
            }
        };
        let key = ItemKey { owner: owner.clone(), path: target.path };
        let first_of_owner = !self.book.has_owner(&owner);
        if self.book.register(key.clone(), target.service.clone()) {
            if first_of_owner {
                self.bus().add_match(&bus::owner_rule(&owner));
                // Gone before its leaving was watched: it would never be noticed.
                if !self.bus().has_owner(&owner) {
                    return self.owner_left(&owner);
                }
            }
            tracing::info!(service = target.service, "a tray icon registered");
            self.publish();
            if self.mode == Mode::Own {
                self.bus().emit(watcher::PATH, watcher::INTERFACE, "StatusNotifierItemRegistered", &(target.service,));
            }
        }
        self.tray.refresh(&key)
    }

    /// `owner` left the bus with all its items.
    fn owner_left(&mut self, owner: &str) -> Vec<Message> {
        let gone = self.book.owner_left(owner);
        if gone.is_empty() {
            return Vec::new();
        }
        self.bus().remove_match(&bus::owner_rule(owner));
        self.publish();
        let mut out = Vec::new();
        for (key, service) in gone {
            tracing::info!(service, "a tray icon left");
            if self.mode == Mode::Own {
                self.bus().emit(watcher::PATH, watcher::INTERFACE, "StatusNotifierItemUnregistered", &(service,));
            }
            out.extend(self.tray.remove(&key));
        }
        out
    }

    /// An item taken out of the book by another watcher.
    fn forget(&mut self, key: &ItemKey) -> Vec<Message> {
        if !self.book.has_owner(&key.owner) {
            self.bus().remove_match(&bus::owner_rule(&key.owner));
        }
        self.publish();
        self.tray.remove(key)
    }

    fn publish(&self) {
        if let Ok(mut services) = self.services.lock() {
            *services = self.book.services();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        icon::{lookup::Lookup, Icons},
        sni::{bus::Bus, signals},
        watcher::object::WatcherObject,
    };
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
        sync::mpsc,
        time::{Duration, Instant},
    };
    use zbus::blocking::{connection, Connection};

    /// A bus of the test's own, gone with it.
    struct PrivateBus(Child, String);

    impl PrivateBus {
        fn start() -> Option<Self> {
            let mut child = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address=1"]).stdout(Stdio::piped()).spawn().ok()?;
            let mut address = String::new();
            BufReader::new(child.stdout.take()?).read_line(&mut address).ok()?;
            Some(Self(child, address.trim().to_owned()))
        }

        fn connect(&self) -> connection::Builder<'static> {
            connection::Builder::address(self.1.as_str()).unwrap()
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// An item as libappindicator makes one: at a path of its own.
    struct FakeItem;

    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl FakeItem {
        #[zbus(property)]
        fn id(&self) -> String {
            "fake".into()
        }
        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
            vec![(1, 1, vec![255, 255, 0, 0])]
        }
    }

    const ITEM_PATH: &str = "/org/ayatana/NotificationItem/fake";

    fn next(inbox: &mpsc::Receiver<Event>, wanted: impl Fn(&Event) -> bool) -> Event {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let left = deadline.checked_duration_since(Instant::now()).expect("no such event in time");
            let event = inbox.recv_timeout(left).expect("no such event in time");
            if wanted(&event) {
                return event;
            }
        }
    }

    #[test]
    fn an_item_registers_by_path_and_leaves_with_its_program() {
        let Some(private) = PrivateBus::start() else {
            eprintln!("no dbus-daemon: skipped");
            return;
        };
        let (events, inbox) = mpsc::channel();
        let services = Arc::new(Mutex::new(Vec::new()));
        // As the service connects: the watcher answers from the first message.
        let conn: Connection = bus::serving(private.connect(), watcher::PATH, WatcherObject::new(events.clone(), services.clone())).unwrap();
        signals::spawn(&conn, events).unwrap();
        let tray = Tray::new(Sni::new(Bus::new(conn)), Icons::new(Lookup::new(Vec::new(), Vec::new(), Vec::new())));
        let mut host = Host::new(tray, services.clone(), "org.kde.StatusNotifierHost-test".into());
        assert!(host.start().is_empty());
        assert_eq!(host.mode, Mode::Own);

        let item = bus::serving(private.connect(), ITEM_PATH, FakeItem).unwrap();
        let program = item.unique_name().unwrap().to_string();
        for _ in 0..2 {
            item.call_method(Some(watcher::NAME), watcher::PATH, Some(watcher::INTERFACE), "RegisterStatusNotifierItem", &(ITEM_PATH,)).unwrap();
        }
        let first = next(&inbox, |e| matches!(e, Event::Register { .. }));
        let (told, _) = host.handle(vec![first]);
        let [Message::Item { item: told }] = &told[..] else { panic!("{told:?}") };
        assert_eq!((told.id, told.app.as_str()), (1, "fake"));
        assert_eq!(told.icon.as_ref().map(|p| &p.rgba[..4]), Some(&[255, 0, 0, 255][..]));
        assert_eq!(*services.lock().unwrap(), [format!("{program}{ITEM_PATH}")]);
        let again = next(&inbox, |e| matches!(e, Event::Register { .. }));
        assert!(host.handle(vec![again]).0.is_empty(), "registering twice is one item");

        item.close().unwrap();
        let left = next(&inbox, |e| matches!(e, Event::OwnerChanged { name, .. } if *name == program));
        assert_eq!(host.handle(vec![left]).0, [Message::Gone { id: 1 }]);
        assert!(services.lock().unwrap().is_empty());
    }
}
