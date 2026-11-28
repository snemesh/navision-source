// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Text with the system's fonts, shaped, measured and rasterized on the
//! CPU (widths, cuts and caret places cached). Whoever draws it keeps the
//! pixels as textures of its own GPU: nova-render's `TextRasterizer` in
//! NovaOS, `nova-render-wgpu` in the Remote Navision client.

mod emoji;
pub mod preload;

use cosmic_text::{Attrs, Buffer, Color as CtColor, Family, FeatureTag, FontFeatures, FontSystem, Metrics, Shaping, Style, SwashCache, Weight};
use nova_edit::grapheme::{self, Glyph};
use nova_paint::{ellipsize_with, Measure, TextStyle};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// The parts of a [`TextStyle`] that change how wide a string is.
#[derive(Hash, PartialEq, Eq, Clone, Copy, Debug)]
pub struct Shape {
    size: u32,
    weight: u16,
    mono: bool,
    read: u8,
    tracking: i32,
    italic: bool,
}

impl Shape {
    pub fn of(style: &TextStyle) -> Self {
        // Monospace wins over a reading family: one shape for both.
        let read = if style.mono { 0 } else { style.read };
        let (size, tracking) = ((style.size * 100.0) as u32, (style.tracking * 1000.0) as i32);
        Self { size, weight: style.weight, mono: style.mono, read, tracking, italic: style.italic }
    }
}

/// Strings per shape, looked up by `&str` so a hit allocates nothing.
type ByText<T> = HashMap<Shape, HashMap<String, (T, u64)>>;

/// The system's fonts and the glyph cache. Scanning the fonts takes long
/// and they take memory, so a thread loads them once: the chrome of every
/// monitor (each its own [`TextShaper`]) shapes text with the same ones,
/// and a monitor plugged in finds them loaded. An app has them loaded ahead
/// on a thread of their own ([`preload`]).
struct Fonts {
    system: FontSystem,
    swash: SwashCache,
}

fn shared_fonts() -> Rc<RefCell<Fonts>> {
    thread_local! {
        static FONTS: Rc<RefCell<Fonts>> = Rc::new(RefCell::new(preload::take().unwrap_or_else(|| preload::load(&[]))));
    }
    FONTS.with(Rc::clone)
}

/// Pixels of a string: premultiplied RGBA, their size, and whether some
/// glyph brought colours of its own (an emoji).
pub struct Raster {
    pub px: Vec<u8>,
    pub size: (i32, i32),
    pub own_colours: bool,
}

/// Shapes and rasterizes text with system fonts; caches the widths of
/// strings, their cut ("…") forms and where a caret stands in them.
pub struct TextShaper {
    fonts: Rc<RefCell<Fonts>>,
    ui_family: String,
    mono_family: String,
    /// The window's reading families ([`TextStyle::read`] `n` is the
    /// n-th, from 1; [`Self::set_families`]).
    read_families: Vec<String>,
    widths: ByText<f32>,
    /// Places between letters and their x ([`Measure::caret_stops`]).
    stops: ByText<Rc<[(usize, f32)]>>,
    /// Strings shaped to measure them, for the tests.
    shaped: u64,
    /// Strings rasterized (for textures), for the tests and the bench.
    made: u64,
    /// Cut strings, per width limit (`f32::to_bits`).
    cuts: HashMap<u32, ByText<String>>,
    frame: u64,
}

/// Widths and cuts no frame asked for this many frames are dropped.
const EVICT_AFTER_FRAMES: u64 = 600;
/// Widths and cuts are many and cheap: sweep them now and then, not every frame.
const SWEEP_EVERY_FRAMES: u64 = 64;

impl TextShaper {
    pub fn new(ui_family: &str, mono_family: &str) -> Self {
        Self {
            fonts: shared_fonts(),
            ui_family: ui_family.to_owned(),
            mono_family: mono_family.to_owned(),
            read_families: Vec::new(),
            widths: HashMap::new(),
            stops: HashMap::new(),
            shaped: 0,
            made: 0,
            cuts: HashMap::new(),
            frame: 0,
        }
    }

