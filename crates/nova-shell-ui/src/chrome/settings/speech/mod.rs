// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голос: how NovaOS speaks. Providers as cards at the top —
//! each with its mark, a line about it and how its key is doing; under
//! them only the chosen provider's panel, in tabs the compositor names
//! from what the provider offers: its voices ([`voices`]), its own voices
//! made from a recording ([`mine`]), how it sounds ([`tune`]) and its key
//! ([`key`]); at the bottom an editable phrase to listen to. The page draws
//! what it is given: a new provider brings its own descriptor, not new
//! branches here. The compositor keeps the choices and the fields
//! (`nova-comp`'s `voice::page`).

mod cards;
mod key;
mod mine;
mod model;
mod tune;
mod voices;

use super::*;
use crate::chrome::field::{geo as field, FieldId, FieldView};
use crate::chrome::hover::is_hit;
pub use nova_settings::speech::TuneKey;
pub use nova_settings::Tone;
pub use mine::{CloneRow, CloneStep, MinePanel, WizardView};
pub use tune::{TunePanel, TuneRow};
pub use voices::{VoiceTile, VoicesPanel};
pub use key::KeyPanel;

/// A provider's card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProviderCard<'a> {
    pub name: &'a str,
    pub tagline: &'a str,
    /// The letter on its mark, and the mark's gradient.
    pub glyph: &'a str,
    pub colors: [Color; 2],
    /// How its key is doing («Ключ сохранён · работает», «Нужен ключ»).
    pub status: &'a str,
    pub tone: Tone,
}

/// The chosen provider's panel: the tab that is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpeechPanel<'a> {
    Voices(VoicesPanel<'a>),
    Mine(MinePanel<'a>),
    Tune(TunePanel<'a>),
    Key(KeyPanel<'a>),
}

impl Default for SpeechPanel<'_> {
    fn default() -> Self {
        SpeechPanel::Voices(VoicesPanel::default())
    }
}

/// What the section shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SpeechView<'a> {
    pub providers: &'a [ProviderCard<'a>],
    pub provider: usize,
    /// The tabs of the chosen provider, and the open one.
    pub tabs: &'a [&'a str],
    pub tab: usize,
    pub panel: SpeechPanel<'a>,
    /// The phrase «Прослушать» reads, and whether it plays now.
    pub phrase: FieldView<'a>,
    pub playing: bool,
    /// What the last sample or job said, in plain words.
    pub note: &'a str,
    pub note_tone: Tone,
}

/// Geometry of the section.
mod geo {
    /// Between the cards, the tabs, the panel and the bar.
    pub const GAP: f32 = 16.0;
    pub const TABS_GAP: f32 = 14.0;
    /// The bar at the bottom: its row and the note under it.
    pub const BAR: f32 = 52.0;
    pub const NOTE: f32 = 20.0;
}

/// Голос in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Голос"
    }
    fn words(&self) -> &'static str {
        "озвучка синтез речи speech tts"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Голос", "Как говорит Navision: чей голос, какой и как звучит")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Pulse, a.peach)
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        SpeechView::default().into()
    }
}

impl PageAction for SpeechAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            SpeechAction::Caret(..) => drawn(Role::TextField, "Поле"),
            SpeechAction::Play(_) => fixed(Role::Button, "Прослушать"),
            SpeechAction::Tab(_) => drawn(Role::Tab, "Вкладка"),
            SpeechAction::Voice(_) => drawn(Role::ListItem, "Голос"),
            _ => drawn(Role::Button, "Голос"),
        }
    }
    /// Cards, tiles and buttons light up; a press in a field does not.
    fn highlights(&self) -> bool {
        !matches!(self, SpeechAction::Caret(..))
    }
}

impl<'a> From<SpeechView<'a>> for SettingsView<'a> {
    fn from(v: SpeechView<'a>) -> Self {
        SettingsView::new(section::SPEECH, v)
    }
}

impl Body for SpeechView<'_> {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

/// The section's content inside `area`.
fn section(c: &mut Ctx, v: &SpeechView, area: RectF, m: &mut dyn Measure) {
    let y = cards::cards(c, v, area, m);
    let y = y + geo::GAP;
    let labels: Vec<&str> = v.tabs.to_vec();
    let items = one_of(&labels, v.tab.min(labels.len().saturating_sub(1)));
    let input = c.input;
    let hovered = |b: RectF, i: usize| input.hover.is_some_and(|h| is_hit(h, b, &Action::from(SpeechAction::Tab(i))));
    let rects = c.segments("set-speech-tabs", area.x, y + Size::M.height() / 2.0, area.w, &items, Tint::Clear, false, &hovered, m);
    for (i, b) in rects.into_iter().enumerate() {
        c.hits.push(Hit { rect: b, action: Action::from(SpeechAction::Tab(i)) });
    }
    let top = y + Size::M.height() + geo::TABS_GAP;
    let bottom = area.y + area.h - geo::BAR - geo::NOTE;
    let panel = RectF::new(area.x, top, area.w, (bottom - geo::GAP - top).max(0.0));
    match &v.panel {
        SpeechPanel::Voices(p) => voices::panel(c, p, panel, m),
        SpeechPanel::Mine(p) => mine::panel(c, p, panel, m),
        SpeechPanel::Tune(p) => tune::panel(c, p, panel, m),
        SpeechPanel::Key(p) => key::panel(c, p, panel, m),
    }
    bar(c, v, RectF::new(area.x, bottom, area.w, geo::BAR), m);
}

