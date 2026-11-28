// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the provider sounds: the rows its descriptor asks for — a language
//! and a model to pick (segments), the speed (a slider with its value),
//! how to speak in words («Манера речи», a field of three lines, for a
//! model that takes it) — then how much the rest of the sound is lowered
//! while NovaOS speaks, whether agents may speak, and a hint on colouring
//! the reading when the provider takes hints in the text.

use super::*;
use nova_paint::{slider, Slider};

/// A row of the tab.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TuneRow<'a> {
    Choice { key: TuneKey, title: &'a str, sub: &'a str, items: &'a [&'a str], chosen: usize },
    /// `value` 0–1 along the provider's range; `shown` as the user reads it.
    Speed { title: &'a str, sub: &'a str, value: f32, shown: &'a str, sliding: bool },
    Manner { title: &'a str, sub: &'a str, field: FieldView<'a> },
}

/// The tab.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TunePanel<'a> {
    pub rows: &'a [TuneRow<'a>],
    pub agents: bool,
    /// Index into [`DUCK`].
    pub duck: usize,
    pub hint: &'a str,
}

/// «Приглушать остальной звук»: in the order of `nova_voice::Duck::ALL`.
pub const DUCK: [&str; 3] = ["Нет", "Слегка", "Сильно"];

/// The width of the speed slider.
const SLIDER_W: f32 = 240.0;
/// Lines of «Манера речи».
pub const MANNER_LINES: usize = 3;

pub(super) fn panel(c: &mut Ctx, p: &TunePanel, area: RectF, m: &mut dyn Measure) {
    let (x, w) = (area.x, area.w);
    let mut y = area.y;
    if !p.rows.is_empty() {
        let mut g = Group::new(c, "set-speech-tune", x, y, w);
        for (i, r) in p.rows.iter().enumerate() {
            let id = format!("set-speech-tune-{i}");
            match *r {
                TuneRow::Choice { key, title, sub, items, chosen } => {
                    let action = move |k: usize| Action::from(SpeechAction::Choice(key, k));
                    let icon = if key == TuneKey::Language { Icon::Globe } else { Icon::Spark };
                    let colors = if key == TuneKey::Language { c.input.theme.accent.mint } else { c.violet() };
                    g.row(c, Row::new(&id, title, sub, Trail::Segments { items: one_of(items, chosen), tint: Tint::Clear, checks: false, action: &action }).icon(icon, colors), m);
                }
                TuneRow::Speed { title, sub, value, shown, sliding } => {
                    let sw = SLIDER_W.min(g.width() * 0.45);
                    let placed = g.row(c, Row::new(&id, title, sub, Trail::Space(sw, slider::HEIGHT)).icon(Icon::Gauge, c.input.theme.accent.sky), m);
                    let track = RectF::new(placed.control.x, placed.control.y, placed.control.w, slider::HEIGHT);
                    let s = Slider { value: value.clamp(0.0, 1.0), accent: c.accent(), tip: sliding.then_some(shown), disabled: false };
                    let ground = c.ground(false);
                    c.prims.extend(s.prims(&format!("{id}-slider"), track, &ground, c.pal().track, c.input.theme.chrome.knob, m));
                    let hit = RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0);
                    c.hits.push(Hit { rect: hit, action: Action::Slide(SliderKey::SpeechSpeed, track) });
                }
                TuneRow::Manner { title, sub, field: f } => {
                    let h = field::height(MANNER_LINES);
                    let placed = g.row(c, Row::new(&id, title, sub, Trail::Space(g.width(), h)).icon(Icon::Edit, c.input.theme.accent.peach), m);
                    let at = |b| Action::from(SpeechAction::Caret(FieldId::SpeechManner, b));
                    c.field("set-speech-manner", placed.control, &f, MANNER_LINES, &at, m);
                }
            }
        }
        y = g.end(c) + row::GROUP_GAP;
    }
    let mut g = Group::new(c, "set-speech-agents-group", x, y, w);
    let duck = |k: usize| Action::from(SpeechAction::Duck(k));
    let lowered = Trail::Segments { items: one_of(&DUCK, p.duck.min(DUCK.len() - 1)), tint: Tint::Clear, checks: false, action: &duck };
    g.row(c, Row::new("set-speech-duck", "Приглушать остальной звук", "Музыка и видео тише, пока говорит Navision", lowered), m);
    g.row(c, Row::new("set-speech-agents", "Агентам можно говорить", "Агенты сообщают о ходе работы вслух", Trail::Switch(p.agents, Action::Toggle(SettingKey::AgentsSpeak))), m);
    let y = g.end(c);
    c.footnotes(x, y, w, area.y + area.h, &[p.hint], m);
}

