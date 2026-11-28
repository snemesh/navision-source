// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Внешний вид» of the Помощник's own window: the conversation's font as
//! four cards, each «Aa» in its family, its size on a slider, how far apart
//! the messages are, a sample of a conversation in all of that; whether the
//! agent's work shows folded or whole; the font of code as a list; and the
//! window's zoom.

use super::*;
use nova_paint::{slider, Slider};
use nova_settings::assistant_look::{size_value, ChatFont, Density, WorkShown};
use nova_settings::{AssistantLookAction, AssistantLookModel};
use nova_settings::text_effect::{TextEffect, DURATION_STEPS_MS};

/// «Внешний вид» in the registry.
pub struct Page;

/// The font cards' row: its height, a card's «Aa», the slider's width.
const CARDS_H: f32 = 116.0;
const AA: f32 = 30.0;
const SLIDER_W: f32 = 260.0;
/// The sample: its padding, the gap between its messages at «Обычно».
const SAMPLE_PAD: f32 = 16.0;
const SAMPLE_GAP: f32 = 14.0;
/// What «Ход работы» folds, under its name.
const WORK_CAPTION: &str = "Шаги агента, обновления задач и размышления — одной строкой между репликами";
/// The sample's words: a question, an answer, a command.
const ASKED: &str = "Почему сборка падает на CI?";
const ANSWER: &str = "Раннер не смог скачать rustup: это сбой сети, а не кода. Задание достаточно перезапустить:";
const CODE: &str = "gh run rerun 1912 --failed";

impl Section for Page {
    fn name(&self) -> &'static str {
        "Внешний вид"
    }
    fn words(&self) -> &'static str {
        "внешний вид шрифт переписки размер текста засечки шрифт кода моноширинный плотность масштаб окна \
         font size zoom density появление текста туман плавно длительность \
         ход работы шаги служебное обновления задач свёрнут целиком"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Внешний вид", "Как читается переписка и насколько крупно окно")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Sun, a.rose)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Шрифт переписки", "Размер текста", "Плотность", "Ход работы", "Появление текста", "Длительность", "Шрифт кода", "Масштаб окна, %"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        AssistantLookModel { monos: vec!["JetBrains Mono".into(), "IBM Plex Mono".into()], ..Default::default() }.into()
    }
}

impl PageAction for AssistantLookAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            AssistantLookAction::Font(i) => fixed(Role::Radio, format!("Шрифт: {}", ChatFont::at(*i).label())),
            AssistantLookAction::TextEffect(i) => fixed(Role::Radio, format!("Появление текста: {}", TextEffect::at(*i).label())),
            AssistantLookAction::TextDuration(ms) => fixed(Role::Radio, format!("Длительность: {ms} мс")),
            AssistantLookAction::Mono(_) => drawn(Role::Radio, "Шрифт кода"),
            AssistantLookAction::Density(_) | AssistantLookAction::Work(_) | AssistantLookAction::Zoom(_) => drawn(Role::Radio, "Вариант"),
        }
    }
    /// Cards and segments: the name under a card brightens, a segment ghosts.
    fn highlights(&self) -> bool {
        !matches!(self, AssistantLookAction::Mono(_))
    }
}

impl From<AssistantLookModel> for SettingsView<'_> {
    fn from(v: AssistantLookModel) -> Self {
        SettingsView::new(section::ASSISTANT_LOOK, v)
    }
}

