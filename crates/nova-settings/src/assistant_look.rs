// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Внешний вид» of the Помощник's own settings window: how its chats
//! read — the font of the conversation, its size, the font of code, how
//! far apart the messages are — and how large the whole window is
//! ([`crate::zoom`]). The choice lives in `settings.json` under [`KEY`]:
//! the compositor writes it, the Помощник window follows the file.

use serde::{Deserialize, Serialize};

/// The key of the choice in `settings.json`.
pub const KEY: &str = "assistant_look";

/// The conversation's text size, pt: the ends of the slider and where
/// it rests (the size the Помощник always had).
pub const SIZE_MIN: f32 = 12.0;
pub const SIZE_MAX: f32 = 20.0;
pub const SIZE_DEFAULT: f32 = 14.0;

/// The font the conversation is read in; its number is its card's place
/// and its reading family ([`Self::read`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatFont {
    /// PT Serif: with serifs, for long reading.
    Serif = 1,
    /// IBM Plex Sans: a second sans, a little wider and calmer.
    Plex = 2,
    /// PT Sans: a classic humanist sans drawn for Russian. (OpenDyslexic,
    /// which the mock-up offered, has no Cyrillic: Russian fell back to
    /// another font letter by letter.)
    Classic = 3,
    /// The UI's own, Inter. Last only for serde: its number is still 0.
    #[default]
    // A newer font must not discard the rest of the look in an older reader (as `TextEffect`).
    #[serde(other)]
    Default = 0,
}

impl ChatFont {
    /// The cards, left to right.
    pub const ALL: [ChatFont; 4] = [Self::Default, Self::Serif, Self::Plex, Self::Classic];

    /// The families a window draws the cards in, in the order of [`Self::ALL`]
    /// after the first (the UI's): what it hands its toolkit as its
    /// reading families (`nova_app::App::fonts`).
    pub const FAMILIES: [&'static str; 3] = ["PT Serif", "IBM Plex Sans", "PT Sans"];

    /// The family drawn; `None`: the UI's.
    pub fn family(self) -> Option<&'static str> {
        (self.index()).checked_sub(1).map(|i| Self::FAMILIES[i])
    }

    /// The reading family of a text style (`nova_paint::TextStyle::read`)
    /// in a window whose reading families are [`Self::FAMILIES`].
    pub fn read(self) -> u8 {
        self.index() as u8
    }

