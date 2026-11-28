// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Снимки и запись экрана: where shots and recordings go, the
//! delay before them, what follows a shot, how a recording is made and the
//! frames kept beside it for agents.

use serde::{Deserialize, Serialize};

/// The delays of the ⇧⊞5 panel, in seconds, before a shot or a recording.
pub const SHOT_TIMERS: [u32; 3] = [0, 5, 10];
/// Frames a second of a recording's video.
pub const REC_FPS: [u32; 2] = [30, 60];
/// A recording's video codec, as `nova_record::video::Codec` names it
/// (`auto`: H.264, HEVC above 1440p), and as Settings shows it.
pub const REC_CODECS: [(&str, &str); 3] = [("auto", "Авто"), ("h264", "H.264"), ("hevc", "HEVC")];
/// Seconds between the frames kept for agents, at most.
pub const FRAMES_EVERY: [u32; 3] = [1, 2, 5];
/// The longest side of a frame kept for agents.
pub const FRAMES_SIZES: [u32; 3] = [640, 1280, 1920];
/// The sounds of a recording, as Settings shows them.
pub const REC_SOUNDS: [&str; 4] = ["Без звука", "Микрофон", "Система", "Оба"];

/// What Снимки и запись экрана shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ShotsModel {
    /// The folders offered, by name, the chosen one and its path as shown.
    pub folders: Vec<String>,
    pub folder: usize,
    pub path: String,
    /// The same folder as an absolute path, by the home of the NovaOS that
    /// saves there: `path` shows `~`, which a reader with another home
    /// (an agent caged in a sandbox copy's) would turn into another folder.
    #[serde(default)]
    pub dir: String,
    pub copy: bool,
    pub thumbnail: bool,
    pub editor: bool,
    pub cursor: bool,
    /// The delay, by index into [`SHOT_TIMERS`].
    #[serde(default)]
    pub timer: usize,
    #[serde(default)]
    pub record: RecordModel,
}

/// How a screen recording is made, and what is kept for agents.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RecordModel {
    /// As [`ShotsModel::folders`], for the videos.
    pub folders: Vec<String>,
    pub folder: usize,
    pub path: String,
    /// By index into [`REC_SOUNDS`].
    pub sound: usize,
    /// By index into [`SHOT_TIMERS`].
    pub timer: usize,
    /// By index into [`REC_FPS`].
    pub fps: usize,
    /// By index into [`REC_CODECS`].
    pub codec: usize,
    pub cursor: bool,
    /// Frames for agents are kept beside the video.
    pub frames: bool,
    /// By index into [`FRAMES_EVERY`].
    pub every: usize,
    /// By index into [`FRAMES_SIZES`].
    pub size: usize,
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShotAction {
    /// A folder, by index into [`ShotsModel::folders`]; the last, «Другая…»,
    /// opens Files to choose one.
    Folder(usize),
    /// A delay, by index into [`SHOT_TIMERS`].
    Timer(usize),
    /// A folder of the videos, by index into [`RecordModel::folders`].
    RecFolder(usize),
    /// The indexes of [`RecordModel`]'s fields of the same names.
    RecSound(usize),
    RecTimer(usize),
    RecFps(usize),
    RecCodec(usize),
    FramesEvery(usize),
    FramesSize(usize),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_model_without_the_recording_still_reads() {
        let old = r#"{"folders":["Снимки экрана"],"folder":0,"path":"~/Pictures","copy":true,"thumbnail":true,"editor":false,"cursor":false}"#;
        let m: ShotsModel = serde_json::from_str(old).unwrap();
        assert_eq!((m.timer, m.record, m.dir.as_str()), (0, RecordModel::default(), ""));
    }
}