#[cfg(test)]
mod tests {
    use super::super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    fn tune(p: TunePanel<'static>) -> Scene {
        scene_of(SpeechView { providers: providers(), tabs: TABS, tab: 2, panel: SpeechPanel::Tune(p), ..Default::default() }, (1920.0, 1080.0))
    }

    #[test]
    fn rows_come_from_what_the_provider_offers() {
        let rows: &'static [TuneRow<'static>] = Box::leak(Box::new([
            TuneRow::Choice { key: TuneKey::Model, title: "Модель", sub: "Выразительная", items: &["gpt-4o-mini-tts", "tts-1-hd", "tts-1"], chosen: 0 },
            TuneRow::Speed { title: "Скорость", sub: "100 %", value: 0.33, shown: "100 %", sliding: false },
            TuneRow::Manner { title: "Манера речи", sub: "Как говорить", field: FieldView { text: "Спокойно и тепло", ..Default::default() } },
        ]));
        let s = tune(TunePanel { rows, agents: true, duck: 2, hint: "" });
        let acts = actions(&s);
        for i in 0..3 {
            assert!(acts.contains(&SpeechAction::Choice(TuneKey::Model, i)));
        }
        assert!(acts.contains(&SpeechAction::Caret(FieldId::SpeechManner, 0)));
        assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::SpeechSpeed, _))));
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::AgentsSpeak)));
        for i in 0..DUCK.len() {
            assert!(acts.contains(&SpeechAction::Duck(i)), "«Приглушать остальной звук» {i}");
        }
        assert!(s.slides.iter().any(|(id, chosen)| id.starts_with("set-speech-duck") && *chosen == 2), "{:?}", s.slides);
        assert!(texts(&s).contains(&"Спокойно и тепло"));
        let manner = plate(&s, "set-speech-manner").unwrap();
        assert!(manner.h >= field::height(MANNER_LINES) - 0.5 && manner.y + manner.h < plate(&s, "set-speech-bar").unwrap().y, "{manner:?}");
    }

    #[test]
    fn the_tabs_and_the_choices_slide_like_every_segment() {
        let rows: &'static [TuneRow<'static>] = Box::leak(Box::new([TuneRow::Choice { key: TuneKey::Model, title: "Модель", sub: "", items: &["a", "b", "c"], chosen: 2 }]));
        let s = tune(TunePanel { rows, agents: true, duck: 2, hint: "" });
        assert!(s.slides.contains(&("set-speech-tabs".to_owned(), 2)), "{:?}", s.slides);
        assert!(s.slides.iter().any(|(id, c)| id.starts_with("set-speech-tune-0") && *c == 2), "{:?}", s.slides);
    }

    #[test]
    fn a_provider_with_nothing_to_tune_still_has_the_agents_switch_and_its_hint() {
        let rows: &'static [TuneRow<'static>] = Box::leak(Box::new([TuneRow::Choice { key: TuneKey::Language, title: "Язык", sub: "", items: &["RU", "EN"], chosen: 1 }]));
        let s = tune(TunePanel { rows, agents: false, duck: 2, hint: "Интонацию задают теги в тексте" });
        assert!(actions(&s).contains(&SpeechAction::Choice(TuneKey::Language, 1)));
        assert!(!actions(&s).iter().any(|a| matches!(a, SpeechAction::Choice(TuneKey::Model, _))), "no model row");
        assert!(texts(&s).contains(&"Интонацию задают теги в тексте"));
    }
}
