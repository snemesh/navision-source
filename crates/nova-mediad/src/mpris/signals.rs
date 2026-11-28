// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The bus's signals for the service: three match rules — player names
//! changing hands, a player's properties changing, a player seeking — and
//! a thread that sleeps on the connection and hands them over as
//! [`Event`]s. Nothing else comes, and nothing comes while nothing plays.

use super::{PATH, PLAYER, PREFIX};
use crate::event::Event;
use std::sync::mpsc::Sender;
use zbus::{
    blocking::{Connection, MessageIterator},
    message::{Message, Type},
};

/// What the service listens to.
pub fn rules() -> [String; 3] {
    let prefix = PREFIX.trim_end_matches('.');
    [
        format!("type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='{prefix}'"),
        format!("type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='{PATH}'"),
        format!("type='signal',interface='{PLAYER}',member='Seeked',path='{PATH}'"),
    ]
}

/// Starts the thread; it ends with the connection or the service.
pub fn spawn(conn: &Connection, events: Sender<Event>) -> std::io::Result<()> {
    let messages = MessageIterator::from(conn);
    std::thread::Builder::new().name("bus signals".into()).spawn(move || {
        for message in messages {
            let Ok(message) = message else { break };
            if let Some(event) = classify(&message) {
                if events.send(event).is_err() {
                    break;
                }
            }
        }
    })?;
    Ok(())
}

/// The event a message stands for, if any.
pub fn classify(message: &Message) -> Option<Event> {
    if message.message_type() != Type::Signal {
        return None;
    }
    let header = message.header();
    let iface = header.interface()?.as_str();
    let member = header.member()?.as_str();
    let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
    let path = header.path().map(|p| p.as_str()).unwrap_or_default();
    match (iface, member) {
        ("org.freedesktop.DBus", "NameOwnerChanged") => {
            let (name, _old, owner) = message.body().deserialize::<(String, String, String)>().ok()?;
            name.starts_with(PREFIX).then_some(Event::Owner { name, owner })
        }
        ("org.freedesktop.DBus.Properties", "PropertiesChanged") if path == PATH => {
            // Only the root's and the player's own properties.
            let (iface, ..) = message.body().deserialize::<(String, std::collections::HashMap<String, zbus::zvariant::OwnedValue>, Vec<String>)>().ok()?;
            iface.starts_with("org.mpris.MediaPlayer2").then_some(Event::Changed { sender })
        }
        (PLAYER, "Seeked") if path == PATH => {
            let (position,) = message.body().deserialize::<(i64,)>().ok()?;
            Some(Event::Seeked { sender, position })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedValue, Value};

    fn signal<B: serde::Serialize + zbus::zvariant::DynamicType>(path: &str, iface: &str, member: &str, sender: &str, body: &B) -> Message {
        Message::signal(path, iface, member).unwrap().sender(sender).unwrap().build(body).unwrap()
    }

    #[test]
    fn signals_become_events() {
        let came = signal("/org/freedesktop/DBus", "org.freedesktop.DBus", "NameOwnerChanged", "org.freedesktop.DBus", &("org.mpris.MediaPlayer2.youtube", "", ":1.9"));
        assert_eq!(classify(&came), Some(Event::Owner { name: "org.mpris.MediaPlayer2.youtube".into(), owner: ":1.9".into() }));
        let other = signal("/org/freedesktop/DBus", "org.freedesktop.DBus", "NameOwnerChanged", "org.freedesktop.DBus", &("org.mpris.MediaPlayer2Extra", "", ":1.9"));
        assert_eq!(classify(&other), None, "a name that only starts alike");
        let changed: HashMap<String, OwnedValue> = HashMap::from([("PlaybackStatus".into(), Value::from("Paused").try_to_owned().unwrap())]);
        let props = signal(PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", ":1.9", &(PLAYER, changed.clone(), Vec::<String>::new()));
        assert_eq!(classify(&props), Some(Event::Changed { sender: ":1.9".into() }));
        let foreign = signal(PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", ":1.9", &("org.example.Other", changed, Vec::<String>::new()));
        assert_eq!(classify(&foreign), None);
        let seeked = signal(PATH, PLAYER, "Seeked", ":1.9", &(5_000_000i64,));
        assert_eq!(classify(&seeked), Some(Event::Seeked { sender: ":1.9".into(), position: 5_000_000 }));
        let call = Message::method_call(PATH, "Play").unwrap().build(&()).unwrap();
        assert_eq!(classify(&call), None);
    }

    #[test]
    fn rules_read_as_the_bus_wants_them() {
        for rule in rules() {
            assert!(zbus::MatchRule::try_from(rule.as_str()).is_ok(), "{rule}");
        }
    }
}