impl Body for AssistantLookModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w) = (area.x, area.w);
        let font = ChatFont::at(self.font);
        let y = c.group_title(x, area.y, "Шрифт переписки");
        let mut g = Group::new(c, "set-look-chat", x, y, w);
        let r = g.custom(c, CARDS_H, 0.0);
        cards(c, font, r, m);
        size(c, &mut g, self.size, m);
        let density = Density::at(self.density);
        let set = |i| AssistantLookAction::Density(i).into();
        let segments = Trail::Segments { items: one_of(&Density::LABELS, density.index()), tint: Tint::Clear, checks: false, action: &set };
        g.row(c, Row::new("set-look-density", "Плотность", "Расстояние между сообщениями", segments), m);
        let mono = self.monos.get(self.mono).map(String::as_str);
        sample(c, &mut g, (font, self.size, density, mono), m);
        let y = g.end(c);

        let y = c.group_title(x, y + row::GROUP_GAP, "Ход работы");
        let mut g = Group::new(c, "set-look-work", x, y, w);
        let work = |i| AssistantLookAction::Work(i).into();
        let shown = WorkShown::at(self.work).index();
        let segments = Trail::Segments { items: one_of(&WorkShown::LABELS, shown), tint: Tint::Clear, checks: false, action: &work };
        g.row(c, Row::new("set-look-work-shown", "Ход работы", WORK_CAPTION, segments), m);
        let y = g.end(c);

        let y = c.group_title(x, y + row::GROUP_GAP, "Появление текста");
        let mut g = Group::new(c, "set-look-text", x, y, w);
        let appearance = self.text_appearance.sane();
        let effect = |i| AssistantLookAction::TextEffect(i).into();
        let segments = Trail::Segments {
            items: one_of(&TextEffect::LABELS, appearance.effect.index()), tint: Tint::Clear, checks: false, action: &effect,
        };
        g.row(c, Row::new("set-look-text-effect", "Появление текста", "Только новый текст ответов", segments), m);
        let labels = DURATION_STEPS_MS.map(|ms| format!("{ms}"));
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let chosen = DURATION_STEPS_MS.iter().position(|&ms| ms == appearance.duration_ms).unwrap_or(usize::MAX);
        let duration = |i| AssistantLookAction::TextDuration(DURATION_STEPS_MS[i]).into();
        let segments = Trail::Segments { items: one_of(&labels, chosen), tint: Tint::Clear, checks: false, action: &duration };
        let caption = format!("{} мс", appearance.duration_ms);
        g.row(c, Row::new("set-look-text-duration", "Длительность", &caption, segments), m);
        let y = g.end(c);

        let y = c.group_title(x, y + row::GROUP_GAP, "Шрифт кода");
        let mut g = Group::new(c, "set-look-mono", x, y, w);
        if self.monos.is_empty() {
            g.row(c, Row::new("set-look-mono-wait", "Ищу установленные моноширинные шрифты…", "", Trail::None), m);
        }
        for (i, name) in self.monos.iter().enumerate() {
            let placed = g.row(c, Row::new(&format!("set-look-mono-{i}"), name, "", Trail::Check(i == self.mono)), m);
            c.hits.push(Hit { rect: placed.rect, action: AssistantLookAction::Mono(i).into() });
        }
        let y = g.end(c);

        let y = c.group_title(x, y + row::GROUP_GAP, "Окно");
        let mut g = Group::new(c, "set-look-window", x, y, w);
        zoom_row(c, &mut g, self.zoom, m);
        let y = g.end(c);
        let notes = ["Меняется сразу, в открытом окне Помощника тоже", "Шрифт кода — в блоках кода, командах и терминале Помощника"];
        c.footnotes(x, y, w, area.y + area.h, &notes, m);
    }
}

/// Four cards side by side, «Aa» in each family, the chosen one ringed.
fn cards(c: &mut Ctx, chosen: ChatFont, r: RectF, m: &mut dyn Measure) {
    let p = c.pal().clone();
    let n = ChatFont::ALL.len() as f32;
    let bw = (r.w - 2.0 * row::PAD - (n - 1.0) * set::GAP) / n;
    for (i, font) in ChatFont::ALL.into_iter().enumerate() {
        let b = RectF::new(r.x + row::PAD + i as f32 * (bw + set::GAP), r.y + 12.0, bw, r.h - 24.0);
        let card = RectF::new(b.x, b.y, b.w, b.h - set::CHOICE_LABEL_H);
        let on = font == chosen;
        let ring: Vec<Drop> = if on { vec![(0.0, 0.0, 2.0, p.ring_gap), (0.0, 0.0, 4.0, c.accent()[0])] } else { Vec::new() };
        c.raised(format!("set-look-card-{i}"), card, c.tile(12.0), &ring);
        let st = TextStyle { read: font.read(), ..c.ts(AA, 500, c.text_color()) };
        let aw = m.text_width("Aa", &st);
        c.text((card.x + (card.w - aw) / 2.0, card.y + (card.h - AA * 1.3) / 2.0), "Aa", st);
        let action: Action = AssistantLookAction::Font(i).into();
        c.choice_label(b, card.y + card.h + 2.0, font.label(), on || c.hovered(b, &action), m);
        c.hits.push(Hit { rect: b, action });
    }
}

