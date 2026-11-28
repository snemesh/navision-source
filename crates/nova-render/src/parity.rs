// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS draws the pixels `nova-raster` makes, byte for byte: text, icons,
//! pointers and the orb go to the GPU as they come, so the Remote Navision
//! client (`nova-render-wgpu`, on the same crate) shows the same ones.

use crate::{text::TextRasterizer, Icon, IconRasterizer, OrbPhase, OrbRasterizer, OrbView, TextStyle};
use nova_raster::{icons, orb, text::TextShaper};
use nova_theme::Color;
use smithay::{
    backend::renderer::element::memory::MemoryRenderBuffer,
    utils::{Buffer, Rectangle},
};

fn bytes(buf: &mut MemoryRenderBuffer) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = buf.render().draw(|b: &mut [u8]| -> Result<Vec<Rectangle<i32, Buffer>>, ()> {
        out = b.to_vec();
        Ok(vec![])
    });
    out
}

#[test]
fn text_is_the_shapers_pixels() {
    let (mut ours, mut shared) = (TextRasterizer::new("Inter", "JetBrains Mono"), TextShaper::new("Inter", "JetBrains Mono"));
    for (text, mono) in [("Настройки", false), ("Wi‑Fi 5 GHz", false), ("fn main() { 42 }", true), ("👍🏽 готово", false)] {
        let style = TextStyle { size: 13.0, weight: 500, color: Color::WHITE, mono, read: 0, tracking: 0.0, italic: false };
        assert_eq!(ours.measure(text, &style), shared.measure(text, &style));
        for scale in [1.0, 1.5, 2.0] {
            for color in [None, Some(Color::hex(0x4B5DDF).to_rgba8()), Some(Color::rgba(0.1, 0.1, 0.2, 0.45).to_rgba8())] {
                let (a, b) = (ours.rasterize(text, &style, scale, color, 4096), shared.rasterize(text, &style, scale, color, 4096));
                assert_eq!((a.size, a.own_colours), (b.size, b.own_colours), "{text:?} at {scale}");
                assert!(a.px == b.px, "{text:?} at {scale} in {color:?}: other pixels");
            }
        }
    }
}

#[test]
fn icons_and_pointers_are_nova_rasters_pixels() {
    let icons = [
        Icon::Wifi, Icon::Gear, Icon::Terminal, Icon::Battery(0), Icon::Battery(64), Icon::Arc(135), Icon::Sweep(0), Icon::Sweep(270), Icon::Sweep(360),
        Icon::ThemeLight, Icon::ThemeDark, Icon::FolderArt(0x4B8DF8), Icon::FileArt(0xE3578E), Icon::Cpu, Icon::Fan, Icon::MarkBlur, Icon::ThumbUpOn,
    ];
    let mut ours = IconRasterizer::default();
    for icon in icons {
        for px in [16, 37, 64] {
            for color in [Color::WHITE, Color::hex(0x4B5DDF), Color::rgba(0.1, 0.1, 0.2, 0.45)] {
                let mut buf = ours.image(icon, px, color).expect("made");
                assert!(bytes(&mut buf) == icons::pixmap(icon, px, color).take(), "{icon:?} {px} {color:?}");
            }
        }
    }
    let mut buf = ours.pointer(crate::Pointer::Arrow, 2.0);
    assert_eq!(bytes(&mut buf), icons::argb(icons::svg_pixmap(&crate::Pointer::Arrow.svg(), 48).take()));
}

#[test]
fn the_orb_is_nova_rasters_pixels() {
    for phase in [OrbPhase::Recording, OrbPhase::Success] {
        let (view, px) = (OrbView { phase, motion: false, ..Default::default() }, 80);
        let mut ours = OrbRasterizer::default();
        let start = std::time::Instant::now();
        let mut buf = loop {
            if let Some(b) = ours.image(view, px) {
                break b;
            }
            // The worker rasters in a few ms; a minute is a broken worker.
            assert!(start.elapsed().as_secs() < 60, "the orb worker never answered");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        // What the worker rasters: the view as `image` takes it in.
        let mut asked = view;
        asked.opacity = 1.0;
        asked.channels = nova_paint::OrbChannels::reduced(phase);
        assert!(bytes(&mut buf) == orb::pixmap(&asked, px).take(), "{phase:?}");
    }
}
