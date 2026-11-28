// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The one palette of code (the UI kit's editor): how each [`Kind`] is
//! drawn, as theme roles and fixed light/dark colours, so Помощник's code
//! blocks and the editor colour code alike. The window turns an [`Ink`]
//! into its theme's colour.

use crate::Kind;

/// A colour of code, by role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// The text colour.
    Text,
    /// The secondary text colour.
    Secondary,
    /// The text colour at 0.72 alpha.
    Punctuation,
    /// The theme's success and danger accents.
    Success,
    Danger,
    /// A fixed colour (`0xRRGGBB`) for light and dark themes.
    Hex { light: u32, dark: u32 },
}

/// How a kind is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paint {
    pub ink: Ink,
    pub italic: bool,
    pub weight: u16,
}

const fn hex(light: u32, dark: u32) -> Paint {
    Paint { ink: Ink::Hex { light, dark }, italic: false, weight: 400 }
}

const fn role(ink: Ink) -> Paint {
    Paint { ink, italic: false, weight: 400 }
}

/// Keywords violet, strings green, functions and types blue, comments
/// secondary and italic; Markdown's headings and strong text bold, its
/// emphasis italic, its links in the link colour.
pub const fn paint(kind: Kind) -> Paint {
    match kind {
        Kind::Plain | Kind::Operator => role(Ink::Text),
        Kind::Keyword | Kind::Tag => hex(0x7C5CFF, 0xB79CFF),
        Kind::Str | Kind::Code => hex(0x2E9E78, 0x7FE0B8),
        Kind::Escape => hex(0x0E8A8A, 0x6FE3E3),
        Kind::Function => hex(0x3B82D6, 0x8EC5FF),
        Kind::Type => hex(0x2F6FB8, 0x9AD0FF),
        Kind::Property => hex(0x4A63C8, 0xA9B8FF),
        Kind::Comment => Paint { italic: true, ..role(Ink::Secondary) },
        Kind::Number => hex(0xC8501E, 0xFFB37A),
        Kind::Attribute | Kind::Special => hex(0xA8660B, 0xF2C46D),
        Kind::Punctuation => role(Ink::Punctuation),
        Kind::Heading => Paint { weight: 700, ..hex(0x5B3FD9, 0xC4B0FF) },
        Kind::Strong => Paint { weight: 700, ..role(Ink::Text) },
        Kind::Emphasis => Paint { italic: true, ..role(Ink::Text) },
        Kind::Link => hex(0x2563EB, 0x8EC5FF),
        Kind::Added => role(Ink::Success),
        Kind::Removed => role(Ink::Danger),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_sane_paint() {
        for k in Kind::ALL {
            let p = paint(k);
            assert!(p.weight == 400 || p.weight == 700, "{k:?}");
            if let Ink::Hex { light, dark } = p.ink {
                assert!(light <= 0xFF_FFFF && dark <= 0xFF_FFFF && light != dark, "{k:?}");
            }
        }
    }

    #[test]
    fn the_kit_colours() {
        assert_eq!(paint(Kind::Keyword).ink, Ink::Hex { light: 0x7C5CFF, dark: 0xB79CFF });
        assert_eq!(paint(Kind::Function).ink, Ink::Hex { light: 0x3B82D6, dark: 0x8EC5FF });
        assert_eq!(paint(Kind::Comment), Paint { ink: Ink::Secondary, italic: true, weight: 400 });
        assert_eq!(paint(Kind::Heading).weight, 700);
        assert_eq!(paint(Kind::Added).ink, Ink::Success);
        assert_ne!(paint(Kind::Type), paint(Kind::Function));
    }
}