/// The bar at the bottom: the phrase, «Прослушать» or «Стоп», and the note.
fn bar(c: &mut Ctx, v: &SpeechView, r: RectF, m: &mut dyn Measure) {
    let mut g = Group::new(c, "set-speech-bar", r.x, r.y, r.w);
    let row = g.custom(c, r.h, 0.0);
    let g_end = g.end(c);
    let (label, icon) = if v.playing { ("Стоп", Icon::Stop) } else { ("Прослушать", Icon::Play) };
    let action = Action::from(SpeechAction::Preview);
    let bw = nova_paint::Button::new(label, Size::M).icon(icon).width(m);
    let bx = row.x + row.w - row::PAD + 6.0 - bw - 6.0;
    let by = row.y + (row.h - Size::M.height()) / 2.0;
    let fx = row.x + 10.0;
    let fw = bx - 10.0 - fx;
    let at = |b| Action::from(SpeechAction::Caret(FieldId::SpeechPhrase, b));
    c.field("set-speech-phrase", RectF::new(fx, row.y + (row.h - field::H) / 2.0, fw, field::H), &v.phrase, 1, &at, m);
    button(c, "set-speech-preview", bx, by, label, Some(icon), Tint::Accent(c.accent()[1]), action, false, m);
    note(c, r.x + 2.0, g_end + 3.0, r.w - 4.0, v.note, v.note_tone, m);
}

/// The colour of `tone` for a dot or a note.
fn tone_color(c: &Ctx, tone: Tone) -> Color {
    let a = &c.input.theme.accent;
    match tone {
        Tone::Good => a.success,
        Tone::Warn => a.warning,
        Tone::Bad => a.danger,
        Tone::Muted => c.text2(),
    }
}

/// A line of small print at (`x`, `y`) in `tone`; a dot before a status.
fn note(c: &mut Ctx, x: f32, y: f32, w: f32, text: &str, tone: Tone, m: &mut dyn Measure) {
    if text.is_empty() {
        return;
    }
    let color = if tone == Tone::Bad { tone_color(c, tone) } else { c.text2() };
    let st = c.ts(12.0, if tone == Tone::Bad { 500 } else { 400 }, color);
    c.text((x, y + (17.0 - 12.0 * 1.3) / 2.0), m.ellipsize(text, w, &st), st);
}

/// A dot of `tone` with `text` after it, from (`x`, `cy`) at most `w` wide.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
pub(super) fn status(c: &mut Ctx, id: &str, x: f32, cy: f32, w: f32, text: &str, tone: Tone, m: &mut dyn Measure) {
    const DOT: f32 = 7.0;
    let color = tone_color(c, tone);
    c.plate(format!("{id}-dot"), RectF::new(x, cy - DOT / 2.0, DOT, DOT), PlateStyle::fill(DOT / 2.0, color, color));
    let st = c.ts(12.0, 500, if tone == Tone::Bad { color } else { c.text2() });
    c.text((x + DOT + 6.0, cy - 12.0 * 1.3 / 2.0), m.ellipsize(text, w - DOT - 6.0, &st), st);
}

/// A text button with its hit, lit while pointed at; a disabled one has none.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn button(c: &mut Ctx, id: &str, x: f32, y: f32, label: &str, icon: Option<Icon>, tint: Tint, action: Action, disabled: bool, m: &mut dyn Measure) -> RectF {
    let mut b = nova_paint::Button::new(label, Size::M).tint(tint).disabled(disabled);
    if let Some(icon) = icon {
        b = b.icon(icon);
    }
    let w = b.width(m);
    let hovered = c.hovered(RectF::new(x, y, w, Size::M.height()), &action);
    let rect = c.button(id, x, y, b.hovered(hovered && !disabled), m);
    if !disabled {
        c.hits.push(Hit { rect, action });
    }
    rect
}

/// The width of [`button`].
fn button_width(label: &str, icon: Option<Icon>, m: &mut dyn Measure) -> f32 {
    let b = nova_paint::Button::new(label, Size::M);
    if let Some(icon) = icon { b.icon(icon).width(m) } else { b.width(m) }
}

