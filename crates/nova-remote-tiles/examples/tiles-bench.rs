// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a commit costs on the server: milliseconds and bytes per 4K frame
//! of typical windows, for each codec.
//!
//! `cargo run --release -p nova-remote-tiles --example tiles-bench [threads]`

use nova_remote_tiles::{Codec, Config, Encoder, Frame, Rect};
use std::{num::NonZeroUsize, time::Instant};

const W: u32 = 3840;
const H: u32 = 2160;

/// A 4K window as `wl_shm` lays it out.
struct Window(Vec<u8>);

impl Window {
    fn new() -> Self {
        Self(vec![0; (W * H * 4) as usize])
    }

    fn put(&mut self, x: u32, y: u32, px: [u8; 4]) {
        let i = ((y * W + x) * 4) as usize;
        self.0[i..i + 4].copy_from_slice(&px);
    }

    /// A terminal: lines of glyph-like ink on a dark background, line `n`
    /// first, 32 rows per line (16 points at scale 2).
    fn terminal(&mut self, n: u32) {
        for y in 0..H {
            let (line, r) = (n + y / 32, y % 32);
            for x in 0..W {
                let cell = (x / 16).wrapping_mul(0x9e37_79b9) ^ line.wrapping_mul(0x85eb_ca6b) ^ r.wrapping_mul(0xc2b2_ae35);
                let in_text = (x / 16) < 40 + (line * 37) % 160 && (4..28).contains(&r);
                let ink = in_text && (x % 16) > 2 && cell.rotate_left(x % 16) % 5 < 2;
                self.put(x, y, if ink { [214, 214, 214, 255] } else { [36, 30, 30, 255] });
            }
        }
    }

    /// A browser page: a light interface, text blocks and a photo.
    fn browser(&mut self) {
        for y in 0..H {
            for x in 0..W {
                let px = if y < 160 {
                    [235, 232, 230, 255]
                } else if (1200..2600).contains(&x) && (400..1400).contains(&y) {
                    // A photo: smooth light with grain.
                    let grain = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 27;
                    [(x / 12 + grain) as u8, (y / 9 + grain) as u8, ((x + y) / 20) as u8, 255]
                } else {
                    let ink = (y / 40) % 3 != 2 && (x / 14) % 9 != 0 && (x ^ (y * 7)) % 13 < 3 && x > 300 && x < 3500;
                    if ink { [40, 40, 40, 255] } else { [255, 255, 255, 255] }
                };
                self.put(x, y, px);
            }
        }
    }

    fn frame(&self) -> Frame<'_> {
        Frame::new(W, H, (W * 4) as usize, true, &self.0).expect("a whole buffer")
    }
}

fn row(name: &str, ms: f64, stats: nova_remote_tiles::Stats) {
    println!(
        "  {name:<34} {ms:>8.2} ms  {:>10} B  ({} of {} tiles, move {:?})",
        stats.bytes, stats.changed, stats.damaged, stats.moved
    );
}

fn main() {
    let threads = std::env::args().nth(1).and_then(|t| t.parse().ok()).and_then(NonZeroUsize::new).unwrap_or(NonZeroUsize::MIN);
    let all = Rect::new(0, 0, W, H);
    let codecs = [("zstd 1", Codec::Zstd { level: 1 }), ("zstd 3", Codec::Zstd { level: 3 }), ("lz4", Codec::Lz4), ("raw", Codec::Raw)];
    println!("4K frame ({W}x{H}), {threads} thread(s)");
    for (label, codec) in codecs {
        println!("{label}:");
        let config = Config { codec, scroll: true, threads };
        let mut term = Window::new();
        term.terminal(0);
        let mut enc = Encoder::new(config);
        let t = Instant::now();
        let s = enc.encode(&term.frame(), &[]).expect("frame").stats;
        row("terminal, whole", t.elapsed().as_secs_f64() * 1e3, s);
        let t = Instant::now();
        let s = enc.encode(&term.frame(), &[all]).expect("frame").stats;
        row("terminal, redrawn unchanged", t.elapsed().as_secs_f64() * 1e3, s);
        term.terminal(3);
        let t = Instant::now();
        let s = enc.encode(&term.frame(), &[all]).expect("frame").stats;
        row("terminal, scrolled 3 lines", t.elapsed().as_secs_f64() * 1e3, s);
        for y in 100..132 {
            for x in 600..616 {
                term.put(x, y, [255, 255, 255, 255]);
            }
        }
        let t = Instant::now();
        let s = enc.encode(&term.frame(), &[Rect::new(600, 100, 16, 32)]).expect("frame").stats;
        row("terminal, cursor", t.elapsed().as_secs_f64() * 1e3, s);
        let mut page = Window::new();
        page.browser();
        let mut enc = Encoder::new(config);
        let t = Instant::now();
        let s = enc.encode(&page.frame(), &[]).expect("frame").stats;
        row("browser page, whole", t.elapsed().as_secs_f64() * 1e3, s);
    }
}
