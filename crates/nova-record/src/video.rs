// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The video of a recording: what the compositor and `nova-recd`, the
//! process that encodes it, say to each other, one JSON line each way.
//!
//! The compositor draws each frame into one of a few GPU buffers of its
//! own (dmabufs, passed to `nova-recd` as its descriptors 3, 4, … when it
//! starts) and tells which one is ready and when it was drawn; `nova-recd`
//! encodes it on the GPU's video engine (VAAPI) straight from that
//! buffer, nothing copied through the processor, and gives the buffer back
//! once the encoder is done with it. A buffer not given back is not drawn
//! into: the compositor drops a frame rather than wait.

use serde::{Deserialize, Serialize};

/// Both sides greet with this; another one is not spoken to.
pub const VERSION: u32 = 1;
/// The program.
pub const SERVICE: &str = "nova-recd";
/// The file a recording's video goes to, in its folder.
pub const FILE: &str = "video.mp4";
/// Frames a second a video takes at most while the screen changes.
pub const MAX_FPS: u32 = 120;
/// A video's frames a second unless asked.
pub const DEFAULT_FPS: u32 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    Hevc,
}

impl Codec {
    /// What a picture of `w`×`h` is encoded as: H.264 plays everywhere,
    /// but the video engine of the AMD iGPU makes about 53 4K frames a
    /// second of it and 92 of HEVC (measured 2026-10-30), so a picture
    /// larger than 1440p is HEVC.
    pub fn auto(w: u32, h: u32) -> Self {
        if w as u64 * h as u64 > 2560 * 1440 { Codec::Hevc } else { Codec::H264 }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "h264" => Some(Codec::H264),
            "hevc" | "h265" => Some(Codec::Hevc),
            _ => None,
        }
    }

    /// The level a `w`×`h` picture at `fps` needs, as the stream says it
    /// (H.264: 52 is 5.2; HEVC: 30 × the level, 153 is 5.1). Said too low,
    /// a strict decoder (Apple's) may refuse the stream; the encoder's own
    /// guess said 5.0 for 4K at 60.
    pub fn level(self, w: u32, h: u32, fps: u32) -> u32 {
        let (w, h, fps) = (u64::from(w), u64::from(h), u64::from(fps.max(1)));
        match self {
            Codec::H264 => {
                // Macroblocks a frame and a second, at most, by level.
                let (frame, second) = (w.div_ceil(16) * h.div_ceil(16), w.div_ceil(16) * h.div_ceil(16) * fps);
                const LEVELS: [(u32, u64, u64); 7] = [
                    (41, 8192, 245_760),
                    (42, 8704, 522_240),
                    (50, 22_080, 589_824),
                    (51, 36_864, 983_040),
                    (52, 36_864, 2_073_600),
                    (60, 139_264, 4_177_920),
                    (61, 139_264, 8_355_840),
                ];
                LEVELS.iter().find(|(_, f, s)| frame <= *f && second <= *s).map_or(62, |(l, ..)| *l)
            }
            Codec::Hevc => {
                // Luma samples a picture and a second, at most, by level.
                let (picture, second) = (w * h, w * h * fps);
                const LEVELS: [(u32, u64, u64); 7] = [
                    (123, 2_228_224, 133_693_440),
                    (150, 8_912_896, 267_386_880),
                    (153, 8_912_896, 534_773_760),
                    (156, 8_912_896, 1_069_547_520),
                    (180, 35_651_584, 1_069_547_520),
                    (183, 35_651_584, 2_139_095_040),
                    (186, 35_651_584, 4_278_190_080),
                ];
                LEVELS.iter().find(|(_, p, s)| picture <= *p && second <= *s).map_or(186, |(l, ..)| *l)
            }
        }
    }

    /// FFmpeg's encoder of it on VAAPI.
    pub fn encoder(self) -> &'static str {
        match self {
            Codec::H264 => "h264_vaapi",
            Codec::Hevc => "hevc_vaapi",
        }
    }
}

/// The sound a video takes, from PipeWire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audio {
    /// The default microphone.
    Mic,
    /// What the machine plays (the default output's monitor): a player,
    /// a browser, a call.
    System,
    /// Both, mixed.
    Both,
}

impl Audio {
    /// `none` (or `off`) is no sound.
    pub fn parse(name: &str) -> Result<Option<Self>, String> {
        match name {
            "none" | "off" | "" => Ok(None),
            "mic" | "microphone" => Ok(Some(Audio::Mic)),
            "system" => Ok(Some(Audio::System)),
            "both" => Ok(Some(Audio::Both)),
            _ => Err(format!("no sound {name:?}: none, mic, system or both")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Audio::Mic => "mic",
            Audio::System => "system",
            Audio::Both => "both",
        }
    }
}

/// One of the compositor's buffers, as `nova-recd` finds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buffer {
    /// Its descriptor in `nova-recd`.
    pub fd: i32,
    /// Bytes of the whole buffer.
    pub size: u64,
    pub offset: u32,
    pub stride: u32,
}

