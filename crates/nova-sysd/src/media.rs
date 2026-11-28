// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The media player over MPRIS on the session bus: which player the keys
//! ⏮ ⏯ ⏭ steer, what it plays, and the keys' wishes sent to it. A player
//! that plays is steered; when none does, the one steered last, else the
//! first there is. Players tell their changes, so nothing here polls.

use crate::{
    dbus::{self, Props},
    source::{Poke, Source, Update},
};
use nova_system::{Change, Domain, Media, Part};
use zbus::{blocking::Connection, message::Type, zvariant::Value, MatchRule};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

/// One player on the bus.
#[derive(Debug, Clone, PartialEq)]
struct Player {
    /// Its bus name: where the keys go.
    name: String,
    media: Media,
}

pub struct Mpris {
    bus: Option<Connection>,
    /// The bus name of the player the keys steered or that played last.
    chosen: Option<String>,
}

impl Mpris {
    pub fn new(bus: Option<Connection>) -> Self {
        Self { bus, chosen: None }
    }

    fn players(&self, conn: &Connection) -> Vec<Player> {
        let names: Vec<String> = dbus::call(conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames", &()).unwrap_or_default();
        let mut found: Vec<Player> = names.into_iter().filter(|n| n.starts_with(PREFIX)).filter_map(|name| player(conn, name)).collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found
    }

    /// The player the keys steer now, chosen afresh.
    fn choose(&mut self, conn: &Connection) -> Option<Player> {
        let players = self.players(conn);
        let at = choose(&players, self.chosen.as_deref())?;
        let player = players.into_iter().nth(at)?;
        self.chosen = Some(player.name.clone());
        Some(player)
    }
}

/// Which of `players` the keys steer: one that plays (the last steered among
/// several), else the last steered, else the first.
fn choose(players: &[Player], last: Option<&str>) -> Option<usize> {
    let is_last = |p: &Player| Some(p.name.as_str()) == last;
    players
        .iter()
        .position(|p| p.media.playing && is_last(p))
        .or_else(|| players.iter().position(|p| p.media.playing))
        .or_else(|| players.iter().position(is_last))
        .or((!players.is_empty()).then_some(0))
}

/// What player `name` says of itself; `None` when it does not answer.
fn player(conn: &Connection, name: String) -> Option<Player> {
    let mut props = dbus::props(conn, &name, PATH, PLAYER).ok()?;
    let identity = dbus::props(conn, &name, PATH, ROOT).ok().and_then(|mut p| dbus::take::<String>(&mut p, "Identity")).unwrap_or_default();
    let status = dbus::take::<String>(&mut props, "PlaybackStatus").unwrap_or_default();
    let (title, artist) = metadata(&mut props);
    let player = if identity.is_empty() { name.trim_start_matches(PREFIX).split('.').next().unwrap_or_default().to_owned() } else { identity };
    Some(Player { name, media: Media { player, title, artist, playing: status == "Playing" } })
}

/// The track's title and artists out of `Metadata`.
fn metadata(props: &mut Props) -> (String, String) {
    let Some(meta) = props.remove("Metadata") else { return Default::default() };
    let Value::Dict(dict) = &*meta else { return Default::default() };
    let field = |key: &str| dict.get::<&str, Value>(&key).ok().flatten().map(|v| text(&v)).unwrap_or_default();
    (field("xesam:title"), field("xesam:artist"))
}

/// A string, or strings joined (`xesam:artist` is a list), through variants.
fn text(value: &Value) -> String {
    match value {
        Value::Str(s) => s.to_string(),
        Value::Value(inner) => text(inner),
        Value::Array(items) => items.iter().map(text).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

impl Source for Mpris {
    fn domain(&self) -> Domain {
        Domain::Media
    }

    fn read(&mut self) -> Update {
        let Some(conn) = self.bus.clone() else { return Update::Media(Part::Missing) };
        Update::Media(Part::Ready(self.choose(&conn).map(|p| p.media).unwrap_or_default()))
    }

    fn watch(&mut self, poke: Poke) {
        let Some(conn) = &self.bus else { return };
        let rules = || -> zbus::Result<[MatchRule<'static>; 2]> {
            Ok([
                MatchRule::builder().msg_type(Type::Signal).interface("org.freedesktop.DBus.Properties")?.member("PropertiesChanged")?.path(PATH)?.build(),
                MatchRule::builder()
                    .msg_type(Type::Signal)
                    .sender("org.freedesktop.DBus")?
                    .interface("org.freedesktop.DBus")?
                    .member("NameOwnerChanged")?
                    .arg0ns(ROOT)?
                    .build(),
            ])
        };
        match rules() {
            Ok(rules) => {
                for rule in rules {
                    dbus::watch_rule(conn, rule, poke.clone(), "mpris");
                }
            }
            Err(err) => tracing::warn!(%err, "cannot watch media players"),
        }
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        let Change::Media(key) = change else { return Err(format!("{change:?} is not the player's")) };
        let Some(conn) = self.bus.clone() else { return Err("нет шины сессии".into()) };
        // Nothing to steer: the state says so, it is no failure.
        let Some(player) = self.choose(&conn) else { return Ok(None) };
        conn.call_method(Some(player.name.as_str()), PATH, Some(PLAYER), key.method(), &()).map_err(|e| e.to_string())?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, playing: bool) -> Player {
        Player { name: name.into(), media: Media { player: name.into(), playing, ..Default::default() } }
    }

    #[test]
    fn the_keys_steer_what_plays_then_what_they_steered() {
        let players = [p("a", false), p("b", true), p("c", true)];
        assert_eq!(choose(&players, None), Some(1), "the first that plays");
        assert_eq!(choose(&players, Some("org.mpris.MediaPlayer2.c")), Some(1), "an unknown name changes nothing");
        assert_eq!(choose(&players, Some("c")), Some(2), "of two playing, the one steered last");
        let paused = [p("a", false), p("b", false)];
        assert_eq!(choose(&paused, Some("b")), Some(1), "paused: the one steered last, so ⏯ resumes it");
        assert_eq!(choose(&paused, None), Some(0));
        assert_eq!(choose(&[], Some("b")), None);
    }

    #[test]
    fn artists_join_and_variants_unwrap() {
        let artists = Value::new(vec!["Аврора", "Nova Ensemble"]);
        assert_eq!(text(&Value::Value(Box::new(artists))), "Аврора, Nova Ensemble");
        assert_eq!(text(&Value::from("Lumen")), "Lumen");
        assert_eq!(text(&Value::from(3u32)), "");
    }
}
