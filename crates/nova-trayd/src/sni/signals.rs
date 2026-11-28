// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The bus's signals for the host: a thread that sleeps on the connection
//! and hands over, as [`Event`]s, those the host's match rules asked for —
//! items changing, menus changing, programs leaving, the watcher of
//! someone else listing items. Nothing comes unless a rule wants it.

use crate::{event::Event, watcher::object as watcher};
use zbus::{
    blocking::{Connection, MessageIterator},
    message::{Message, Type},
};
use std::sync::mpsc::Sender;

/// Starts the thread; it ends with the connection or the host.
pub fn spawn(conn: &Connection, events: Sender<Event>) -> std::io::Result<()> {
    let messages = MessageIterator::from(conn);
    let own = conn.unique_name().map(|n| n.to_string()).unwrap_or_default();
    std::thread::Builder::new().name("bus signals".into()).spawn(move || {
        for message in messages {
            let Ok(message) = message else { break };
            if let Some(event) = classify(&message, &own) {
                if events.send(event).is_err() {
                    break;
                }
            }
        }
    })?;
    Ok(())
}

/// The event a message stands for, if any; `own` is this service's unique
/// name, whose own signals are not news to it.
pub fn classify(message: &Message, own: &str) -> Option<Event> {
    if message.message_type() != Type::Signal {
        return None;
    }
    let header = message.header();
    let iface = header.interface()?.as_str();
    let member = header.member()?.as_str();
    let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
    let path = header.path().map(|p| p.to_string()).unwrap_or_default();
    match (iface, member) {
        ("org.freedesktop.DBus", "NameOwnerChanged") => {
            let (name, _old, new_owner) = message.body().deserialize::<(String, String, String)>().ok()?;
            Some(Event::OwnerChanged { name, new_owner })
        }
        ("org.kde.StatusNotifierItem", _) => Some(Event::ItemChanged { sender, path }),
        ("com.canonical.dbusmenu", "LayoutUpdated" | "ItemsPropertiesUpdated") => Some(Event::MenuChanged { sender, path }),
        (watcher::INTERFACE, "StatusNotifierItemRegistered" | "StatusNotifierItemUnregistered") if sender != own => {
            let service = message.body().deserialize::<String>().ok()?;
            Some(if member == "StatusNotifierItemRegistered" { Event::WatcherRegistered(service) } else { Event::WatcherUnregistered(service) })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal<B: serde::Serialize + zbus::zvariant::DynamicType>(path: &str, iface: &str, member: &str, sender: &str, body: &B) -> Message {
        Message::signal(path, iface, member).unwrap().sender(sender).unwrap().build(body).unwrap()
    }

    #[test]
    fn signals_become_events() {
        let left = signal("/org/freedesktop/DBus", "org.freedesktop.DBus", "NameOwnerChanged", "org.freedesktop.DBus", &(":1.5", ":1.5", ""));
        assert_eq!(classify(&left, ":1.1"), Some(Event::OwnerChanged { name: ":1.5".into(), new_owner: String::new() }));
        let status = signal("/StatusNotifierItem", "org.kde.StatusNotifierItem", "NewStatus", ":1.5", &("NeedsAttention",));
        assert_eq!(classify(&status, ":1.1"), Some(Event::ItemChanged { sender: ":1.5".into(), path: "/StatusNotifierItem".into() }));
        let layout = signal("/MenuBar", "com.canonical.dbusmenu", "LayoutUpdated", ":1.5", &(3u32, 0i32));
        assert_eq!(classify(&layout, ":1.1"), Some(Event::MenuChanged { sender: ":1.5".into(), path: "/MenuBar".into() }));
        let activation = signal("/MenuBar", "com.canonical.dbusmenu", "ItemActivationRequested", ":1.5", &(3i32, 0u32));
        assert_eq!(classify(&activation, ":1.1"), None);
        let listed = signal(watcher::PATH, watcher::INTERFACE, "StatusNotifierItemRegistered", ":1.2", &(":1.5/StatusNotifierItem",));
        assert_eq!(classify(&listed, ":1.1"), Some(Event::WatcherRegistered(":1.5/StatusNotifierItem".into())));
        assert_eq!(classify(&listed, ":1.2"), None, "its own signals are no news");
        let call = Message::method_call("/x", "Ping").unwrap().build(&()).unwrap();
        assert_eq!(classify(&call, ":1.1"), None);
    }
}
