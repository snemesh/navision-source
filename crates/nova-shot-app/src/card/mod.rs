// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The AI arrow's card (who answers, with which prompt, the answer, what
//! to do with it), where it stands ([`layout`]) and the sheet where the
//! user writes their own prompt ([`sheet`]).

pub mod layout;
mod sheet;

use crate::{
    ai::{Analyst, State},
    ui::{Act, Ui},
};
use layout::{Layout, Place, Tone, HEAD, INSET, LINE};
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, TextStyle, Tint};
use nova_theme::Color;
use std::time::Instant;

const TEXT: f32 = 13.5;

pub(crate) fn text_style(color: Color) -> TextStyle {
    TextStyle { size: TEXT, weight: 400, color, mono: false, read: 0, tracking: 0.0, italic: false }
}

/// The answer as the card shows it: Markdown's emphasis and heading
/// marks dropped (the clipboard and the `.md` keep them).
pub fn plain(text: &str) -> String {
    text.lines()
        .map(|l| {
            let t = l.trim_start();
            let t = if t.starts_with('#') { t.trim_start_matches('#').trim_start() } else { l };
            t.replace("**", "").replace("__", "").replace('`', "")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl Ui<'_> {
    /// The card as `l` lays it out: ✦, who answers and with which prompt
    /// (a click opens the prompts), how it goes, fold and close, the
    /// answer with a scrollbar when it is longer, the buttons. Returns
    /// where the prompt's name is, for the menu to hang from.
    pub fn card(&mut self, l: &Layout, a: &Analyst, prompt: &str, now: Instant, m: &mut dyn Measure) -> RectF {
        let r = l.rect;
        let (style, drops) = (self.glass(22.0), self.glass_drops());
        self.raised("card", r, style, &drops);
        self.hit(r, Act::Card);
        let anchor = self.card_head(l, a, prompt, now, m);
        if l.place != Place::Folded {
            self.card_text(l, a.scroll);
            self.card_buttons(l, m);
        }
        anchor
    }

    fn card_head(&mut self, l: &Layout, a: &Analyst, prompt: &str, now: Instant, m: &mut dyn Measure) -> RectF {
        let r = l.rect;
        let violet = self.theme.accent.focus_on;
        let ic = RectF::new(r.x + 14.0, r.y + 11.0, 24.0, 24.0);
        self.plate("card-ic", ic, PlateStyle::fill(12.0, violet[0], violet[1]));
        self.icon(RectF::new(ic.x + 5.0, ic.y + 5.0, 14.0, 14.0), Icon::Spark, self.theme.accent.on_accent);
        let who = self.ts(14.0, 600, self.p.text);
        let label = if a.label.is_empty() { "AI".to_owned() } else { a.label.clone() };
        let lw = m.text_width(&label, &who);
        self.out.push(Prim::Text { pos: (ic.x + 34.0, r.y + (HEAD - 14.0 * 1.3) / 2.0), text: label, style: who });
        // Close, then fold, from the right: round glass of size S.
        let s = Size::S.height();
        let close = RectF::new(r.x + r.w - 14.0 - s, r.y + (HEAD - s) / 2.0, s, s);
        let fold = RectF::new(close.x - 6.0 - s, close.y, s, s);
        let unfold = l.place == Place::Folded;
        for (b, icon, act) in [(fold, if unfold { Icon::ChevronUp } else { Icon::ChevronDown }, Act::AiFold), (close, Icon::Close, Act::AiClose)] {
            self.round("card-head-btn", b, Tint::Clear, act);
            self.icon(RectF::new(b.x + (s - 12.0) / 2.0, b.y + (s - 12.0) / 2.0, 12.0, 12.0), icon, self.p.text_secondary);
        }
        // The prompt's name, cut to the room left; a click opens the prompts.
        let pst = self.ts(13.0, 500, self.p.text_secondary);
        let px = ic.x + 34.0 + lw + 6.0;
        let shown = m.ellipsize(&format!("· {prompt}"), (fold.x - 12.0 - 18.0 - px).max(24.0), &pst);
        let pw = m.text_width(&shown, &pst);
        let anchor = RectF::new(px - 6.0, r.y + 9.0, pw + 30.0, HEAD - 18.0);
        self.lit(anchor, 8.0);
        self.out.push(Prim::Text { pos: (px, r.y + (HEAD - 13.0 * 1.3) / 2.0), text: shown, style: pst });
        self.icon(RectF::new(px + pw + 4.0, r.y + (HEAD - 14.0) / 2.0, 14.0, 14.0), Icon::ChevronDown, self.p.text_secondary);
        self.hit(anchor, Act::Preset);
        // How it goes, where there is room for it.
        let status = match &a.state {
            State::Waiting => "сохраняю снимок…".to_owned(),
            State::Running => format!("смотрит на снимок… {} с", a.elapsed(now)),
            State::Done => "готово, скопировано".to_owned(),
            State::Failed(_) | State::Idle => String::new(),
        };
        let st = self.ts(12.5, 500, self.p.text_secondary);
        let sw = m.text_width(&status, &st);
        if !status.is_empty() && fold.x - 12.0 - sw >= anchor.x + anchor.w + 8.0 {
            self.out.push(Prim::Text { pos: (fold.x - 12.0 - sw, r.y + (HEAD - 12.5 * 1.3) / 2.0), text: status, style: st });
        }
        anchor
    }

    /// The lines shown at `scroll`, and a scrollbar when there are more.
    fn card_text(&mut self, l: &Layout, scroll: f32) {
        let r = l.rect;
        let color = match l.tone {
            Tone::Answer => self.p.text,
            Tone::Quiet => self.p.text_secondary,
            Tone::Failure => self.theme.accent.danger,
        };
        let st = text_style(color);
        let (top, first) = (l.text_top(), l.first(scroll));
        // Lines the text's edges run through are drawn cut.
        self.out.push(Prim::Clip(Some(RectF::new(r.x, top, r.w, l.rows as f32 * LINE))));
        for (i, line) in l.lines.iter().enumerate().skip(first).take(l.rows + 1) {
            self.out.push(Prim::Text { pos: (r.x + INSET, top + i as f32 * LINE - scroll), text: line.clone(), style: st });
        }
        self.out.push(Prim::Clip(None));
        if l.lines.len() > l.rows {
            let track = RectF::new(r.x + r.w - 9.0, top + 2.0, 3.0, l.rows as f32 * LINE - 4.0);
            let n = l.lines.len() as f32;
            let thumb = RectF::new(track.x, track.y + track.h * scroll / (n * LINE), track.w, (track.h * l.rows as f32 / n).max(16.0));
            let ink = self.p.text_secondary.with_alpha(0.35);
            self.plate("card-scroll", thumb, PlateStyle::fill(1.5, ink, ink));
        }
    }

    fn card_buttons(&mut self, l: &Layout, m: &mut dyn Measure) {
        let accent = self.theme.accent.chosen[1];
        for b in &l.buttons {
            let tint = if b.primary { Tint::Accent(accent) } else { Tint::Clear };
            self.button("card-btn", b.rect.x, b.rect.y, Button::new(b.label, Size::M).tint(tint).disabled(!b.live), b.act, m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.5
        }
    }

    #[test]
    fn the_card_shows_markdown_as_plain_text() {
        assert_eq!(plain("## Итог\n1. **Стрелка 1** — `margin` съехал"), "Итог\n1. Стрелка 1 — margin съехал");
    }

    #[test]
    fn a_long_answer_gets_a_scrollbar_and_the_prompt_opens_the_menu() {
        let theme = nova_app::look::load_theme();
        let mut a = Analyst::default();
        a.text = "Проблема ".repeat(200);
        a.state = State::Done;
        let l = layout::layout(&a, false, (1000.0, 700.0), (3840.0, 800.0), &mut Mono);
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let anchor = Ui::new(&mut out, &mut hits, &theme, nova_app::Mode::Light).card(&l, &a, "Промт для разработчика", Instant::now(), &mut Mono);
        assert!(out.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.contains("card-scroll"))));
        assert!(hits.iter().any(|h| h.act == Act::Preset && h.rect == anchor));
        assert!(hits.iter().any(|h| h.act == Act::AiFold) && hits.iter().any(|h| h.act == Act::AiSend));
    }

    #[test]
    fn buttons_wait_for_the_answer() {
        let theme = nova_app::look::load_theme();
        let mut a = Analyst::default();
        a.state = State::Running;
        let l = layout::layout(&a, false, (1000.0, 700.0), (3840.0, 800.0), &mut Mono);
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        Ui::new(&mut out, &mut hits, &theme, nova_app::Mode::Light).card(&l, &a, "Промт", Instant::now(), &mut Mono);
        assert!(!hits.iter().any(|h| matches!(h.act, Act::AiSend | Act::AiCopy | Act::AiText | Act::AiAgain)), "nothing to hand on yet");
        // Dead buttons fade, labels included (the kit's «Недоступна»).
        let alpha = |label: &str| out.iter().find_map(|p| match p { Prim::Text { text, style, .. } if text == label => Some(style.color.a), _ => None });
        assert!(alpha("Копировать").unwrap() < 0.5 && alpha("Передать Помощнику").unwrap() < 0.5);
    }
}
