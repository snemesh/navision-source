// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Write every sound of a set as a WAV file, to listen to them:
//! `cargo run -p nova-sound --example render -- DIR [soft|light|glass]`.

use nova_sound::theme::{self, Theme};
use nova_sound::{Sound, RATE};
use std::io::Write;

fn main() -> std::io::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir)?;
    let t = std::env::args().nth(2).and_then(|k| Theme::from_key(&k)).unwrap_or_default();
    for &s in Sound::ALL {
        let pcm = theme::render(t, s, 0);
        let path = dir.join(format!("{}.wav", s.key()));
        std::fs::File::create(&path)?.write_all(&wav(&pcm))?;
        println!("{} {} ms", path.display(), pcm.len() * 1000 / RATE as usize);
    }
    // The hover of each Dock icon, and the switch to the left.
    for i in 1..9u32 {
        std::fs::File::create(dir.join(format!("hover_{i}.wav")))?.write_all(&wav(&theme::render(t, Sound::Hover, i)))?;
    }
    // A few keys, and a wide one (Space, Enter).
    for i in 1..9u32 {
        std::fs::File::create(dir.join(format!("key_{i}.wav")))?.write_all(&wav(&theme::render(t, Sound::Key, i * 2)))?;
    }
    std::fs::File::create(dir.join("key_wide.wav"))?.write_all(&wav(&theme::render(t, Sound::Key, 1)))?;
    std::fs::File::create(dir.join("desk_left.wav"))?.write_all(&wav(&theme::render(t, Sound::Desk, 1)))?;
    // A run along the Dock: a hover per icon, 90 ms apart.
    let mut run = vec![0.0f32; RATE as usize];
    for i in 0..9u32 {
        let at = (i as usize) * RATE as usize * 90 / 1000;
        for (k, s) in theme::render(t, Sound::Hover, i).into_iter().enumerate() {
            run[at + k] += s;
        }
    }
    std::fs::File::create(dir.join("dock_run.wav"))?.write_all(&wav(&run))?;
    // Typing: a key every 40 to 120 ms, a space now and then.
    let mut typed = vec![0.0f32; RATE as usize * 2];
    let mut at = 0usize;
    for i in 0..24u32 {
        let v = if i % 6 == 5 { 1 } else { (i * 5 % 13) * 2 };
        for (k, s) in theme::render(t, Sound::Key, v).into_iter().enumerate() {
            typed[at + k] += s;
        }
        at += RATE as usize * (40 + (i * 37 % 80) as usize) / 1000;
    }
    std::fs::File::create(dir.join("typing.wav"))?.write_all(&wav(&typed))?;
    Ok(())
}

/// 16-bit mono PCM in a RIFF WAVE container.
fn wav(pcm: &[f32]) -> Vec<u8> {
    let data: Vec<u8> = pcm.iter().flat_map(|s| (((s.clamp(-1.0, 1.0)) * 32767.0) as i16).to_le_bytes()).collect();
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend(b"RIFF");
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}