    /// The card's name.
    pub fn label(self) -> &'static str {
        match self {
            ChatFont::Default => "Обычный",
            ChatFont::Serif => "С засечками",
            ChatFont::Plex => "Спокойный",
            ChatFont::Classic => "Классический",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn at(i: usize) -> ChatFont {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// How far apart the messages are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Compact,
    Roomy,
    /// Last only for serde: its place is [`Density::ALL`]'s.
    #[default]
    // A newer density must not discard the rest of the look in an older reader (as `TextEffect`).
    #[serde(other)]
    Normal,
}

impl Density {
    pub const ALL: [Density; 3] = [Density::Compact, Density::Normal, Density::Roomy];
    pub const LABELS: [&'static str; 3] = ["Компактно", "Обычно", "Просторно"];

    /// The gaps between messages, as a share of the usual ones.
    pub fn gap(self) -> f32 {
        match self {
            Density::Compact => 0.55,
            Density::Normal => 1.0,
            Density::Roomy => 1.6,
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&d| d == self).unwrap_or(1)
    }

    pub fn at(i: usize) -> Density {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// How the agent's work shows in the conversation: its steps, thoughts and what the service tells a dispatcher
/// (`nova_agent::inner`) folded into one line between two things said, or whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkShown {
    Whole,
    #[default]
    // A newer choice must not discard the rest of the look in an older reader (as `TextEffect`).
    #[serde(other)]
    Folded,
}

impl WorkShown {
    pub const ALL: [WorkShown; 2] = [WorkShown::Folded, WorkShown::Whole];
    pub const LABELS: [&'static str; 2] = ["Свёрнут", "Целиком"];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&w| w == self).unwrap_or(0)
    }

    pub fn at(i: usize) -> WorkShown {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// The choice as `settings.json` keeps it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AssistantLook {
    pub font: ChatFont,
    /// The conversation's text size, pt; `None`: [`SIZE_DEFAULT`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// The family of code; `None`: the theme's monospace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mono: Option<String>,
    pub density: Density,
    #[serde(default)]
    pub text_appearance: crate::text_effect::TextAppearance,
    /// The agent's work in the conversation: folded unless chosen whole.
    #[serde(default)]
    pub work: WorkShown,
}

impl AssistantLook {
    /// The text size, held to the slider's range.
    pub fn size(&self) -> f32 {
        sane_size(self.size.unwrap_or(SIZE_DEFAULT))
    }

    /// Apply the text controls shared by UI, socket and MCP.
    pub fn apply_text_action(&mut self, action: AssistantLookAction) -> bool {
        match action {
            AssistantLookAction::TextEffect(i) => self.text_appearance.effect = crate::text_effect::TextEffect::at(i),
            AssistantLookAction::TextDuration(ms) => {
                self.text_appearance.duration_ms = ms;
                self.text_appearance = self.text_appearance.sane();
            }
            _ => return false,
        }
        true
    }

    /// The usual look: nothing to keep in the file.
    pub fn is_default(&self) -> bool {
        self.font == ChatFont::Default && (self.size() - SIZE_DEFAULT).abs() < 0.01 && self.mono.is_none() && self.density == Density::Normal
            && self.text_appearance == Default::default() && self.work == WorkShown::Folded
    }
}

/// A size within the slider's range, in whole points.
pub fn sane_size(size: f32) -> f32 {
    if size.is_finite() {
        size.round().clamp(SIZE_MIN, SIZE_MAX)
    } else {
        SIZE_DEFAULT
    }
}

/// The size at `value` (0 to 1) along the slider, and back.
pub fn size_at(value: f32) -> f32 {
    sane_size(SIZE_MIN + value.clamp(0.0, 1.0) * (SIZE_MAX - SIZE_MIN))
}

pub fn size_value(size: f32) -> f32 {
    (sane_size(size) - SIZE_MIN) / (SIZE_MAX - SIZE_MIN)
}

/// What «Внешний вид» shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssistantLookModel {
    /// The card chosen: index into [`ChatFont::ALL`].
    pub font: usize,
    /// The text size, pt (the slider is at [`size_value`]).
    pub size: f32,
    /// Monospace families installed, the theme's first; empty while they
    /// are being looked up.
    pub monos: Vec<String>,
    /// The code font: index into `monos`.
    pub mono: usize,
    /// Index into [`Density::ALL`].
    pub density: usize,
    #[serde(default)]
    pub text_appearance: crate::text_effect::TextAppearance,
    /// Index into [`WorkShown::ALL`].
    #[serde(default)]
    pub work: usize,
    /// The window's zoom: index into [`crate::zoom::STEPS`], `None` between.
    pub zoom: Option<usize>,
}

impl Default for AssistantLookModel {
    fn default() -> Self {
        AssistantLookModel {
            font: 0, size: SIZE_DEFAULT, monos: Vec::new(), mono: 0, density: 1,
            text_appearance: Default::default(), work: 0, zoom: crate::zoom::index(1.0),
        }
    }
}

/// What its controls do (the size goes as a slider, `SliderKey::ChatTextSize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssistantLookAction {
    /// A font card, by index into [`ChatFont::ALL`].
    Font(usize),
    /// Index into `text_effect::TextEffect::ALL`.
    TextEffect(usize),
    /// Reveal duration in milliseconds, clamped to the visible UI range.
    TextDuration(u32),
    /// The code font, by index into the model's `monos`.
    Mono(usize),
    /// Index into [`Density::ALL`].
    Density(usize),
    /// Index into [`WorkShown::ALL`].
    Work(usize),
    /// The window's zoom, by index into [`crate::zoom::STEPS`].
    Zoom(usize),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As its readers take it out of the file (the window, the compositor).
    fn of(settings: &str) -> AssistantLook {
        let value = serde_json::from_str::<serde_json::Value>(settings).ok();
        value.and_then(|v| v.get(KEY).cloned()).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    #[test]
    fn a_newer_font_or_density_keeps_the_rest_of_the_look() {
        // The compositor reads the whole settings file as one: an unknown
        // value here threw the user's every setting away.
        let l: AssistantLook = serde_json::from_str(r#"{"font":"mono","density":"tight","size":17}"#).expect("an older reader keeps the look");
        assert_eq!((l.font, l.density, l.size), (ChatFont::Default, Density::Normal, Some(17.0)));
    }

    #[test]
    fn the_file_without_a_choice_reads_as_usual() {
        let look = of(r#"{"theme":"dark"}"#);
        assert!(look.is_default());
        assert_eq!(look.size(), SIZE_DEFAULT);
        assert_eq!(of("not json"), AssistantLook::default());
    }

    #[test]
    fn the_choice_goes_through_the_file() {
        let look = AssistantLook {
            font: ChatFont::Serif, size: Some(17.0), mono: Some("Liberation Mono".into()),
            density: Density::Roomy, ..Default::default()
        };
        let text = format!(r#"{{"theme":"dark","{KEY}":{}}}"#, serde_json::to_string(&look).unwrap());
        assert_eq!(of(&text), look);
        assert!(text.contains(r#""font":"serif""#), "{text}");
        assert!(!look.is_default());
        assert_eq!(of(r#"{"assistant_look":{"font":"plex","later":1}}"#).font, ChatFont::Plex, "unknown fields are let be");
    }

    #[test]
    fn the_work_is_folded_unless_chosen_whole() {
        assert_eq!(of(r#"{"assistant_look":{"font":"serif"}}"#).work, WorkShown::Folded, "a file from before the choice");
        let whole = of(r#"{"assistant_look":{"work":"whole"}}"#);
        assert_eq!(whole.work, WorkShown::Whole);
        assert!(!whole.is_default());
        let later = of(r#"{"assistant_look":{"font":"serif","work":"later"}}"#);
        assert_eq!((later.font, later.work), (ChatFont::Serif, WorkShown::Folded), "an unknown choice keeps the rest");
        assert_eq!((WorkShown::at(1), WorkShown::at(9), WorkShown::Whole.index()), (WorkShown::Whole, WorkShown::Folded, 1));
    }

    #[test]
    fn old_new_and_future_effect_configs_preserve_the_look() {
        use crate::text_effect::{TextAppearance, TextEffect};
        let old = of(r#"{"assistant_look":{"font":"serif","size":17,"density":"roomy"}}"#);
        assert_eq!(old.font, ChatFont::Serif);
        assert_eq!(old.text_appearance, TextAppearance::default());
        for effect in TextEffect::ALL {
            let look = AssistantLook { text_appearance: TextAppearance { effect, duration_ms: 777 }, ..old.clone() };
            let wire = serde_json::json!({ KEY: look });
            assert_eq!(of(&wire.to_string()), look);
        }
        let future = of(r#"{"assistant_look":{"font":"serif","size":17,"density":"roomy",
            "text_appearance":{"effect":"future_effect","duration_ms":900,"future":true}}}"#);
        assert_eq!(future.font, old.font);
        assert_eq!(future.size, old.size);
        assert_eq!(future.density, old.density);
        assert_eq!(future.text_appearance, TextAppearance { effect: TextEffect::Fog, duration_ms: 900 });
    }

    #[test]
    fn text_controls_cross_the_socket_and_are_kept() {
        use crate::text_effect::TextEffect;
        let mut look = AssistantLook::default();
        for effect in TextEffect::ALL {
            for duration in [0, 650, 777, u32::MAX] {
                for action in [AssistantLookAction::TextEffect(effect.index()), AssistantLookAction::TextDuration(duration)] {
                    let wire = serde_json::to_string(&crate::SettingsAction::from(action)).unwrap();
                    let crate::SettingsAction::AssistantLook(decoded) = serde_json::from_str(&wire).unwrap() else {
                        panic!("action")
                    };
                    assert!(look.apply_text_action(decoded));
                }
                let saved = serde_json::json!({ KEY: look });
                let loaded = of(&saved.to_string());
                assert_eq!(loaded, look);
                assert_eq!(loaded.text_appearance.effect, effect);
                assert_eq!(loaded.text_appearance.duration_ms, duration.clamp(100, 1500));
                assert_eq!(loaded.is_default(), effect == TextEffect::Fog && duration == 650);
            }
        }
    }

    #[test]
    fn older_compositor_model_keeps_its_fields_and_defaults_the_new_effect() {
        let mut wire = serde_json::to_value(AssistantLookModel::default()).unwrap();
        wire.as_object_mut().unwrap().remove("text_appearance");
        wire["font"] = serde_json::json!(2);
        let loaded: AssistantLookModel = serde_json::from_value(wire).unwrap();
        assert_eq!(loaded.font, 2);
        assert_eq!(loaded.text_appearance, Default::default());
    }

    #[test]
    fn the_slider_walks_whole_points() {
        assert_eq!(size_at(0.0), SIZE_MIN);
        assert_eq!(size_at(1.0), SIZE_MAX);
        assert_eq!(size_at(0.26), 14.0);
        assert_eq!(size_at(size_value(17.0)), 17.0);
        assert_eq!(sane_size(40.0), SIZE_MAX);
        assert_eq!(sane_size(f32::NAN), SIZE_DEFAULT);
    }

    #[test]
    fn cards_and_densities_by_index() {
        for (i, f) in ChatFont::ALL.iter().enumerate() {
            assert_eq!(f.index(), i);
            assert_eq!(ChatFont::at(i), *f);
        }
        assert_eq!(ChatFont::at(9), ChatFont::Default);
        assert_eq!(ChatFont::Default.family(), None);
        assert!(Density::at(2).gap() > Density::at(1).gap());
        assert_eq!(Density::LABELS.len(), Density::ALL.len());
    }
}
