// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Music as agents see and use it: the players of the session
//! ([`MediaInfo`]) and what can be done to one ([`MediaAct`]) — the same
//! buttons the top bar's music capsule has.

use serde::{Deserialize, Serialize};

/// A player as `nova-mediad` reads it over MPRIS.
pub use nova_media::{Can as MediaCan, Player as MediaPlayer, Rating as MediaRating, Status as MediaStatus};

/// One player of the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    /// Its position is where it is now, not when it was read.
    #[serde(flatten)]
    pub player: MediaPlayer,
    /// The top bar shows this one; acts without a player go to it.
    #[serde(default)]
    pub shown: bool,
}

/// What [`crate::Request::MediaAction`] does to a player.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum MediaAct {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    /// Move by `seconds`, back when negative.
    Seek { seconds: f64 },
    /// Go to `seconds` into the track.
    SetPosition { seconds: f64 },
    /// The player's own volume, 0 to 100 %.
    Volume { percent: u8 },
    /// Bring its window forward.
    Open,
    /// Show it in the top bar from now on.
    Pick,
    /// 👍 and 👎, for a player that takes ratings (`rating` is set): on the
    /// rating given, they take it back.
    Like,
    Dislike,
}

/// The player `key` names: its id, else words of its name, track, artist or
/// bus name (any case). An error says what there is.
pub fn find_player<'a>(players: &'a [MediaInfo], key: &str) -> Result<&'a MediaInfo, String> {
    if let Some(p) = key.parse::<u64>().ok().and_then(|id| players.iter().find(|p| p.player.id == id)) {
        return Ok(p);
    }
    let words = key.to_lowercase();
    let found: Vec<&MediaInfo> = players
        .iter()
        .filter(|p| [&p.player.name, &p.player.title, &p.player.artist, &p.player.bus, &p.player.desktop].iter().any(|s| s.to_lowercase().contains(&words)))
        .collect();
    match found.as_slice() {
        [one] => Ok(one),
        [] if players.is_empty() => Err("no player is running".into()),
        [] => Err(format!("no player «{key}»; there are: {}", list(players.iter()))),
        many => Err(format!("«{key}» names several players: {}", list(many.iter().copied()))),
    }
}

fn list<'a>(players: impl Iterator<Item = &'a MediaInfo>) -> String {
    players.map(|p| format!("{} {}", p.player.id, if p.player.name.is_empty() { &p.player.bus } else { &p.player.name })).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: u64, name: &str, title: &str) -> MediaInfo {
        MediaInfo { player: MediaPlayer { id, name: name.into(), title: title.into(), ..Default::default() }, shown: id == 1 }
    }

    #[test]
    fn players_are_found_by_id_or_words() {
        let players = [info(1, "YouTube Music", "Numb"), info(2, "Firefox", "Видео")];
        assert_eq!(find_player(&players, "2").unwrap().player.id, 2);
        assert_eq!(find_player(&players, "youtube").unwrap().player.id, 1);
        assert_eq!(find_player(&players, "numb").unwrap().player.id, 1);
        assert!(find_player(&players, "spotify").unwrap_err().contains("1 YouTube Music, 2 Firefox"));
        assert!(find_player(&[], "x").unwrap_err().contains("no player"));
    }

    #[test]
    fn lines_read_flat() {
        let line = serde_json::to_string(&info(1, "YouTube Music", "Numb")).unwrap();
        assert!(line.contains(r#""title":"Numb""#) && line.contains(r#""shown":true"#), "{line}");
        assert_eq!(serde_json::from_str::<MediaInfo>(&line).unwrap(), info(1, "YouTube Music", "Numb"));
        assert_eq!(serde_json::to_string(&MediaAct::Seek { seconds: -10.0 }).unwrap(), r#"{"do":"seek","seconds":-10.0}"#);
        assert_eq!(serde_json::from_str::<MediaAct>(r#"{"do":"volume","percent":40}"#).unwrap(), MediaAct::Volume { percent: 40 });
    }
}
