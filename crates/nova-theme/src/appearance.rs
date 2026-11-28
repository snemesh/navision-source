// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's look over the tokens: which accent, how clear and how blurred
//! glass is (Settings → Внешний вид), as `settings.json` keeps it, and the
//! theme that follows from it.

use crate::{AccentOption, Theme};
use serde::{Deserialize, Serialize};

/// What the user chose; whatever is missing is as the tokens design it.
/// The compositor writes it into `settings.json` with its other settings;
/// the apps read it from there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// Id of one of [`Theme::accents`]; empty or unknown: the first.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub accent: String,
    #[serde(skip_serializing_if = "GlassPrefs::is_default")]
    pub glass: GlassPrefs,
}

/// The glass sliders, rounded to whole steps as the kit shows them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlassPrefs {
    /// «Прозрачность», 0 (matte) to 100 %.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transparency: Option<f32>,
    /// «Размытие», 0 to the tokens' `blurMax` px.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur: Option<f32>,
    /// Blur glass on a virtual GPU too. Unset: no, glass is plain there
    /// (`nova_render::gpu::plain_glass`), since a VM's GPU makes the blur's
    /// textures through its host and the dock stalled for it. The same
    /// for a monitor without a GPU driver, drawn on the CPU.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur_in_vm: Option<bool>,
}

impl GlassPrefs {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Appearance {
    /// From the settings file's text: its `accent` and `glass`, the rest
    /// ignored; anything unreadable is the default.
    pub fn parse(settings: &str) -> Self {
        serde_json::from_str(settings).unwrap_or_default()
    }
}

/// The kit's `--ga`, the alpha of glass at a «Прозрачность» of `t` %: 1 at
/// 0 %, 0.55 at the designed 60 %, 0.25 at 100 %.
pub fn glass_alpha(t: f32) -> f32 {
    1.0 - t.clamp(0.0, 100.0) / 100.0 * 0.75
}

/// The least alpha of the terminal's dark glass, at 100 %: its light text
/// stays readable over a light wallpaper.
const TERM_LEAST: f32 = 0.6;

/// The terminal's glass, designed `a` dense, at a «Прозрачность» of `t` %
/// (designed at `designed` %): matte at 0 %, as designed at the designed
/// value, [`TERM_LEAST`] at 100 %, evenly in the kit's `--ga` between.
fn term_alpha(a: f32, t: f32, designed: f32) -> f32 {
    let (ga, at) = (glass_alpha(t), glass_alpha(designed));
    if ga >= at {
        a + (1.0 - a) * (ga - at) / (1.0 - at).max(1e-6)
    } else {
        a - (a - TERM_LEAST.min(a)) * (at - ga) / (at - glass_alpha(100.0)).max(1e-6)
    }
}

impl Theme {
    /// Where `id` is in [`Theme::accents`]; an unknown id is the first.
    pub fn accent_index(&self, id: &str) -> usize {
        self.accents.iter().position(|a| a.id == id).unwrap_or(0)
    }

    /// The accent the user chose.
    pub fn accent_option(&self, look: &Appearance) -> &AccentOption {
        &self.accents[self.accent_index(&look.accent)]
    }

    /// This theme, as loaded from the tokens, in the user's look: the chosen
    /// accent, and window glass, the terminal's too, denser or clearer by
    /// «Прозрачность» (glass of panels follows [`crate::Glass::density`]
    /// where it is drawn).
    pub fn styled(&self, look: &Appearance) -> Theme {
        let mut t = self.clone();
        t.accent.chosen = self.accent_option(look).gradient;
        let g = &mut t.glass;
        g.transparency = look.glass.transparency.unwrap_or(g.designed).clamp(0.0, 100.0).round();
        g.blur = look.glass.blur.unwrap_or(g.blur).clamp(0.0, g.blur_max).round();
        let k = g.density();
        for p in [&mut t.light, &mut t.dark] {
            p.window.a = (p.window.a * k).min(1.0);
            p.window_dim.a = (p.window_dim.a * k).min(1.0);
        }
        let term = &mut t.terminal.frame_blur;
        term.a = term_alpha(term.a, g.transparency, g.designed);
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    const TOKENS: &str = include_str!("../../../design/tokens.json");

    #[test]
    fn the_six_accents_of_the_kit() {
        let t = Theme::from_json(TOKENS).unwrap();
        let ids: Vec<&str> = t.accents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["indigo", "violet", "rose", "orange", "emerald", "graphite"]);
        assert_eq!(t.accents[1].gradient, [Color::hex(0xA68AF7), Color::hex(0x7A4AE6)]);
        assert_eq!(t.accents[5].name, "Графит");
    }

