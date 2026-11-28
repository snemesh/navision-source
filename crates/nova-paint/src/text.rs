// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use nova_theme::Color;

#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextStyle {
    /// Font size in logical px.
    pub size: f32,
    pub weight: u16,
    pub color: Color,
    pub mono: bool,
    /// A reading family of the window's own: 0 is the UI's; `n` the n-th
    /// of those the window chose (`nova_app::App::fonts`) — what it reads
    /// at length (the Помощник's answers) in the font its user picked.
    /// The UI's again where the window has no n-th. `mono` wins over it.
    #[cfg_attr(feature = "serde", serde(default))]
    pub read: u8,
    /// Letter spacing in em (CSS `letter-spacing`).
    pub tracking: f32,
    /// The italic face of the family (emphasis in the Помощник's answers).
    pub italic: bool,
}

/// Text width measurement, implemented by the text rasterizer
/// (`nova_render::TextRasterizer`) and by layout tests.
pub trait Measure {
    fn text_width(&mut self, text: &str, style: &TextStyle) -> f32;

    /// Every place a caret can stand in one line `text` (between letters,
    /// [`nova_edit::grapheme`]) and its x: (byte, x), the end included.
    /// The rasterizer shapes the line once; this default measures every
    /// start of it, which only tests can afford.
    fn caret_stops(&mut self, text: &str, style: &TextStyle) -> Vec<(usize, f32)> {
        nova_edit::grapheme::boundaries(text).map(|i| (i, if i == 0 { 0.0 } else { self.text_width(&text[..i], style) })).collect()
    }

    /// `text` cut with "…" to fit `max`; the rasterizer caches the cut.
    fn ellipsize(&mut self, text: &str, max: f32, style: &TextStyle) -> String {
        ellipsize_with(text, max, |t| self.text_width(t, style))
    }
}

/// The longest start of `text` that, followed by "…", is at most `max`
/// wide; `text` itself when it fits. It is cut between letters, never
/// inside one (👍🏽, 🇷🇺). `width` measures a string.
pub fn ellipsize_with(text: &str, max: f32, mut width: impl FnMut(&str) -> f32) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    let cuts: Vec<usize> = nova_edit::grapheme::boundaries(text).collect();
    let (mut lo, mut hi) = (0, cuts.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(&format!("{}…", &text[..cuts[mid]])) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    format!("{}…", &text[..cuts[lo]])
}

/// What a one-line field shows of its text in `width`: indexes of the
/// first and the last of its `stops` ([`Measure::caret_stops`]) drawn,
/// stop `caret` among them and as many after it as fit. Linear in the
/// stops: no measuring.
pub fn field_span(stops: &[(usize, f32)], caret: usize, width: f32) -> (usize, usize) {
    let Some(last) = stops.len().checked_sub(1) else { return (0, 0) };
    let caret = caret.min(last);
    let x = |k: usize| stops[k].1;
    let first = (0..=caret).find(|&k| x(caret) - x(k) <= width).unwrap_or(caret);
    let end = (caret..=last).take_while(|&k| x(k) - x(first) <= width).last().unwrap_or(caret);
    (first, end)
}

#[cfg(test)]
mod tests {
    use super::{ellipsize_with, field_span};

    fn width(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    #[test]
    fn ellipsize_keeps_what_fits_and_cuts_the_rest() {
        assert_eq!(ellipsize_with("short", 50.0, width), "short");
        assert_eq!(ellipsize_with("a longer title", 50.0, width), "a lo…");
        assert_eq!(ellipsize_with("abc", 5.0, width), "…");
    }

    #[test]
    fn ellipsize_never_cuts_inside_a_letter() {
        // Every code point 10 wide: the thumb with its skin tone is 20.
        assert_eq!(ellipsize_with("ab👍🏽cd", 45.0, width), "ab…", "not the thumb without its tone");
        assert_eq!(ellipsize_with("ab👍🏽cd", 55.0, width), "ab👍🏽…");
        assert_eq!(ellipsize_with("🇷🇺🇷🇺🇷🇺", 35.0, width), "🇷🇺…", "whole flags");
        assert_eq!(ellipsize_with("и\u{306}и\u{306}и\u{306}", 35.0, width), "и\u{306}…");
    }

    #[test]
    fn a_field_shows_the_caret_and_what_fits_after_it() {
        let stops: Vec<(usize, f32)> = (0..=10).map(|i| (i, i as f32 * 10.0)).collect();
        assert_eq!(field_span(&stops, 0, 35.0), (0, 3), "from the start");
        assert_eq!(field_span(&stops, 10, 35.0), (7, 10), "the caret at the end: the end shows");
        assert_eq!(field_span(&stops, 5, 200.0), (0, 10), "all of it fits");
        assert_eq!(field_span(&stops, 99, 35.0), (7, 10), "a caret past the end: at the end");
        assert_eq!(field_span(&[], 0, 35.0), (0, 0));
    }

    struct Mono;
    impl super::Measure for Mono {
        fn text_width(&mut self, text: &str, _: &super::TextStyle) -> f32 {
            width(text)
        }
    }

    #[test]
    fn caret_stops_stand_between_letters() {
        let style = super::TextStyle { size: 10.0, weight: 400, color: nova_theme::Color::rgba(0.0, 0.0, 0.0, 1.0), mono: false, read: 0, tracking: 0.0, italic: false };
        use super::Measure;
        assert_eq!(Mono.caret_stops("a👍🏽", &style), [(0, 0.0), (1, 10.0), (1 + "👍🏽".len(), 30.0)]);
        assert_eq!(Mono.caret_stops("", &style), [(0, 0.0)]);
    }
}