/// What to encode, said first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    /// The GPU the buffers are on (`st_rdev` of its render node).
    pub device: u64,
    /// The buffers' size, format (a DRM fourcc) and layout.
    pub width: u32,
    pub height: u32,
    pub fourcc: u32,
    pub modifier: u64,
    pub buffers: Vec<Buffer>,
    /// The video file, absolute.
    pub path: String,
    /// The video's size: the buffers' scaled down, even sides.
    pub out_width: u32,
    pub out_height: u32,
    pub codec: Codec,
    pub fps: u32,
    /// Sound too, a second track of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<Audio>,
}

/// The compositor to `nova-recd`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Start(Start),
    /// Buffer `slot` holds the frame drawn `t` ms into the recording.
    Frame { slot: usize, t: u64 },
    /// No more frames: finish the file. Its input closing says the same.
    Stop,
    /// No more frames: the recording ended `t` ms in. The last frame shows
    /// until then: on a still screen it may be the only one for seconds,
    /// and the video is as long as the recording.
    End { t: u64 },
}

/// `nova-recd` to the compositor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Hello { version: u32 },
    /// The encoder is set up: frames may come.
    Ready,
    /// Buffer `slot` may be drawn into again.
    Free { slot: usize },
    /// The file is written (`error`: it ended early, what it has plays).
    Done {
        frames: u64,
        bytes: u64,
        error: Option<String>,
        /// Why the sound asked for is missing or ended early (the video is
        /// whole).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audio_error: Option<String>,
    },
    /// The video is whole and is being copied into a plain MP4: a copy on
    /// the disk that takes as long as the file is large (a long 4K
    /// recording: tens of seconds), so the compositor waits for `Done` as
    /// long as `nova-recd` lives. An older compositor ignores it.
    Plain,
    /// Nothing could be encoded; it exits.
    Failed { error: String },
}

/// `/dev/dri/renderD…` whose device number is `device`: the GPU as the
/// compositor names it.
pub fn render_node(device: u64) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    std::fs::read_dir("/dev/dri")
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("renderD")))
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.rdev() == device))
}

/// The video's size for a picture of `size` whose longer side is brought
/// down to `max` (0: as it is): even sides, as the encoder needs.
pub fn out_size((w, h): (u32, u32), max: u32) -> (u32, u32) {
    let long = w.max(h);
    let (w, h) = if max == 0 || long <= max { (w, h) } else { ((w as u64 * max as u64 / long as u64) as u32, (h as u64 * max as u64 / long as u64) as u32) };
    ((w & !1).max(2), (h & !1).max(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_pictures_are_hevc() {
        assert_eq!(Codec::auto(3840, 2160), Codec::Hevc);
        assert_eq!(Codec::auto(2560, 1440), Codec::H264);
        assert_eq!(Codec::parse("h265"), Some(Codec::Hevc));
        assert_eq!(Codec::Hevc.level(3840, 2160, 60), 153, "4K at 60: 5.1, not the 5.0 the encoder guessed");
        assert_eq!(Codec::Hevc.level(3840, 2160, 30), 150);
        assert_eq!(Codec::H264.level(1920, 1080, 60), 42);
        assert_eq!(Codec::H264.level(2560, 1440, 60), 51);
        assert_eq!(Codec::H264.level(3840, 2160, 60), 52);
        assert_eq!(Codec::parse("av1"), None, "the iGPU does not encode AV1");
    }

    #[test]
    fn sounds_have_names() {
        assert_eq!(Audio::parse("none"), Ok(None));
        assert_eq!(Audio::parse("microphone"), Ok(Some(Audio::Mic)));
        assert_eq!(Audio::parse(Audio::Both.name()), Ok(Some(Audio::Both)));
        assert!(Audio::parse("loud").is_err());
    }

    #[test]
    fn video_sides_are_even_and_fit() {
        assert_eq!(out_size((3840, 2160), 0), (3840, 2160));
        assert_eq!(out_size((3840, 2160), 2560), (2560, 1440));
        assert_eq!(out_size((1001, 601), 0), (1000, 600));
        assert_eq!(out_size((1, 1), 0), (2, 2));
    }

    #[test]
    fn an_unknown_device_has_no_node() {
        assert_eq!(render_node(u64::MAX), None);
    }

    #[test]
    fn lines_say_what_they_carry() {
        let line = serde_json::to_string(&Request::Frame { slot: 2, t: 1500 }).unwrap();
        assert_eq!(line, r#"{"frame":{"slot":2,"t":1500}}"#);
        assert_eq!(serde_json::to_string(&Request::Stop).unwrap(), r#""stop""#);
        assert_eq!(serde_json::to_string(&Request::End { t: 7334 }).unwrap(), r#"{"end":{"t":7334}}"#);
        let back: Event = serde_json::from_str(r#"{"done":{"frames":3,"bytes":10,"error":null}}"#).unwrap();
        assert_eq!(back, Event::Done { frames: 3, bytes: 10, error: None, audio_error: None });
    }
}
