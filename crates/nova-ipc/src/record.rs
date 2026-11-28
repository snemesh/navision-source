// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Recording the screen over the socket: the defaults of
//! [`crate::Request::Record`] and what [`crate::Request::StopRecording`]
//! answers. The frames themselves go to a folder the compositor writes
//! (`frame-<ms>.png` and `frames.jsonl`, see `nova-record`); the protocol
//! carries only the recording's id and its summary.

use serde::{Deserialize, Serialize};

/// Frames a second at most: enough to follow a pointer, a fraction of
/// what a monitor draws.
pub const DEFAULT_RECORD_FPS: u32 = 8;
/// Longest side of a recorded frame in pixels.
pub const DEFAULT_RECORD_SIZE: u32 = 1280;

pub(crate) fn default_record_fps() -> u32 {
    DEFAULT_RECORD_FPS
}

pub(crate) fn default_record_size() -> u32 {
    DEFAULT_RECORD_SIZE
}

/// The video of a recording ([`crate::Request::Record`]'s `video`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordVideo {
    /// Frames a second at most while the screen changes; 0: 60.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fps: u32,
    /// Longest side of the video in pixels; 0: the screen's own.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max_size: u32,
    /// `h264` or `hevc`; none: HEVC above 1440p, else H.264.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    /// Sound too: `mic`, `system` (what the machine plays) or `both`;
    /// none: no sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// How the video of a recording came out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedVideo {
    /// The file, absolute.
    pub path: String,
    pub frames: u64,
    /// Changes of the screen not in the video: the encoder had no buffer free.
    #[serde(default)]
    pub dropped: u64,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub codec: String,
    /// Why there is no video, or why it ended early (what it has plays).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The sound it has: `mic`, `system` or `both`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    /// Why the sound asked for is missing or ended early.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_error: Option<String>,
}

/// A recording that ended ([`crate::Message::Recorded`]): what is in its
/// folder and why it ended.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Recorded {
    pub id: u64,
    /// Frames written to the folder.
    pub frames: u64,
    /// Frames captured but dropped because writing them lagged behind.
    #[serde(default)]
    pub dropped: u64,
    /// The folder with the frames and `frames.jsonl`.
    pub path: String,
    /// From the start to the end of the recording.
    #[serde(default)]
    pub duration_ms: u64,
    /// The size of a whole frame, as written.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Bytes of the PNGs written.
    #[serde(default)]
    pub bytes: u64,
    /// Why it stopped by itself (a limit reached, the output gone, the
    /// client gone); `None` when it was asked to stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// The video, when one was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<Box<RecordedVideo>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{to_line, Frame, Message, Request};

    #[test]
    fn recording_round_trips_and_has_defaults() {
        let req: Request = serde_json::from_str(r#"{"op":"record","path":"/tmp/rec"}"#).unwrap();
        assert_eq!(req, Request::Record { output: None, region: None, fps_max: 8, max_size: 1280, path: "/tmp/rec".into(), detach: false, video: None });
        for req in [
            Request::Record { output: Some("DP-1".into()), region: Some(Frame { x: 0.0, y: 0.0, w: 640.0, h: 480.0 }), fps_max: 4, max_size: 960, path: "/tmp/r".into(), detach: true, video: Some(RecordVideo { fps: 120, ..RecordVideo::default() }) },
            Request::StopRecording { id: 3 },
        ] {
            let back: Request = serde_json::from_slice(&to_line(&req)).unwrap();
            assert_eq!(back, req);
        }
        for msg in [
            Message::Recording { id: 7 },
            Message::Recorded(Recorded { id: 7, frames: 120, dropped: 2, path: "/tmp/r".into(), duration_ms: 15_000, width: 1280, height: 720, bytes: 9_000_000, stopped: Some("20 min".into()), video: None }),
        ] {
            let back: Message = serde_json::from_slice(&to_line(&msg)).unwrap();
            assert_eq!(back, msg);
        }
        // An older compositor's summary, without the newer fields.
        let old: Message = serde_json::from_str(r#"{"kind":"recorded","id":1,"frames":2,"path":"/p"}"#).unwrap();
        assert_eq!(old, Message::Recorded(Recorded { id: 1, frames: 2, path: "/p".into(), ..Recorded::default() }));
    }
}
