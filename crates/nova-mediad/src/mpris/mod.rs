// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! MPRIS on the session bus as a [`Source`]: every
//! `org.mpris.MediaPlayer2.*` name is a player; its properties are read
//! whole ([`props`]) when it tells of a change ([`signals`]); acts are its
//! methods, and its volume a property set. Calls give up after [`TIMEOUT`],
//! so a hung player cannot stall the others.

pub mod props;
pub mod signals;

use crate::media::source::{Read, Source};
use nova_media::Act;
use props::Props;
use std::time::Duration;
use zbus::{
    blocking::{connection, Connection},
    zvariant::{ObjectPath, Value},
};

/// Where players live and what they speak.
pub const PREFIX: &str = "org.mpris.MediaPlayer2.";
pub const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
pub const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";

/// How long a call may take before it is given up.
pub const TIMEOUT: Duration = Duration::from_secs(3);

/// The session bus with the call timeout.
pub fn connect() -> zbus::Result<Connection> {
    connection::Builder::session()?.method_timeout(TIMEOUT).build()
}

pub struct Mpris {
    conn: Connection,
}

impl Mpris {
    /// Players on `conn`; their signals start coming (see [`signals::rules`]).
    pub fn new(conn: Connection) -> Self {
        let mpris = Self { conn };
        for rule in signals::rules() {
            if let Err(err) = mpris.call(DBUS, DBUS_PATH, DBUS, "AddMatch", &(rule.as_str(),)) {
                tracing::warn!(rule, %err, "cannot add a match rule");
            }
        }
        mpris
    }

    fn call<B>(&self, dest: &str, path: &str, iface: &str, method: &str, body: &B) -> Result<zbus::Message, String>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.conn.call_method(Some(dest), path, Some(iface), method, body).map_err(|e| e.to_string())
    }

    fn all(&self, name: &str, iface: &str) -> Result<Props, String> {
        self.call(name, PATH, PROPERTIES, "GetAll", &(iface,))?.body().deserialize::<Props>().map_err(|e| e.to_string())
    }
}

impl Source for Mpris {
    fn names(&mut self) -> Result<Vec<String>, String> {
        let names = self.call(DBUS, DBUS_PATH, DBUS, "ListNames", &())?.body().deserialize::<Vec<String>>().map_err(|e| e.to_string())?;
        Ok(names.into_iter().filter(|n| n.starts_with(PREFIX)).collect())
    }

    fn owner(&mut self, name: &str) -> Option<String> {
        self.call(DBUS, DBUS_PATH, DBUS, "GetNameOwner", &(name,)).ok()?.body().deserialize::<String>().ok()
    }

    fn read(&mut self, name: &str) -> Result<Read, String> {
        // A player without the root's properties still plays.
        let root = self.all(name, ROOT).unwrap_or_default();
        Ok(props::read(&root, &self.all(name, PLAYER)?))
    }

    fn act(&mut self, name: &str, track: &str, act: Act) -> Result<(), String> {
        let method = |m: &str| self.call(name, PATH, PLAYER, m, &()).map(drop);
        match act {
            Act::PlayPause => method("PlayPause"),
            Act::Play => method("Play"),
            Act::Pause => method("Pause"),
            Act::Stop => method("Stop"),
            Act::Next => method("Next"),
            Act::Previous => method("Previous"),
            Act::Seek { offset } => self.call(name, PATH, PLAYER, "Seek", &(offset,)).map(drop),
            Act::SetPosition { position } => {
                let track = ObjectPath::try_from(track).map_err(|_| "у трека нет id: перемотка невозможна".to_string())?;
                self.call(name, PATH, PLAYER, "SetPosition", &(track, position.max(0))).map(drop)
            }
            Act::Volume { volume } => self.call(name, PATH, PROPERTIES, "Set", &(PLAYER, "Volume", Value::F64(volume.clamp(0.0, 1.0)))).map(drop),
            Act::Raise => self.call(name, PATH, ROOT, "Raise", &()).map(drop),
            // MPRIS has no ratings: they go to the player's own API (`crate::rating`).
            Act::Like | Act::Dislike => Err("в MPRIS нет оценок".into()),
        }
    }
}
