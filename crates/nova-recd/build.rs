// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! FFmpeg 5.1 and later keep a sound's channels as an `AVChannelLayout`;
//! 4.4 (Ubuntu 22.04's) as a mask and a count. ffmpeg-sys-next says which
//! this system's FFmpeg is (its `ffmpeg_5_1` key: `true`, or empty for an
//! older one) and the code takes the matching one.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(ffmpeg_channel_layout)");
    println!("cargo::rerun-if-env-changed=DEP_FFMPEG_FFMPEG_5_1");
    if std::env::var("DEP_FFMPEG_FFMPEG_5_1").is_ok_and(|v| v == "true") {
        println!("cargo::rustc-cfg=ffmpeg_channel_layout");
    }
}
