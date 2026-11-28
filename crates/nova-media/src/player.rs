// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A player as the compositor gets it from `nova-mediad`: whose it is, what
//! plays and how far along, what it lets do. Its cover comes apart
//! ([`Art`]), already decoded, and only when it changes.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// MPRIS `PlaybackStatus`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl Status {
    /// The MPRIS string; anything unknown is taken as stopped.
    pub fn parse(s: &str) -> Self {
        match s {
            "Playing" => Self::Playing,
            "Paused" => Self::Paused,
            _ => Self::Stopped,
        }
    }
}

/// How the user rated the track: YouTube Music's 👍 and 👎.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    #[default]
    Indifferent,
    Like,
    Dislike,
}

/// What the player lets be done (MPRIS `Can*`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Can {
    pub play: bool,
    pub pause: bool,
    pub next: bool,
    pub previous: bool,
    pub seek: bool,
    /// Its window comes forward (`Raise`).
    pub raise: bool,
    /// Its volume may be set.
    pub volume: bool,
}

/// One player of the session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Player {
    /// Given by the service, never reused while it runs.
    pub id: u64,
    /// Its bus name, `org.mpris.MediaPlayer2.…`.
    #[serde(default)]
    pub bus: String,
    /// How it calls itself (`Identity`): «YouTube Music», «Firefox».
    #[serde(default)]
    pub name: String,
    /// Its .desktop file's name without `.desktop` (`DesktopEntry`).
    #[serde(default)]
    pub desktop: String,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub title: String,
    /// The artists, joined by commas.
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    /// Microseconds; 0 when unknown (a stream).
    #[serde(default)]
    pub length: i64,
    /// Microseconds, as read when this was sent.
    #[serde(default)]
    pub position: i64,
    /// How fast it plays: 1 is normal.
    #[serde(default = "one")]
    pub rate: f64,
    /// 0 to 1, when the player tells it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(default)]
    pub can: Can,
    /// The track's rating, when the player takes ratings (MPRIS has none:
    /// YouTube Music's own API); `None` when it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<Rating>,
}

fn one() -> f64 {
    1.0
}

impl Player {
    pub fn playing(&self) -> bool {
        self.status == Status::Playing
    }

    /// Something to show: a track, or at least a player that plays.
    pub fn has_track(&self) -> bool {
        !self.title.is_empty() || self.playing()
    }

    /// The title, else the player's name.
    pub fn heading(&self) -> &str {
        if self.title.is_empty() { &self.name } else { &self.title }
    }

    /// Play and pause can be pressed: whichever applies now.
    pub fn can_toggle(&self) -> bool {
        if self.playing() { self.can.pause } else { self.can.play }
    }
}

/// A square picture `size` pixels wide, premultiplied RGBA rows. On the
/// wire the pixels are base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pixels {
    pub size: u32,
    #[serde(serialize_with = "to_base64", deserialize_with = "from_base64")]
    pub rgba: Vec<u8>,
}

impl Pixels {
    /// `None` when `rgba` does not hold `size`² pixels.
    pub fn new(size: u32, rgba: Vec<u8>) -> Option<Self> {
        let px = Self { size, rgba };
        px.valid().then_some(px)
    }

    pub fn valid(&self) -> bool {
        self.size > 0 && self.rgba.len() == self.size as usize * self.size as usize * 4
    }
}

/// How round a cover's corners are, as a part of its side: the popover's
/// (16 px of 300: concentric with the popover's 26 less its 10 of padding)
/// and the bar's (5 of 20). The service cuts them, as the compositor draws
/// pictures square.
pub const LARGE_ROUND: f32 = 16.0 / 300.0;
pub const SMALL_ROUND: f32 = 5.0 / 20.0;

/// A player's cover: large for the popover, small for the bar, its corners
/// rounded ([`LARGE_ROUND`], [`SMALL_ROUND`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Art {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large: Option<Pixels>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub small: Option<Pixels>,
}

fn to_base64<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&STANDARD.encode(bytes))
}

fn from_base64<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(d)?;
    STANDARD.decode(text).map_err(serde::de::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_reads_what_it_can_show_and_do() {
        let mut p = Player { name: "YouTube Music".into(), can: Can { play: true, ..Default::default() }, ..Default::default() };
        assert!(!p.has_track(), "a player that has played nothing shows nothing");
        assert_eq!(p.heading(), "YouTube Music");
        assert!(p.can_toggle(), "stopped: play is what the button does");
        p.status = Status::Playing;
        assert!(p.has_track() && !p.can_toggle(), "playing: pause is, and it cannot pause");
        p.title = "Numb".into();
        assert_eq!(p.heading(), "Numb");
        assert_eq!(Status::parse("Paused"), Status::Paused);
        assert_eq!(Status::parse("weird"), Status::Stopped);
    }

    #[test]
    fn old_and_new_lines_are_read() {
        let p: Player = serde_json::from_str(r#"{"id":3,"title":"Numb","future":1}"#).unwrap();
        assert_eq!((p.id, p.rate, p.status), (3, 1.0, Status::Stopped), "missing fields take defaults, unknown ones are ignored");
        assert!(Pixels::new(2, vec![0; 15]).is_none());
        let art = Art { large: Pixels::new(1, vec![1, 2, 3, 4]), small: None };
        let line = serde_json::to_string(&art).unwrap();
        assert_eq!(line, r#"{"large":{"size":1,"rgba":"AQIDBA=="}}"#);
        assert_eq!(serde_json::from_str::<Art>(&line).unwrap(), art);
    }
}
