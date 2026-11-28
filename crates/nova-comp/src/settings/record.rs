// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the user's screen recordings are made (⇧⊞5 → «Записать»,
//! [`crate::screen::screencast`]): where the videos go, the delay, the video's
//! frame rate, codec and pointer, and the frames kept beside it for agents.
//! The sound is the panel's own ([`super::ShotSettings::sound`]).

use nova_settings::{FRAMES_EVERY, FRAMES_SIZES, REC_CODECS, REC_FPS, SHOT_TIMERS};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordSettings {
    /// Folder of the videos; `None`: «Записи экрана» in the videos folder
    /// ([`nova_screenshot::files::Kind::Videos`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// Seconds before a recording starts: one of [`SHOT_TIMERS`].
    pub timer: u32,
    /// The video's frames a second: one of [`REC_FPS`].
    pub fps: u32,
    /// The video's codec: one of [`REC_CODECS`]' names.
    pub codec: String,
    /// The video shows the pointer.
    pub cursor: bool,
    /// Frames for agents are kept beside the video, with their timeline.
    pub frames: bool,
    /// Seconds between those frames, at most: one of [`FRAMES_EVERY`].
    pub frames_every: u32,
    /// Their longest side: one of [`FRAMES_SIZES`].
    pub frames_size: u32,
}

impl Default for RecordSettings {
    fn default() -> Self {
        Self { folder: None, timer: 0, fps: 60, codec: "auto".into(), cursor: true, frames: false, frames_every: 1, frames_size: 1280 }
    }
}

/// Where `value` is in `list`.
pub fn index_of<T: PartialEq>(list: &[T], value: &T) -> usize {
    list.iter().position(|v| v == value).unwrap_or(0)
}

impl RecordSettings {
    /// Bring hand-edited values back to what Settings offers.
    pub fn fix(&mut self) {
        let fallback = Self::default();
        let fix = |name: &str, ok: bool, value: &mut u32, to: u32| {
            if !ok {
                tracing::warn!(field = name, old = *value, new = to, "setting out of range, fixed");
                *value = to;
            }
        };
        fix("recording.timer", SHOT_TIMERS.contains(&self.timer), &mut self.timer, fallback.timer);
        fix("recording.fps", REC_FPS.contains(&self.fps), &mut self.fps, fallback.fps);
        fix("recording.frames_every", FRAMES_EVERY.contains(&self.frames_every), &mut self.frames_every, fallback.frames_every);
        fix("recording.frames_size", FRAMES_SIZES.contains(&self.frames_size), &mut self.frames_size, fallback.frames_size);
        if !REC_CODECS.iter().any(|(name, _)| *name == self.codec) {
            tracing::warn!(field = "recording.codec", old = %self.codec, new = %fallback.codec, "setting out of range, fixed");
            self.codec = fallback.codec;
        }
    }

    /// The codec by its place in [`REC_CODECS`].
    pub fn codec_index(&self) -> usize {
        REC_CODECS.iter().position(|(name, _)| *name == self.codec).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_edited_values_come_back_to_the_offered_ones() {
        let mut r: RecordSettings = serde_json::from_str(r#"{"fps": 45, "codec": "av1", "frames_every": 2, "frames_size": 3}"#).unwrap();
        r.fix();
        assert_eq!((r.fps, r.codec.as_str(), r.frames_every, r.frames_size), (60, "auto", 2, 1280));
        assert_eq!(r.codec_index(), 0);
        assert_eq!(index_of(&FRAMES_EVERY, &5), 2);
        assert_eq!(index_of(&FRAMES_EVERY, &7), 0);
    }
}