/// «Размер текста»: a slider with the size at the right of its title.
fn size(c: &mut Ctx, g: &mut Group, size: f32, m: &mut dyn Measure) {
    let sw = SLIDER_W.min(g.width() * 0.45);
    let sub = format!("{} pt — переписка и поле ввода; остальное окно — масштабом", size.round() as i32);
    let placed = g.row(c, Row::new("set-look-size", "Размер текста", &sub, Trail::Space(sw, slider::HEIGHT)), m);
    let track = RectF::new(placed.control.x, placed.control.y, placed.control.w, slider::HEIGHT);
    let s = Slider { value: size_value(size), accent: c.accent(), tip: None, disabled: false };
    let ground = c.ground(false);
    c.prims.extend(s.prims("set-look-size-slider", track, &ground, c.pal().track, c.input.theme.chrome.knob, m));
    let hit = RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0);
    c.hits.push(Hit { rect: hit, action: Action::Slide(SliderKey::ChatTextSize, track) });
}

/// A conversation as the Помощник will show it: the user's bubble at the
/// right, an answer, a command in the code font.
fn sample(c: &mut Ctx, g: &mut Group, (font, size, density, mono): (ChatFont, f32, Density, Option<&str>), m: &mut dyn Measure) {
    let read = font.read();
    let body = TextStyle { read, ..c.ts(size, 400, c.text_color()) };
    let asked = TextStyle { weight: 500, ..body };
    let code = TextStyle { mono: true, read: 0, size: (size * 0.9).max(11.0), ..body };
    let line = (size * 1.55).round();
    let gap = (SAMPLE_GAP * density.gap()).round();
    // The width the sample has: the group's, less its padding.
    let inner = g.width() - 2.0 * SAMPLE_PAD;
    let lines = wrap(ANSWER, inner, &body, m);
    let bubble_h = line + 12.0;
    let code_h = line + 14.0;
    let h = SAMPLE_PAD + bubble_h + gap + lines.len() as f32 * line + gap + code_h + SAMPLE_PAD;
    let r = g.custom(c, h, 0.0);
    let (x, mut y) = (r.x + SAMPLE_PAD, r.y + SAMPLE_PAD);
    let aw = m.text_width(ASKED, &asked).min(inner - 28.0);
    let bubble = RectF::new(r.x + r.w - SAMPLE_PAD - aw - 28.0, y, aw + 28.0, bubble_h);
    let soft = c.accent()[0].with_alpha(0.14);
    c.plate("set-look-sample-bubble", bubble, PlateStyle::fill(bubble_h / 2.0, soft, soft));
    c.text((bubble.x + 14.0, y + (bubble_h - size * 1.3) / 2.0), ASKED, asked);
    y += bubble_h + gap;
    for l in lines {
        c.text((x, y + (line - size * 1.3) / 2.0), l, body);
        y += line;
    }
    y += gap;
    let well = c.pal().track;
    c.plate("set-look-sample-code", RectF::new(x, y, inner, code_h), PlateStyle::fill(8.0, well, well));
    c.text((x + 12.0, y + (code_h - code.size * 1.3) / 2.0), CODE, code);
    let _ = mono;
}

/// `text` in lines no wider than `w`, broken between words.
fn wrap(text: &str, w: f32, st: &TextStyle, m: &mut dyn Measure) -> Vec<String> {
    let mut lines = Vec::new();
    let mut now = String::new();
    for word in text.split(' ') {
        let next = if now.is_empty() { word.to_string() } else { format!("{now} {word}") };
        if !now.is_empty() && m.text_width(&next, st) > w {
            lines.push(std::mem::replace(&mut now, word.to_string()));
        } else {
            now = next;
        }
    }
    if !now.is_empty() {
        lines.push(now);
    }
    lines
}

