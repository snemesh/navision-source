// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Охрана»'s word in the transcript: a card after the step it is about —
//! a bar of its weight (danger for likely harm, warning for a look), a lock,
//! «Охрана» and what it is, the file and line or the command's words, and
//! why it matters. It asks nothing: the agent goes on, the user decides
//! (`docs/BRAIN-UI.md`, «Охрана»).

use crate::words::transcript as w;
use super::super::{g, B};
use crate::ui::wrap::Wraps;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::guard::{By, Finding, Severity};
use nova_paint::{Icon, PlateStyle, TextStyle};

/// A line of the card's words.
const LINE: f32 = 18.0;
/// The most lines of why it matters: the rest is in the agent's own step.
const DETAIL_LINES: usize = 4;
/// Across from the card's edge to its words.
const INSET: f32 = 18.0;

/// What the card shows under its head: where (a file and line), the words
/// it is about and why it matters, laid out `width` wide.
pub(super) struct Laid {
    pub at: Option<String>,
    pub excerpt: Option<String>,
    pub detail: Vec<String>,
}

/// Lay `f` out for a card `width` wide in `style` (the quiet one).
pub(super) fn lay(f: &Finding, width: f32, style: &TextStyle, wraps: &mut Wraps, m: &mut dyn Measure) -> Laid {
    let at = f.path.as_deref().map(|p| {
        let p = nova_paths::xdg::tilde(p);
        f.line.map_or(p.to_string(), |l| format!("{p}:{l}"))
    });
    let excerpt = (!f.excerpt.is_empty()).then(|| f.excerpt.lines().next().unwrap_or_default().to_string());
    let mut detail: Vec<String> = f.detail.lines().flat_map(|l| wraps.wrap(l, width - 2.0 * INSET, style, m)).collect();
    if detail.len() > DETAIL_LINES {
        detail.truncate(DETAIL_LINES);
        if let Some(l) = detail.last_mut() {
            l.push('…');
        }
    }
    Laid { at, excerpt, detail }
}

/// The card's height.
pub(super) fn height(l: &Laid) -> f32 {
    14.0 + 22.0 + [&l.at, &l.excerpt].iter().filter(|x| x.is_some()).count() as f32 * g::CODE_LINE + l.detail.len() as f32 * LINE + 12.0
}

/// The card of `f` in `r`.
pub(super) fn card(b: &mut B, f: &Finding, l: &Laid, r: RectF, m: &mut dyn Measure) {
    b.raised("guard", r, 12.0);
    let color = match f.severity {
        Severity::High => b.theme.accent.danger,
        Severity::Medium => b.theme.accent.warning,
        Severity::Note => b.text2(),
    };
    b.plate("guard-bar", RectF::new(r.x + 1.0, r.y + 12.0, 3.0, r.h - 24.0), PlateStyle::fill(1.5, color, color));
    let mut y = r.y + 14.0;
    b.icon(RectF::new(r.x + INSET, y + 4.0, 14.0, 14.0), Icon::Lock, color);
    let who = match f.by {
        By::Rules => w::guard(),
        By::Review => w::guard_review(),
        By::Observer => w::observer(),
    };
    let ws = b.ts(12.5, 600, color);
    let who_w = m.text_width(who, &ws);
    b.line(r.x + INSET + 20.0, y, 22.0, who, ws);
    let hs = b.ts(13.5, 600, b.text1());
    let x = r.x + INSET + 20.0 + who_w + 8.0;
    b.line(x, y, 22.0, m.ellipsize(&f.title, r.x + r.w - INSET - x, &hs), hs);
    y += 22.0;
    let ms = b.mono(12.0, b.text2());
    for words in [&l.at, &l.excerpt].into_iter().flatten() {
        b.line(r.x + INSET, y, g::CODE_LINE, m.ellipsize(words, r.w - 2.0 * INSET, &ms), ms);
        y += g::CODE_LINE;
    }
    let ns = b.ts(12.5, 400, b.text2());
    for line in &l.detail {
        b.line(r.x + INSET, y, LINE, line.clone(), ns);
        y += LINE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::TextStyle;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn finding() -> Finding {
        Finding { rule: "secret.aws".into(), severity: Severity::High, title: "Ключ AWS в файле".into(), detail: "Слово ".repeat(80), path: Some("/p/.env".into()), line: Some(2), excerpt: "AKIA…DFGH".into(), call: None, by: By::Rules }
    }

    #[test]
    fn the_card_says_where_and_why_and_grows_with_its_words() {
        let style = TextStyle { size: 12.5, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let mut wraps = Wraps::default();
        let full = lay(&finding(), 500.0, &style, &mut wraps, &mut Mono);
        assert_eq!((full.at.as_deref(), full.excerpt.as_deref()), (Some("/p/.env:2"), Some("AKIA…DFGH")));
        assert_eq!(full.detail.len(), DETAIL_LINES, "long words are cut");
        assert!(full.detail.last().unwrap().ends_with('…'));
        let bare = lay(&Finding { path: None, excerpt: String::new(), detail: String::new(), ..finding() }, 500.0, &style, &mut wraps, &mut Mono);
        assert!(height(&bare) < height(&full));
    }
}
