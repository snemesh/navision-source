// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The protocol between the compositor and `nova-mediad`: one JSON object
//! per line on the service's stdin (requests) and stdout (messages). The
//! service tells every player as soon as it knows it and every change
//! after — a position that only moved on as it plays is no change — and
//! its cover apart, once per new cover. New fields come with
//! `#[serde(default)]`, unknown ones are ignored, so either side may be newer.

use crate::player::{Art, Player};
use serde::{Deserialize, Serialize};

/// Bumped when a change would break an older peer.
pub const PROTOCOL: u32 = 1;

/// What a player is asked to do: the MPRIS methods and properties.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Act {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    /// Go to `position` microseconds into the track (`SetPosition`).
    SetPosition { position: i64 },
    /// Move by `offset` microseconds, back when negative (`Seek`).
    Seek { offset: i64 },
    /// 0 to 1.
    Volume { volume: f64 },
    /// Its window comes forward.
    Raise,
    /// 👍 and 👎, as the player's own buttons: on the rating already set,
    /// they take it back.
    Like,
    Dislike,
}

/// Compositor → service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    /// Covers are wanted `large` pixels square for the popover and `small`
    /// for the bar (their logical sizes at the largest scale of the
    /// monitors); every cover that looks different now is told again.
    Configure { large: u32, small: u32 },
    /// Do `act` to player `id`; [`Message::Failed`] when it refuses.
    Act { id: u64, act: Act },
}

/// Service → compositor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    /// The first line: the service is up and speaks `protocol`.
    Hello { protocol: u32 },
    /// A player came, or something of it changed: all of it but the cover.
    Player { player: Player },
    /// Its cover, or none (`Art::default()`): the track has none, or it
    /// could not be read.
    Art { id: u64, art: Art },
    /// It left.
    Gone { id: u64 },
    /// An act of the compositor's was refused.
    Failed { id: u64, error: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{Pixels, Status};

    #[test]
    fn lines_have_a_stable_shape() {
        let act = Request::Act { id: 2, act: Act::SetPosition { position: 61_000_000 } };
        assert_eq!(serde_json::to_string(&act).unwrap(), r#"{"kind":"act","id":2,"act":{"do":"set_position","position":61000000}}"#);
        assert_eq!(serde_json::to_string(&Request::Act { id: 2, act: Act::PlayPause }).unwrap(), r#"{"kind":"act","id":2,"act":{"do":"play_pause"}}"#);
        assert_eq!(serde_json::to_string(&Message::Hello { protocol: PROTOCOL }).unwrap(), r#"{"kind":"hello","protocol":1}"#);
        assert_eq!(serde_json::to_string(&Message::Gone { id: 4 }).unwrap(), r#"{"kind":"gone","id":4}"#);
    }

    #[test]
    fn everything_round_trips() {
        let player = Player { id: 1, name: "YouTube Music".into(), title: "Numb".into(), status: Status::Playing, length: 185_000_000, volume: Some(0.5), ..Default::default() };
        let art = Art { large: Pixels::new(1, vec![9, 9, 9, 255]), small: Pixels::new(1, vec![1, 1, 1, 255]) };
        for message in [
            Message::Hello { protocol: PROTOCOL },
            Message::Player { player },
            Message::Art { id: 1, art },
            Message::Art { id: 1, art: Art::default() },
            Message::Gone { id: 1 },
            Message::Failed { id: 1, error: "no reply".into() },
        ] {
            let line = nova_child::encode(&message);
            assert_eq!(serde_json::from_slice::<Message>(&line[..line.len() - 1]).unwrap(), message);
        }
        for act in [Act::Play, Act::Pause, Act::Stop, Act::Next, Act::Previous, Act::Raise, Act::Like, Act::Dislike, Act::Seek { offset: -5_000_000 }, Act::Volume { volume: 0.25 }] {
            let request = Request::Act { id: 7, act };
            let line = nova_child::encode(&request);
            assert_eq!(serde_json::from_slice::<Request>(&line[..line.len() - 1]).unwrap(), request);
        }
        let configure = Request::Configure { large: 600, small: 44 };
        assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&configure).unwrap()).unwrap(), configure);
    }

    #[test]
    fn unknown_lines_are_errors_not_panics() {
        assert!(serde_json::from_str::<Message>(r#"{"kind":"explode"}"#).is_err());
        assert!(serde_json::from_str::<Request>("not json").is_err());
    }
}