    #[test]
    fn the_accent_comes_from_settings_json() {
        let t = Theme::from_json(TOKENS).unwrap();
        let look = Appearance::parse(r#"{"theme":"dark","accent":"orange","dust":false}"#);
        assert_eq!(t.styled(&look).accent.chosen, [Color::hex(0xF9AE78), Color::hex(0xF27F3D)]);
        for missing in [r#"{"theme":"dark"}"#, r#"{"accent":"teal"}"#, "not json"] {
            assert_eq!(t.styled(&Appearance::parse(missing)).accent.chosen, t.accents[0].gradient, "{missing}");
        }
    }

    #[test]
    fn transparency_moves_window_glass_the_kit_s_way() {
        let t = Theme::from_json(TOKENS).unwrap();
        assert_eq!(t.styled(&Appearance::default()), t, "no choice: the tokens as they are");
        let at = |transparency: f32| t.styled(&Appearance { glass: GlassPrefs { transparency: Some(transparency), blur: None, blur_in_vm: None }, ..Default::default() });
        assert_eq!(at(0.0).light.window.a, 1.0, "0 %: matte");
        assert!(at(100.0).light.window.a < t.light.window.a * 0.5, "100 %: clearer than half the design");
        assert_eq!(at(60.0).light.window, t.light.window);
        assert_eq!(at(140.0).glass.transparency, 100.0, "hand-edited values come back into range");
        assert!((glass_alpha(60.0) - 0.55).abs() < 1e-6, "the kit's --ga");
    }

    #[test]
    fn transparency_moves_the_terminal_s_glass_too() {
        let t = Theme::from_json(TOKENS).unwrap();
        let term = |transparency: f32| t.styled(&Appearance { glass: GlassPrefs { transparency: Some(transparency), blur: None, blur_in_vm: None }, ..Default::default() }).terminal.frame_blur;
        let designed = t.terminal.frame_blur;
        assert_eq!(term(60.0), designed, "as designed");
        assert_eq!(term(0.0).a, 1.0, "0 %: matte");
        assert!((term(100.0).a - TERM_LEAST).abs() < 1e-6, "100 %: as clear as its light text allows");
        let steps: Vec<f32> = [0.0, 20.0, 40.0, 60.0, 70.0, 80.0, 90.0, 100.0].map(|v| term(v).a).to_vec();
        assert!(steps.windows(2).all(|w| w[1] < w[0]), "every step of the slider shows: {steps:?}");
        assert_eq!((term(100.0).r, term(100.0).g, term(100.0).b), (designed.r, designed.g, designed.b), "the tint stays");
    }

    #[test]
    fn blur_stays_within_the_slider() {
        let t = Theme::from_json(TOKENS).unwrap();
        let look = |blur: f32| Appearance { glass: GlassPrefs { transparency: None, blur: Some(blur), blur_in_vm: None }, ..Default::default() };
        assert_eq!(t.styled(&look(80.0)).glass.blur, 60.0);
        assert_eq!(t.styled(&look(12.4)).glass.blur, 12.0);
        assert_eq!(t.styled(&look(12.4)).light.window, t.light.window, "blur leaves the tint alone");
    }

    #[test]
    fn frosted_glass_blurs_as_settings_json_says() {
        let t = Theme::from_json(TOKENS).unwrap();
        let frost = |settings: &str| t.styled(&Appearance::parse(settings)).glass.frost();
        assert_eq!(frost(r#"{"glass":{"blur":60}}"#), 60.0);
        assert_eq!(frost(r#"{"glass":{"blur":20}}"#), 20.0);
        assert_eq!(frost(r#"{"glass":{"blur":0}}"#), 8.0, "at nought text under it still does not read through");
        assert_eq!(frost(r#"{"theme":"dark"}"#), 36.0, "as designed");
    }

    #[test]
    fn only_what_was_chosen_is_written() {
        assert_eq!(serde_json::to_string(&Appearance::default()).unwrap(), "{}");
        let look = Appearance { accent: "rose".into(), glass: GlassPrefs { transparency: Some(45.0), blur: None, blur_in_vm: None } };
        assert_eq!(serde_json::to_string(&look).unwrap(), r#"{"accent":"rose","glass":{"transparency":45.0}}"#);
    }
}
