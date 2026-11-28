// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the conversation reads, as the Помощник's «Внешний вид» chose
//! (`nova_settings::assistant_look`): the answers and the user's messages
//! in the chosen font and size, the gaps between them as dense as chosen,
//! the agent's work folded or whole.
//! The rest of the window keeps its own sizes; all of it grows with the zoom.

use nova_paint::TextStyle;
use nova_settings::assistant_look::{AssistantLook, ChatFont, WorkShown, KEY, SIZE_DEFAULT};

/// What the drawing takes of the choice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Read {
    /// The reading family: [`TextStyle::read`] in a window whose reading
    /// families are [`ChatFont::FAMILIES`].
    pub font: u8,
    /// The text size, pt.
    pub size: f32,
    /// The gaps between messages, as a share of the usual ones.
    pub gap: f32,
    /// The agent's work shows whole, not folded to a line per run («Ход работы: Целиком»).
    pub whole: bool,
}

impl Default for Read {
    fn default() -> Self {
        Read { font: 0, size: SIZE_DEFAULT, gap: 1.0, whole: false }
    }
}

impl Read {
    pub fn of(look: &AssistantLook) -> Read {
        Read { font: look.font.read(), size: look.size(), gap: look.density.gap(), whole: look.work == WorkShown::Whole }
    }

    /// How much larger than usual the conversation's text is.
    pub fn k(&self) -> f32 {
        self.size / SIZE_DEFAULT
    }

    /// `base`, a style laid out at the usual size, in the chosen font and size.
    pub fn style(&self, base: TextStyle) -> TextStyle {
        TextStyle { read: self.font, size: base.size * self.k(), ..base }
    }
}

/// «Внешний вид» in the settings file's text; the usual look without it.
pub fn look_in(settings: &str) -> AssistantLook {
    let value = serde_json::from_str::<serde_json::Value>(settings).ok();
    value.and_then(|v| v.get(KEY).cloned()).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

/// The families the window hands its toolkit (`nova_app::App::fonts`).
pub fn families() -> &'static [&'static str] {
    &ChatFont::FAMILIES
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Color;

    #[test]
    fn the_file_s_choice_is_read() {
        let look = look_in(r#"{"theme":"dark","assistant_look":{"font":"serif","size":18,"density":"compact"}}"#);
        let r = Read::of(&look);
        assert_eq!((r.font, r.size), (1, 18.0));
        assert!(r.gap < 1.0);
        assert_eq!(Read::of(&look_in("{}")), Read::default());
        assert_eq!(families()[usize::from(r.font) - 1], "PT Serif");
        assert!(!r.whole && Read::of(&look_in(r#"{"assistant_look":{"work":"whole"}}"#)).whole);
    }

    #[test]
    fn styles_grow_with_the_size() {
        let base = TextStyle { size: 14.0, weight: 500, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let r = Read { font: 2, size: 21.0, gap: 1.0, whole: false };
        let s = r.style(base);
        assert_eq!((s.size, s.read, s.weight), (21.0, 2, 500));
        assert_eq!(Read::default().style(base), base);
    }
}