/// «Масштаб окна»: the Помощник window's zoom, a segment per step.
fn zoom_row(c: &mut Ctx, g: &mut Group, zoom: Option<usize>, m: &mut dyn Measure) {
    let labels = nova_settings::zoom::STEPS.map(|s| ((s * 100.0).round() as i64).to_string());
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let items = one_of(&labels, zoom.unwrap_or(usize::MAX));
    let action = |i| AssistantLookAction::Zoom(i).into();
    let segments = Trail::Segments { items, tint: Tint::Accent(c.accent()[1]), checks: false, action: &action };
    let caption = nova_words::keys::caption("Всё окно целиком: текст, значки, отступы; в окне — ⌘= и ⌘−, ⌘0 — 100 %", c.input.mac_keys);
    g.row(c, Row::new("set-look-zoom", "Масштаб окна, %", &caption, segments), m);
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use crate::chrome::testkit::{theme, Mono};
    use super::*;

    /// On a tall screen: the whole page, the zoom at its foot too.
    fn look(v: AssistantLookModel) -> Scene {
        scene_on(&theme(), (1920.0, 2400.0), v.into())
    }

    fn actions(s: &Scene) -> Vec<AssistantLookAction> {
        s.hits.iter().filter_map(|h| if let Action::Settings(SettingsAction::AssistantLook(a)) = h.action { Some(a) } else { None }).collect()
    }

    #[test]
    fn four_cards_each_in_its_family() {
        let s = look(AssistantLookModel { font: 2, ..Default::default() });
        let mut fonts: Vec<usize> = actions(&s).into_iter().filter_map(|a| if let AssistantLookAction::Font(i) = a { Some(i) } else { None }).collect();
        fonts.sort();
        assert_eq!(fonts, [0, 1, 2, 3]);
        let aa: Vec<u8> = s.prims.iter().filter_map(|p| if let Prim::Text { text, style, .. } = p { (text == "Aa").then_some(style.read) } else { None }).collect();
        assert_eq!(aa, [0, 1, 2, 3], "each card's «Aa» in its own family");
    }

    #[test]
    fn the_sample_reads_in_the_chosen_font_and_size() {
        let s = look(AssistantLookModel { font: 1, size: 18.0, ..Default::default() });
        let asked = s.prims.iter().find_map(|p| if let Prim::Text { text, style, .. } = p { (text == ASKED).then_some(*style) } else { None }).unwrap();
        assert_eq!((asked.read, asked.size), (1, 18.0));
        let code = s.prims.iter().find_map(|p| if let Prim::Text { text, style, .. } = p { (text == CODE).then_some(*style) } else { None }).unwrap();
        assert!(code.mono && code.read == 0);
    }

    #[test]
    fn the_slider_monos_densities_and_zoom_answer() {
        let s = look(AssistantLookModel { monos: vec!["A".into(), "B".into(), "C".into()], mono: 1, ..Default::default() });
        assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::ChatTextSize, _))));
        let a = actions(&s);
        assert_eq!(a.iter().filter(|a| matches!(a, AssistantLookAction::Mono(_))).count(), 3);
        assert_eq!(a.iter().filter(|a| matches!(a, AssistantLookAction::Density(_))).count(), 3);
        let mut work: Vec<AssistantLookAction> = a.iter().copied().filter(|a| matches!(a, AssistantLookAction::Work(_))).collect();
        work.sort_by_key(|a| format!("{a:?}"));
        assert_eq!(work, [AssistantLookAction::Work(0), AssistantLookAction::Work(1)]);
        assert_eq!(a.iter().filter(|a| matches!(a, AssistantLookAction::Zoom(_))).count(), nova_settings::zoom::STEPS.len());
    }

    #[test]
    fn text_controls_keep_their_drawn_actions_and_saved_values() {
        let s = look(AssistantLookModel::default());
        let mut stored = nova_settings::assistant_look::AssistantLook::default();
        let actions = actions(&s);
        for effect in TextEffect::ALL {
            let action = AssistantLookAction::TextEffect(effect.index());
            assert!(actions.contains(&action));
            stored.apply_text_action(action);
            for ms in DURATION_STEPS_MS {
                let action = AssistantLookAction::TextDuration(ms);
                assert!(actions.contains(&action));
                stored.apply_text_action(action);
                assert_eq!(stored.text_appearance.effect, effect);
                assert_eq!(stored.text_appearance.duration_ms, ms);
            }
        }
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "Только новый текст ответов")));
    }

    #[test]
    fn denser_is_shorter() {
        let tall = |d| {
            let s = look(AssistantLookModel { density: d, ..Default::default() });
            s.prims.iter().find_map(|p| if let Prim::Text { text, pos, .. } = p { (text == CODE).then_some(pos.1) } else { None }).unwrap()
        };
        assert!(tall(0) < tall(1) && tall(1) < tall(2));
    }

    #[test]
    fn words_wrap_between_words() {
        let lines = wrap("раз два три четыре", 60.0, &TextStyle { size: 10.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }, &mut Mono);
        assert!(lines.len() > 1);
        assert_eq!(lines.join(" "), "раз два три четыре");
    }
}
