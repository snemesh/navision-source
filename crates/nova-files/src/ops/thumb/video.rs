// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A video's thumbnail: a frame a second in, as `ffmpeg` decodes it (the
//! first one when the video is shorter), scaled by it to the size asked.

use super::{run, Picture, Source};
use std::{path::Path, process::Command};

/// What `ffmpeg` is asked for, by extension.
const VIDEO: &[&str] = &["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "3gp", "ts", "mts", "m2ts", "flv", "ogv"];

pub(super) struct Ffmpeg;

impl Source for Ffmpeg {
    fn takes(&self, ext: &str) -> bool {
        VIDEO.contains(&ext)
    }

    fn make(&self, path: &Path, side: u32) -> Option<Picture> {
        if !nova_launch::in_path("ffmpeg") {
            return None;
        }
        let frame = |seek: bool| {
            let mut c = Command::new("ffmpeg");
            c.args(["-nostdin", "-v", "error"]);
            if seek {
                c.args(["-ss", "1"]);
            }
            c.arg("-i").arg(path);
            let scale = format!("scale={side}:{side}:force_original_aspect_ratio=decrease");
            c.args(["-frames:v", "1", "-an", "-vf", &scale, "-f", "image2pipe", "-c:v", "png", "-"]);
            run(c).filter(|png| !png.is_empty())
        };
        // Past the end of a video shorter than a second there is no frame.
        let png = frame(true).or_else(|| frame(false))?;
        super::decoded(&png, side)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs `ffmpeg`, which makes the video too; skipped without it.
    #[test]
    fn a_frame_of_a_short_video() {
        if !nova_launch::in_path("ffmpeg") {
            return;
        }
        let dir = std::env::temp_dir().join(format!("nova-files-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        let made = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=c=blue:s=320x180:d=0.5", "-pix_fmt", "yuv420p", "-y"])
            .arg(&clip)
            .status();
        if made.is_ok_and(|s| s.success()) {
            let p = Ffmpeg.make(&clip, 128).expect("a frame, from the start of a half-second clip");
            assert_eq!((p.width, p.height), (128, 72));
            let px = &p.rgba[(36 * 128 + 64) * 4..][..4];
            assert!(px[2] > 200 && px[0] < 40, "blue: {px:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
