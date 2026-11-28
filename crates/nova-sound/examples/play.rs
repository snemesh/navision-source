// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Play the theme through PipeWire as NovaOS does: a run along the Dock,
//! then every sound, then silence until the stream closes.
//! `cargo run -p nova-sound --example play [VOLUME] [soft|light|glass]`.

use nova_sound::{pw, theme::Theme, Sound, Speaker};
use std::time::Duration;

fn main() {
    let volume = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0.6);
    let t = std::env::args().nth(2).and_then(|k| Theme::from_key(&k)).unwrap_or_default();
    let mut speaker = Speaker::new(pw::device());
    for i in 0..9 {
        speaker.play(t, Sound::Hover, i, volume);
        std::thread::sleep(Duration::from_millis(90));
    }
    for &s in Sound::ALL {
        println!("{}", s.name());
        speaker.play(t, s, 0, volume);
        std::thread::sleep(Duration::from_millis(900));
    }
    // The stream closes after its silence: watch pw-play go.
    let start = std::time::Instant::now();
    while start.elapsed() < nova_sound::CLOSE_AFTER + Duration::from_secs(3) {
        let running = std::process::Command::new("pgrep").args(["-x", "pw-play"]).output().is_ok_and(|o| o.status.success());
        println!("{:.1} s after the last sound: pw-play {}", start.elapsed().as_secs_f32(), if running { "plays" } else { "is gone" });
        std::thread::sleep(Duration::from_millis(500));
    }
}
