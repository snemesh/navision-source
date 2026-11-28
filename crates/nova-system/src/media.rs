// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What plays: the media player the keys ⏮ ⏯ ⏭ steer (an MPRIS player of
//! the session: a browser, a music app), what it plays, and the keys' wishes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    /// The player the keys steer, as it names itself («Google Chrome»);
    /// empty when no player runs.
    pub player: String,
    pub title: String,
    /// The artists, as one line.
    pub artist: String,
    pub playing: bool,
}

impl Media {
    /// A player is there to steer.
    pub fn any(&self) -> bool {
        !self.player.is_empty()
    }
}

/// A media key: what the player is asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Playback {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
}

impl Playback {
    /// The MPRIS method that does it.
    pub fn method(self) -> &'static str {
        match self {
            Playback::PlayPause => "PlayPause",
            Playback::Play => "Play",
            Playback::Pause => "Pause",
            Playback::Stop => "Stop",
            Playback::Next => "Next",
            Playback::Previous => "Previous",
        }
    }

    /// The player as it will be once it obeys: the track a skip goes to
    /// is the player's to tell.
    pub fn apply(self, media: &mut Media) {
        if !media.any() {
            return;
        }
        match self {
            Playback::PlayPause => media.playing = !media.playing,
            Playback::Play => media.playing = true,
            Playback::Pause | Playback::Stop => media.playing = false,
            Playback::Next | Playback::Previous => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_pause_turns_what_plays_and_nothing_plays_without_a_player() {
        let mut m = Media { player: "Google Chrome".into(), title: "Song".into(), ..Default::default() };
        Playback::PlayPause.apply(&mut m);
        assert!(m.playing);
        Playback::Next.apply(&mut m);
        assert!(m.playing, "a skip keeps it playing");
        Playback::Stop.apply(&mut m);
        assert!(!m.playing);
        let mut none = Media::default();
        Playback::PlayPause.apply(&mut none);
        assert!(!none.playing, "no player: nothing starts");
        assert_eq!(serde_json::to_string(&Playback::PlayPause).unwrap(), r#""play_pause""#);
        assert_eq!(Playback::Previous.method(), "Previous");
    }
}