    /// The window's own reading families and monospace one (`None`: the
    /// theme's): whether they changed. What was measured with the old
    /// ones is forgotten.
    pub fn set_families(&mut self, read: &[&str], mono: Option<&str>, theme_mono: &str) -> bool {
        let mono = mono.unwrap_or(theme_mono);
        if self.read_families.iter().map(String::as_str).eq(read.iter().copied()) && mono == self.mono_family {
            return false;
        }
        self.read_families = read.iter().map(|f| (*f).to_owned()).collect();
        self.mono_family = mono.to_owned();
        self.widths.clear();
        self.stops.clear();
        self.cuts.clear();
        true
    }

    pub fn end_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        if frame.is_multiple_of(SWEEP_EVERY_FRAMES) {
            sweep(&mut self.widths, frame);
            sweep(&mut self.stops, frame);
            self.cuts.retain(|_, by| {
                sweep(by, frame);
                !by.is_empty()
            });
        }
    }

    /// How many strings were rasterized so far.
    pub fn made(&self) -> u64 {
        self.made
    }

    /// Width of a string in logical px without rasterizing it. Shaping is
    /// the costly part of laying out a frame, so widths are cached.
    pub fn measure(&mut self, text: &str, style: &TextStyle) -> f32 {
        let frame = self.frame;
        let shape = Shape::of(style);
        if let Some((w, used)) = self.widths.get_mut(&shape).and_then(|m| m.get_mut(text)) {
            *used = frame;
            return *w;
        }
        let (buf, _) = self.shape(text, style, 1.0);
        self.shaped += 1;
        let w = line_width(&buf);
        self.widths.entry(shape).or_default().insert(text.to_owned(), (w, frame));
        w
    }

    /// Where a caret can stand in `text` and the x of each place, from one
    /// shaping of the whole line (not a shaping per start of it): a long
    /// pasted line costs one. Cached like widths.
    pub fn caret_stops(&mut self, text: &str, style: &TextStyle) -> Rc<[(usize, f32)]> {
        let frame = self.frame;
        let shape = Shape::of(style);
        if let Some((stops, used)) = self.stops.get_mut(&shape).and_then(|m| m.get_mut(text)) {
            *used = frame;
            return stops.clone();
        }
        let (buf, _) = self.shape(text, style, 1.0);
        self.shaped += 1;
        // Glyph bytes count from their own line's start.
        let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        let glyphs: Vec<Glyph> = buf
            .layout_runs()
            .flat_map(|run| {
                let start = starts.get(run.line_i).copied().unwrap_or(0);
                run.glyphs.iter().map(move |g| Glyph { start: start + g.start, end: start + g.end, x: g.x, w: g.w, rtl: g.level.is_rtl() })
            })
            .collect();
        let stops: Rc<[(usize, f32)]> = grapheme::stops(text, &glyphs, line_width(&buf)).into();
        self.stops.entry(shape).or_default().insert(text.to_owned(), (stops.clone(), frame));
        stops
    }

    /// `text` cut to fit `max` logical px, ending in "…" ([`ellipsize_with`]).
    /// Cut forms are cached: a long window title is cut once, not every frame.
    pub fn ellipsize(&mut self, text: &str, max: f32, style: &TextStyle) -> String {
        if self.measure(text, style) <= max {
            return text.to_owned();
        }
        let frame = self.frame;
        let shape = Shape::of(style);
        if let Some((cut, used)) = self.cuts.get_mut(&max.to_bits()).and_then(|by| by.get_mut(&shape)).and_then(|m| m.get_mut(text)) {
            *used = frame;
            return cut.clone();
        }
        let cut = ellipsize_with(text, max, |t| self.measure(t, style));
        self.cuts.entry(max.to_bits()).or_default().entry(shape).or_default().insert(text.to_owned(), (cut.clone(), frame));
        cut
    }

    fn shape(&mut self, text: &str, style: &TextStyle, scale: f64) -> (Buffer, f32) {
        let px = style.size * scale as f32;
        let line = (px * 1.3).ceil();
        let fonts = &mut *self.fonts.borrow_mut();
        let mut buf = Buffer::new(&mut fonts.system, Metrics::new(px, line));
        buf.set_size(None, None);
        let read = (style.read as usize).checked_sub(1).and_then(|i| self.read_families.get(i));
        let family = match (style.mono, read) {
            (true, _) => &self.mono_family,
            (false, Some(read)) => read,
            (false, None) => &self.ui_family,
        };
        let attrs = Attrs::new().family(Family::Name(family)).weight(Weight(style.weight)).letter_spacing(style.tracking).font_features(as_written());
        let attrs = if style.italic { attrs.style(Style::Italic) } else { attrs };
        match emoji::runs(text) {
            // «❤️» and the like in the colour emoji font, not a flat glyph of the family's.
            Some(runs) => {
                let colour = attrs.clone().family(Family::Name(emoji::FAMILY));
                let spans = runs.into_iter().map(|(range, e)| (&text[range], if e { colour.clone() } else { attrs.clone() }));
                buf.set_rich_text(spans, &attrs, Shaping::Advanced, None);
            }
            None => buf.set_text(text, &attrs, Shaping::Advanced, None),
        }
        buf.shape_until_scroll(&mut fonts.system, false);
        (buf, line)
    }

    /// `text` in `color` (RGBA8), or white glyphs for a texture shader to
    /// colour (`None`), no wider or taller than `max_px`: what is past it
    /// is cut off (a texture that big is past the GPU's limit).
    pub fn rasterize(&mut self, text: &str, style: &TextStyle, scale: f64, color: Option<[u8; 4]>, max_px: i32) -> Raster {
        self.made += 1;
        let (mut buf, line) = self.shape(text, style, scale);
        let full = (line_width(&buf).ceil() as i32 + 2).max(1);
        let (w, h) = (full.min(max_px), (line as i32).min(max_px));
        if w < full {
            tracing::warn!(chars = text.chars().count(), px = full, max_px, "a string wider than the GPU's largest texture: its end is cut off");
        }
        let mut px = vec![0u8; (w * h * 4) as usize];
        let [r, g, b, a] = color.unwrap_or([255; 4]);
        let mut own_colours = false;
        // cosmic-text hands each pixel the glyph's coverage as its alpha and
        // drops the colour's own (a dimmed title, a dead button's label), so
        // it is applied here.
        let ka = a as f32 / 255.0;
        let fonts = &mut *self.fonts.borrow_mut();
        buf.draw(&mut fonts.system, &mut fonts.swash, CtColor::rgba(r, g, b, a), |x, y, cw, ch, c| {
            let sa = c.a() as f32 / 255.0 * ka;
            if sa <= 0.0 {
                return;
            }
            // Only a colour glyph hands back other colours than asked for.
            own_colours |= (c.r(), c.g(), c.b()) != (r, g, b);
            for yy in y.max(0)..(y + ch as i32).min(h) {
                for xx in x.max(0)..(x + cw as i32).min(w) {
                    let i = ((yy * w + xx) * 4) as usize;
                    // Premultiplied "over".
                    let src = [c.r() as f32 * sa, c.g() as f32 * sa, c.b() as f32 * sa, 255.0 * sa];
                    for k in 0..4 {
                        let d = px[i + k] as f32;
                        px[i + k] = (src[k] + d * (1.0 - sa)).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        });
        Raster { px, size: (w, h), own_colours }
    }
}

/// The chrome lays out text with the rasterizer's cached widths and cuts.
impl Measure for TextShaper {
    fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
        self.measure(text, style)
    }

    fn ellipsize(&mut self, text: &str, max: f32, style: &TextStyle) -> String {
        TextShaper::ellipsize(self, text, max, style)
    }

    fn caret_stops(&mut self, text: &str, style: &TextStyle) -> Vec<(usize, f32)> {
        TextShaper::caret_stops(self, text, style).to_vec()
    }
}

/// Text is drawn as it is written: no contextual alternates (`calt`).
/// Both of NovaOS's families turn `->`, `-->`, `!=` and the like into
/// arrows and signs through them (Inter into one glyph, JetBrains Mono
/// into ligature parts), so a quote of code or an HTML comment in a chat
/// message would not read as the file it came from (#776). Standard
/// ligatures (`liga`, «fi») stay: they change no character's look.
fn as_written() -> FontFeatures {
    let mut features = FontFeatures::new();
    features.disable(FeatureTag::CONTEXTUAL_ALTERNATES);
    features
}

fn line_width(buf: &Buffer) -> f32 {
    buf.layout_runs().map(|r| r.line_w).fold(0.0, f32::max)
}

/// Drop entries no frame asked for recently.
fn sweep<T>(by: &mut ByText<T>, frame: u64) {
    by.retain(|_, m| {
        m.retain(|_, (_, used)| frame - *used < EVICT_AFTER_FRAMES);
        !m.is_empty()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Color;

    const ANY: i32 = i32::MAX;

    fn style(color: Color) -> TextStyle {
        TextStyle { size: 14.0, weight: 600, color, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    #[test]
    fn a_faded_colour_fades_the_glyphs() {
        let mut t = TextShaper::new("Inter", "JetBrains Mono");
        let densest = |r: Raster| r.px.as_chunks::<4>().0.iter().map(|p| p[3]).max().unwrap_or(0) as f32;
        let full = densest(t.rasterize("Копировать", &style(Color::rgba(0.1, 0.1, 0.2, 1.0)), 1.0, Some(Color::rgba(0.1, 0.1, 0.2, 1.0).to_rgba8()), ANY));
        let dim = densest(t.rasterize("Копировать", &style(Color::rgba(0.1, 0.1, 0.2, 0.45)), 1.0, Some(Color::rgba(0.1, 0.1, 0.2, 0.45).to_rgba8()), ANY));
        assert!(full > 200.0, "the glyphs are drawn: {full}");
        assert!((dim / full - 0.45).abs() < 0.02, "{dim} of {full}");
    }

    /// White glyphs coloured the way the ink shader does it come out as
    /// the glyphs rasterized in that colour, to a step of 8-bit rounding.
    #[test]
    fn white_glyphs_inked_are_the_glyphs_in_their_colour() {
        let mut t = TextShaper::new("Inter", "JetBrains Mono");
        let s = style(Color::WHITE);
        // Plain letters most fonts have: a machine without them (a CI
        // runner with few fonts) may draw some in a colour font instead.
        let text = "Settings Wi-Fi 5 GHz Настройки";
        let mask = t.rasterize(text, &s, 2.0, None, ANY);
        if mask.own_colours {
            eprintln!("skipped: this system's fonts draw {text:?} in colour");
            return;
        }
        for c in [Color::hex(0x4B5DDF), Color::rgba(0.1, 0.1, 0.2, 0.45), Color::rgba(1.0, 1.0, 1.0, 0.7), Color::hex(0xE3578E)] {
            let rgba = c.to_rgba8();
            let painted = t.rasterize(text, &s, 2.0, Some(rgba), ANY);
            assert_eq!(painted.size, mask.size);
            // The shader: `ink` (premultiplied, from the 8-bit colour) times coverage.
            let ka = rgba[3] as f32 / 255.0;
            let ink = [rgba[0] as f32 / 255.0 * ka, rgba[1] as f32 / 255.0 * ka, rgba[2] as f32 / 255.0 * ka, ka];
            let worst = mask
                .px
                .as_chunks::<4>()
                .0
                .iter()
                .zip(painted.px.as_chunks::<4>().0)
                .flat_map(|(m, p)| (0..4).map(move |k| ((ink[k] * m[3] as f32).round() - p[k] as f32).abs()))
                .fold(0.0, f32::max);
            assert!(worst <= 1.0, "{c:?}: off by {worst}");
        }
    }

    /// An emoji is drawn in its own colours when the system has a colour
    /// emoji font (Noto Color Emoji, CBDT): the glyph comes back with
    /// `own_colours` and pixels of several hues, whatever colour the
    /// text asked for — the GPU then draws it as it is, not inked.
    #[test]
    fn an_emoji_keeps_its_own_colours() {
        if !std::path::Path::new("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf").exists() {
            eprintln!("skipped: no Noto Color Emoji here (fonts-noto-color-emoji)");
            return;
        }
        let mut t = TextShaper::new("Inter", "JetBrains Mono");
        for emoji in ["👍", "❤️", "🔥", "🤔", "😕", "👎", "Да ❤️"] {
            let r = t.rasterize(emoji, &style(Color::WHITE), 2.0, None, ANY);
            assert!(r.own_colours, "{emoji} in colour");
            let hues: std::collections::HashSet<[u8; 3]> = r.px.as_chunks::<4>().0.iter().filter(|p| p[3] > 200).map(|p| [p[0] / 32, p[1] / 32, p[2] / 32]).collect();
            assert!(hues.len() > 3, "{emoji}: more than one colour, {} found", hues.len());
        }
    }

    #[test]
    fn a_string_past_the_gpus_limit_is_cut_to_it() {
        let mut t = TextShaper::new("Inter", "JetBrains Mono");
        let r = t.rasterize(&"очень длинная строка ".repeat(50), &style(Color::WHITE), 2.0, None, 512);
        assert_eq!(r.size.0, 512);
        assert_eq!(r.px.len(), (512 * r.size.1 * 4) as usize);
        assert!(r.px.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "what fits is drawn");
    }

    #[test]
    fn every_monitor_shapes_with_the_fonts_loaded_once() {
        let (mut left, mut right) = (TextShaper::new("Inter", "JetBrains Mono"), TextShaper::new("Inter", "JetBrains Mono"));
        assert!(Rc::ptr_eq(&left.fonts, &right.fonts), "one font database for both");
        let style = TextStyle { size: 13.0, weight: 500, color: Color::rgba(0.0, 0.0, 0.0, 1.0), mono: false, read: 0, tracking: 0.0, italic: false };
        assert_eq!(left.measure("Терминал", &style), right.measure("Терминал", &style));
    }

    /// The glyphs `text` is set in, in order.
    fn glyphs(t: &mut TextShaper, text: &str, style: &TextStyle) -> Vec<u16> {
        let (buf, _) = t.shape(text, style, 1.0);
        buf.layout_runs().flat_map(|r| r.glyphs.iter().map(|g| g.glyph_id)).collect()
    }

    /// `-->` is set as its three characters, each as it looks alone, in
    /// the UI's family and in the monospace (#776).
    #[test]
    fn arrows_of_dashes_stay_as_written() {
        let mut t = TextShaper::new("Inter", "JetBrains Mono");
        for mono in [false, true] {
            let s = TextStyle { size: 14.0, weight: 400, color: Color::WHITE, mono, read: 0, tracking: 0.0, italic: false };
            let alone: Vec<u16> = ["-", "-", ">", " ", "!", "="].iter().flat_map(|c| glyphs(&mut t, c, &s)).collect();
            assert_eq!(glyphs(&mut t, "--> !=", &s), alone, "mono: {mono}");
            let comment = glyphs(&mut t, "<!-- sandbox test -->", &s);
            assert_eq!(comment.len(), "<!-- sandbox test -->".len(), "a glyph per character, mono: {mono}");
        }
    }

    #[test]
    fn caret_stops_shape_a_line_once() {
        let mut t = TextShaper::new("Inter", "JetBrains Mono");
        let style = TextStyle { size: 14.0, weight: 400, color: Color::rgba(0.0, 0.0, 0.0, 1.0), mono: false, read: 0, tracking: 0.0, italic: false };
        let line = "Запусти sudo bash ~/format.sh 👍🏽 🇷🇺 и\u{306}од ".repeat(40);
        let stops = t.caret_stops(&line, &style);
        assert_eq!(t.shaped, 1, "one shaping for {} places", stops.len());
        assert_eq!(stops.iter().map(|s| s.0).collect::<Vec<_>>(), grapheme::boundaries(&line).collect::<Vec<_>>(), "a place between every two letters");
        assert!(stops.windows(2).all(|w| w[1].1 >= w[0].1), "left to right");
        t.caret_stops(&line, &style);
        assert_eq!(t.shaped, 1, "the next frame finds them cached");
        // The x of a place is about the width of the text before it.
        let at = "Запусти sudo".len();
        let x = stops.iter().find(|s| s.0 == at).unwrap().1;
        let w = t.measure("Запусти sudo", &style);
        assert!((x - w).abs() < 1.0, "{x} vs {w}");
        assert!((stops.last().unwrap().1 - t.measure(&line, &style)).abs() < 0.01, "the end is the line's width");
    }
}
