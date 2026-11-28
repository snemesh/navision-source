// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wrapped paragraphs of the transcript kept for the next layout, and
//! what joins wrapped lines when copied. The wrapping itself (greedy by
//! words, long words split between letters) is `nova_paint::wrap`.

use crate::select::Join;
use nova_app::Measure;
use nova_paint::TextStyle;
use nova_brain::pass_cache::PassCache;
use std::hash::{DefaultHasher, Hash, Hasher};

/// Paragraphs kept before the cache drops those the last layout did not use.
const KEEP: usize = 4096;

/// Wrapped lines of paragraphs by text, width and style. When full it drops
/// only what the current layout pass has not used, and grows when that pass
/// uses more: one pass never wraps the same paragraph twice ([`PassCache`]).
pub(super) struct Wraps {
    lines: PassCache<u64, Vec<String>>,
    /// What tells the window's fonts apart (a probe's measured width): a
    /// style names its family only by number, and the user changes which
    /// font that is (#2277).
    fonts: u32,
    /// Paragraphs wrapped (not found here), for the tests.
    pub(super) wrapped: usize,
}

impl Default for Wraps {
    fn default() -> Self {
        Self { lines: PassCache::new(KEEP), fonts: 0, wrapped: 0 }
    }
}

impl Wraps {
    /// A new layout pass begins, with the fonts `fonts` tells apart
    /// (a probe text's width): lines wrapped in other fonts are not these.
    pub(super) fn next_pass(&mut self, fonts: f32) {
        self.fonts = fonts.to_bits();
        self.lines.next_pass();
    }

    /// Wrapped lines of a paragraph.
    pub(super) fn wrap(&mut self, text: &str, max: f32, st: &TextStyle, m: &mut dyn Measure) -> Vec<String> {
        let mut h = DefaultHasher::new();
        (text, max.to_bits(), st.size.to_bits(), st.weight, st.mono, st.read, st.tracking.to_bits(), st.italic, self.fonts).hash(&mut h);
        let key = h.finish();
        if let Some(lines) = self.lines.get(&key) {
            return lines.clone();
        }
        let lines: Vec<String> = nova_paint::wrap::ranges(text, max, st, m).into_iter().map(|r| text[r].trim_end().to_string()).collect();
        self.wrapped += 1;
        self.lines.insert(key, lines.clone());
        lines
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.lines.len()
    }
}

/// The wrapped `lines` of `text` with what joins each to the one before when
/// copied: `first` for the first, then a space where the line broke at one
/// and nothing where a word too long for a line was split.
pub(super) fn joined(text: &str, lines: Vec<String>, first: Join) -> Vec<(String, Join)> {
    let mut pos = 0;
    let mut out = Vec::with_capacity(lines.len());
    for (k, line) in lines.into_iter().enumerate() {
        let rest = text.get(pos..).unwrap_or_default();
        let gap = if k == 0 { 0 } else { rest.len() - rest.trim_start_matches(char::is_whitespace).len() };
        pos += gap + line.len();
        let join = match (k, gap) {
            (0, _) => first,
            (_, 0) => Join::Glue,
            _ => Join::Space,
        };
        out.push((line, join));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Color;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn style() -> TextStyle {
        TextStyle { size: 10.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    #[test]
    fn a_full_cache_drops_only_what_the_pass_did_not_use() {
        let (st, mut w) = (style(), Wraps::default());
        let texts: Vec<String> = (0..KEEP + 10).map(|i| format!("paragraph {i}")).collect();
        // One pass wraps more paragraphs than the cache keeps: none of them
        // is dropped while the pass runs, so none is wrapped twice.
        w.next_pass(0.0);
        for t in &texts {
            w.wrap(t, 60.0, &st, &mut Mono);
        }
        for t in &texts {
            w.wrap(t, 60.0, &st, &mut Mono);
        }
        assert_eq!(w.wrapped, texts.len());
        // A later pass of a few: the old ones go once the cache fills up.
        w.next_pass(0.0);
        let wrapped = w.wrapped;
        w.wrap(&texts[0], 60.0, &st, &mut Mono);
        assert_eq!(w.wrapped, wrapped, "kept from the pass before");
        for i in 0..2 * KEEP {
            w.wrap(&format!("new {i}"), 60.0, &st, &mut Mono);
        }
        assert!(w.len() <= 2 * (KEEP + 10), "bounded: {}", w.len());
        let wrapped = w.wrapped;
        w.wrap(&texts[0], 60.0, &st, &mut Mono);
        assert_eq!(w.wrapped, wrapped, "what this pass used stays");
    }

    #[test]
    fn wrapped_lines_know_whether_they_broke_at_a_space() {
        let text = "one two /home/dev/projects/NovaOS";
        let lines = vec!["one two".to_string(), "/home/dev/".to_string(), "projects/NovaOS".to_string()];
        let joins: Vec<Join> = joined(text, lines, Join::Para).into_iter().map(|(_, j)| j).collect();
        assert_eq!(joins, [Join::Para, Join::Space, Join::Glue]);
        let indented = joined("  - a b", vec!["  - a".into(), "b".into()], Join::Break);
        assert_eq!(indented[1].1, Join::Space, "leading spaces of the first line are its own");
    }

    struct Wide;
    impl Measure for Wide {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size
        }
    }

    #[test]
    fn another_reading_font_wraps_anew() {
        // «Внешний вид» changed the reading font: the style is the same
        // (`read` 1, the same size), its measure is not (#2277).
        let st = TextStyle { read: 1, ..style() };
        let mut w = Wraps::default();
        w.next_pass(Mono.text_width("Mw", &st));
        assert_eq!(w.wrap("один два три", 70.0, &st, &mut Mono).len(), 1);
        w.next_pass(Wide.text_width("Mw", &st));
        assert!(w.wrap("один два три", 70.0, &st, &mut Wide).len() > 1, "the wider font's own lines");
        // A style of another family or spacing is another paragraph too.
        let wrapped = w.wrapped;
        w.wrap("один два три", 70.0, &TextStyle { read: 2, ..st }, &mut Wide);
        w.wrap("один два три", 70.0, &TextStyle { tracking: 0.1, ..st }, &mut Wide);
        assert_eq!(w.wrapped, wrapped + 2);
    }
}
