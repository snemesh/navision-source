// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the pointer is over: the button under it lights up, and after a
//! moment a tooltip names it and its key. Once one was shown, the next
//! comes at once while the pointer moves along the buttons, as on macOS.

use crate::ui::{Act, Hit, Ui};
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_shot::{Width, PALETTE};
use std::time::{Duration, Instant};

/// How long the pointer rests on a button before its tooltip.
const DELAY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Tips {
    /// Where the pointer is over the window.
    pub pos: Option<(f32, f32)>,
    /// The button under it, since when it rests there (`None`: hushed by a press).
    over: Option<(Hit, Option<Instant>)>,
    /// A tooltip was shown and the pointer stayed on buttons that have one.
    warm: bool,
}

impl Tips {
    /// The pointer is at `pos`, over `hit`: whether the window looks
    /// different now (another button lights up).
    pub fn moved(&mut self, pos: (f32, f32), hit: Option<Hit>, now: Instant) -> bool {
        self.pos = Some(pos);
        if self.over.map(|(h, _)| h) == hit {
            return false;
        }
        self.warm = (self.warm || self.shown(now)) && hit.is_some_and(|h| text(h.act, false).is_some());
        self.over = hit.map(|h| (h, Some(now)));
        true
    }

    /// The pointer left the window.
    pub fn left(&mut self) -> bool {
        let was = self.pos.is_some();
        *self = Tips::default();
        was
    }

    /// A press or a drag: no tooltip until the pointer rests again.
    pub fn quiet(&mut self) {
        self.warm = false;
        if let Some((_, since)) = &mut self.over {
            *since = None;
        }
    }

    fn shown(&self, now: Instant) -> bool {
        self.over.is_some_and(|(h, since)| text(h.act, false).is_some() && since.is_some_and(|s| self.warm || now >= s + DELAY))
    }

    /// The button whose tooltip shows now.
    pub fn tip(&self, now: Instant) -> Option<Hit> {
        self.shown(now).then(|| self.over.map(|(h, _)| h)).flatten()
    }

    /// When a tooltip is due, while the pointer rests on a button.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        let (h, since) = self.over?;
        (text(h.act, false).is_some() && !self.shown(now)).then_some(since? + DELAY)
    }
}

/// A button's tooltip: its name, and its key where it has one.
/// `folded`: the AI card is folded.
pub fn text(act: Act, folded: bool) -> Option<String> {
    let words = match act {
        Act::Tool(nova_shot::ToolKind::Arrow) => "Стрелка · A — ещё щелчок: стиль",
        Act::Tool(nova_shot::ToolKind::Text) => "Текст · T — ещё щелчок: подложка, выноска",
        Act::Tool(nova_shot::ToolKind::Spot) => "Прожектор: всё вокруг темнее · S",
        Act::Tool(t) => return Some(format!("{} · {}", t.name(), t.key().to_ascii_uppercase())),
        Act::Color(i) => return PALETTE.get(i).map(|(name, _)| format!("{name} · {}", i + 1)),
        Act::Colors => "Цвет · 1–6",
        Act::Widths => "Толщина линии",
        Act::Width(Width::Thin) => "Тонкая линия",
        Act::Width(Width::Medium) => "Средняя линия",
        Act::Width(Width::Thick) => "Толстая линия",
        Act::Undo => "Отменить · ⌘Z",
        Act::Redo => "Повторить · ⇧⌘Z",
        Act::Revert => "Вернуть исходный снимок",
        Act::Copy => "Копировать снимок · ⌘C, текст с него · ⇧⌘C",
        Act::Done => "Сохранить и закрыть · Enter",
        Act::More => "Ещё инструменты",
        Act::AiSend => "Новый чат Помощника с этим текстом и снимком",
        Act::AiCopy => "Снимок и текст — в буфер обмена",
        Act::AiText => "Только текст — в буфер обмена",
        Act::AiAgain => "Спросить ещё раз",
        Act::AiFold if folded => "Развернуть",
        Act::AiFold => "Свернуть",
        Act::AiClose => "Закрыть",
        _ => return None,
    };
    Some(nova_app::keys::caption(words).into_owned())
}

impl Ui<'_> {
    /// `words` under the button `at` (above it near the window's bottom),
    /// kept inside the body.
    pub fn tooltip(&mut self, words: &str, at: RectF, body: (f32, f32), m: &mut dyn Measure) {
        let st = self.ts(12.0, 500, self.p.text);
        let (w, h) = ((m.text_width(words, &st) + 20.0).round(), 26.0);
        let x = (at.x + at.w / 2.0 - w / 2.0).round().clamp(6.0, (body.0 - w - 6.0).max(6.0));
        let below = at.y + at.h + 8.0;
        let y = if below + h <= body.1 - 6.0 { below } else { at.y - 8.0 - h };
        let r = RectF::new(x, y, w, h);
        let (style, drops) = (self.chip(9.0), self.chip_drops());
        self.raised("tip", r, style, &drops);
        self.out.push(Prim::Text { pos: (r.x + 10.0, r.y + (h - 12.0 * 1.3) / 2.0), text: words.into(), style: st });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_shot::ToolKind;

    fn hit(act: Act, x: f32) -> Option<Hit> {
        Some(Hit { rect: RectF::new(x, 0.0, 30.0, 30.0), act })
    }

    #[test]
    fn a_tooltip_waits_for_the_pointer_to_rest_then_follows_it() {
        let mut t = Tips::default();
        let t0 = Instant::now();
        assert!(t.moved((5.0, 5.0), hit(Act::Tool(ToolKind::Arrow), 0.0), t0), "the button lights up");
        assert!(!t.moved((6.0, 5.0), hit(Act::Tool(ToolKind::Arrow), 0.0), t0), "the same button: nothing new");
        assert!(t.tip(t0).is_none());
        assert_eq!(t.due(t0), Some(t0 + DELAY));
        assert_eq!(t.tip(t0 + DELAY).map(|h| h.act), Some(Act::Tool(ToolKind::Arrow)));
        // Along the toolbar the next one comes at once.
        let t1 = t0 + DELAY * 2;
        t.moved((40.0, 5.0), hit(Act::Tool(ToolKind::Oval), 36.0), t1);
        assert_eq!(t.tip(t1).map(|h| h.act), Some(Act::Tool(ToolKind::Oval)));
        // Off the buttons it cools down; a press hushes it.
        t.moved((500.0, 500.0), None, t1);
        t.moved((40.0, 5.0), hit(Act::Tool(ToolKind::Oval), 36.0), t1);
        assert!(t.tip(t1).is_none());
        t.quiet();
        assert!(t.tip(t1 + DELAY * 2).is_none());
        assert!(t.left() && t.pos.is_none());
    }

    #[test]
    fn tooltips_name_the_tool_and_its_key() {
        assert_eq!(text(Act::Tool(ToolKind::Blur), false).as_deref(), Some("Размытие · B"));
        assert_eq!(text(Act::Color(0), false).as_deref(), Some("Красный · 1"));
        assert_eq!(text(Act::AiFold, true).as_deref(), Some("Развернуть"));
        assert!(text(Act::Bar, false).is_none() && text(Act::Preset, false).is_none());
    }
}