/// A round button of `d` with `icon`: the accent's gradient when `lit`
/// (playing), glass otherwise.
fn round(c: &mut Ctx, id: &str, r: RectF, icon: Icon, lit: bool, action: Action) {
    let hovered = c.hovered(r, &action);
    if lit {
        let style = c.gradient(r.w / 2.0, c.accent());
        c.raised(id, r, style, &c.glow((2.0, 8.0, -2.0), c.accent()[1].with_alpha(0.45)));
    } else {
        c.glass_round(id.to_string(), r, false, hovered, nova_paint::Press::default());
    }
    let g = (r.w * 0.46).round();
    let color = if lit { c.on_accent() } else { c.text_color() };
    // A triangle looks centred a little to the right of the middle.
    let nudge = if icon == Icon::Play { 1.0 } else { 0.0 };
    c.icon(RectF::new(r.x + (r.w - g) / 2.0 + nudge, r.y + (r.h - g) / 2.0, g, g), icon, color);
    c.hits.push(Hit { rect: r, action });
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::testkit::*;
    use super::*;

    pub fn providers() -> &'static [ProviderCard<'static>] {
        let c = |name, glyph, status, tone| ProviderCard { name, tagline: "Строка о нём", glyph, colors: [Color::hex(0x8B7CF6), Color::hex(0x5B3FD9)], status, tone };
        Box::leak(Box::new([c("Soniox", "S", "Ключ сохранён · работает", Tone::Good), c("OpenAI", "O", "Нужен ключ", Tone::Warn), c("Grok", "X", "Нужен ключ", Tone::Warn)]))
    }

    pub fn scene_of(s: SpeechView<'static>, output: (f32, f32)) -> Scene {
        super::super::tests::scene_on(&theme(), output, s.into())
    }

    pub fn actions(s: &Scene) -> Vec<SpeechAction> {
        s.hits.iter().filter_map(|h| if let Action::Settings(SettingsAction::Speech(a)) = h.action { Some(a) } else { None }).collect()
    }

    pub const TABS: &[&str] = &["Голоса", "Мои голоса", "Звучание", "Ключ"];

    #[test]
    fn cards_tabs_and_the_bar_have_their_places_and_presses() {
        let s = scene_of(SpeechView { providers: providers(), tabs: TABS, tab: 2, phrase: FieldView { text: "Привет", ..Default::default() }, note: "Звучит образец…", ..Default::default() }, (1920.0, 1080.0));
        let acts = actions(&s);
        for i in 0..3 {
            assert!(acts.contains(&SpeechAction::Provider(i)), "card {i}");
        }
        for i in 0..TABS.len() {
            assert!(acts.contains(&SpeechAction::Tab(i)), "tab {i}");
        }
        assert!(acts.contains(&SpeechAction::Preview) && acts.contains(&SpeechAction::Caret(FieldId::SpeechPhrase, 0)));
        let t = texts(&s);
        for want in ["Soniox", "OpenAI", "Grok", "Нужен ключ", "Ключ сохранён · работает", "Прослушать", "Привет", "Звучит образец…", "Звучание"] {
            assert!(t.contains(&want), "{want}: {t:?}");
        }
        let bar = plate(&s, "set-speech-bar").unwrap();
        assert!(bar.y + bar.h + 20.0 <= super::super::tests::floor(&s) + 0.5, "the bar and its note fit: {bar:?}");
        let playing = scene_of(SpeechView { providers: providers(), tabs: TABS, playing: true, ..Default::default() }, (1920.0, 1080.0));
        assert!(texts(&playing).contains(&"Стоп"));
    }

    #[test]
    fn the_chosen_card_is_ringed_and_the_section_fits_small_screens() {
        for output in [(1280.0, 720.0), (1440.0, 900.0), (1920.0, 1080.0), (2560.0, 1440.0)] {
            let s = scene_of(SpeechView { providers: providers(), provider: 1, tabs: TABS, ..Default::default() }, output);
            let one = plate(&s, "set-speech-card-1").unwrap();
            let two = plate(&s, "set-speech-card-2").unwrap();
            assert!(one.x + one.w < two.x, "{output:?}: side by side");
            assert!(s.prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("set-speech-card-1-ring"))), "{output:?}: the chosen one is ringed");
            assert!(!s.prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("set-speech-card-0-ring"))));
            let bar = plate(&s, "set-speech-bar").unwrap();
            assert!(bar.y + bar.h <= super::super::tests::floor(&s), "{output:?}: {bar:?}");
            let win = plate(&s, "settings").unwrap();
            let side = plate(&s, "settings-side").unwrap();
            for p in &s.prims {
                // The section's texts (the top bar's are above the window;
                // the sidebar scrolls on a short screen, clipped).
                if let Prim::Text { pos, text, .. } = p {
                    if pos.0 >= side.x + side.w && pos.1 >= win.y {
                        assert!(pos.0 < win.x + win.w && pos.1 < win.y + win.h, "{output:?}: {text} outside the window");
                    }
                }
            }
        }
    }
}
