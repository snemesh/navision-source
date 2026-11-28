// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The materials of controls as the tokens set them (`glass.liquid`,
//! `glass.thinPlate`): how the liquid glass of buttons and the thin glass
//! of keycaps, grooves and the toggle's bead read on a light and on a dark
//! ground. Whatever the tokens leave out is as the UI kit ships it.

use crate::{Color, Mode, ThemeError};
use serde::Deserialize;

/// Liquid Glass of buttons and chosen segments (the kit's «Кнопка из
/// жидкого стекла», preset «Обычное») on one ground: alphas from 0 to 1,
/// lifts as shares added to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LiquidGlass {
    /// The veil of the clear body, white at this alpha.
    pub body: f32,
    /// The rim at its brightest.
    pub rim: f32,
    /// The rim blurred inward.
    pub bloom: f32,
    /// The glow along the thickness of clear glass…
    pub glow: f32,
    /// …and of accent glass.
    pub glow_accent: f32,
    /// The drop shadow, in the ground's shadow colour.
    pub shadow: f32,
    /// The 0.5 px outline, in the ground's edge colour.
    pub ring: f32,
    /// The plate lying in a segment groove: denser, so the choice reads at a glance.
    pub in_groove: f32,
    /// Accent glass: the tint at this alpha…
    pub accent_body: f32,
    /// …its rim a little softer than clear glass's.
    pub accent_rim: f32,
    pub hover: Hover,
    pub press: PressLight,
    /// Floating over text and pictures, the shadow is this much denser so the glass holds.
    pub over_content: f32,
    pub lens: Lens,
    /// A dead control: every colour at this share of its alpha.
    pub disabled: f32,
}

/// The pointer on glass: the veil `body` denser, the rim `rim` brighter, a
/// faint light under the pointer, `spot.0` there and `spot.1` at 0.45 of its reach.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Hover {
    pub body: f32,
    pub rim: f32,
    pub spot: (f32, f32),
}

/// Glass held down (the kit's `.btn:active`, `--prs` and `--glow` at 1):
/// light from within, `spot.0` where it was touched and `spot.1` at 0.45
/// of its reach; the rim, its bloom and the glow along the thickness
/// brighter by `rim`, `bloom` and `glow`; the glass `grow` bigger, its
/// shadow `drop` of the height lower, `blur` of it softer, `shadow` denser.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct PressLight {
    pub spot: (f32, f32),
    pub rim: f32,
    pub bloom: f32,
    pub glow: f32,
    pub grow: f32,
    pub drop: f32,
    pub blur: f32,
    pub shadow: f32,
}

/// What is under glass over content, as its edge shows it (the kit's
/// `backdrop-filter: url(#lens) blur(2.5px) saturate(1.8)`): bent inward
/// by up to `bend` px at the edge, blurred `blur` px, its colours
/// `saturate` times as rich.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Lens {
    pub bend: f32,
    pub blur: f32,
    pub saturate: f32,
}

impl LiquidGlass {
    pub const LIGHT: LiquidGlass = LiquidGlass {
        body: 0.14,
        rim: 0.9,
        bloom: 0.5,
        glow: 0.4,
        glow_accent: 0.16,
        shadow: 0.08,
        ring: 0.09,
        in_groove: 0.72,
        accent_body: 0.88,
        accent_rim: 0.7,
        hover: Hover { body: 0.04, rim: 0.15, spot: (0.10, 0.03) },
        press: PressLight { spot: (0.42, 0.12), rim: 0.3, bloom: 0.4, glow: 0.5, grow: 0.035, drop: 0.04, blur: 0.15, shadow: 0.3 },
        over_content: 1.8,
        lens: Lens { bend: 5.0, blur: 2.5, saturate: 1.8 },
        disabled: 0.45,
    };
    /// Smoky: a thinner veil and a dimmer rim, a denser shadow.
    pub const DARK: LiquidGlass = LiquidGlass { body: 0.063, rim: 0.56, bloom: 0.35, glow: 0.2, glow_accent: 0.08, shadow: 0.19, ring: 0.32, in_groove: 0.12, ..Self::LIGHT };

    /// As the kit ships it.
    pub const fn designed(mode: Mode) -> Self {
        match mode {
            Mode::Light => Self::LIGHT,
            Mode::Dark => Self::DARK,
        }
    }
}

/// Thin glass on matte glass (keycaps, the grooves toggles and segments run
/// in, the toggle's bead) on one ground: a plate about 2 mm thick, read as
/// 1 mm, whose section is a low dome.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ThinGlass {
    /// The plate's body, white at this alpha.
    pub body: f32,
    /// How strong the dome's light band under the top edge is…
    pub light: f32,
    /// …and its shade over the bottom one.
    pub shade: f32,
    /// The light line along the top edge, the one along the bottom, the inner ring.
    pub rim: f32,
    pub edge: f32,
    pub ring: f32,
    /// The 0.5 px outline, in the ground's edge colour.
    pub hair: f32,
    /// The contact shadow and the soft one, in the ground's shadow colour.
    pub contact: f32,
    pub soft: f32,
    pub groove: GrooveGlass,
    /// The bead's own colour; `None`: the knob it is given.
    pub bead: Option<Color>,
    /// Depth of the groove toggles and segments run in, pressed into the tile.
    pub groove_depth: f32,
    /// Thickness of the toggle's bead: round and dense.
    pub bead_depth: f32,
    /// Keycaps are hints, not buttons: their glass is this share of the bead's.
    pub key_share: f32,
}

/// A groove on one ground: its tint (the ground's shadow colour at `fill`),
/// the shade line under the top edge, the light line over the bottom one
/// and the light lip of the tile below it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct GrooveGlass {
    pub fill: f32,
    pub top: f32,
    pub lip: f32,
    pub out: f32,
}

impl ThinGlass {
    pub const LIGHT: ThinGlass = ThinGlass {
        body: 0.42,
        light: 1.0,
        shade: 1.0,
        rim: 0.92,
        edge: 0.40,
        ring: 0.45,
        hair: 0.10,
        contact: 0.12,
        soft: 0.14,
        groove: GrooveGlass { fill: 0.085, top: 0.16, lip: 0.65, out: 0.6 },
        bead: None,
        groove_depth: 1.0,
        bead_depth: 1.5,
        key_share: 0.65,
    };
    /// Less light and more shade; a bead that does not glare.
    pub const DARK: ThinGlass = ThinGlass {
        body: 0.08,
        light: 0.6,
        shade: 1.8,
        rim: 0.42,
        edge: 0.14,
        ring: 0.12,
        hair: 0.42,
        contact: 0.32,
        soft: 0.38,
        groove: GrooveGlass { fill: 0.30, top: 0.45, lip: 0.10, out: 0.07 },
        bead: Some(Color::rgba(238.0 / 255.0, 240.0 / 255.0, 250.0 / 255.0, 1.0)),
        ..Self::LIGHT
    };

    /// As the kit ships it.
    pub const fn designed(mode: Mode) -> Self {
        match mode {
            Mode::Light => Self::LIGHT,
            Mode::Dark => Self::DARK,
        }
    }

    /// How thick a keycap's glass is.
    pub fn key_depth(&self) -> f32 {
        self.bead_depth * self.key_share
    }
}

/// `glass.liquid`: a look per ground, the rest shared.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LiquidRaw {
    light: Option<LiquidLookRaw>,
    dark: Option<LiquidLookRaw>,
    accent: Option<AccentGlassRaw>,
    hover: Option<Hover>,
    press: Option<PressLight>,
    over_content: Option<f32>,
    lens: Option<Lens>,
    disabled: Option<f32>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
struct LiquidLookRaw {
    body: f32,
    rim: f32,
    bloom: f32,
    glow: f32,
    glow_accent: f32,
    shadow: f32,
    ring: f32,
    in_groove: f32,
}

#[derive(Deserialize, Clone, Copy)]
struct AccentGlassRaw {
    body: f32,
    rim: f32,
}

impl LiquidRaw {
    pub(crate) fn glass(&self, mode: Mode) -> LiquidGlass {
        let d = LiquidGlass::designed(mode);
        let look = match mode {
            Mode::Light => self.light,
            Mode::Dark => self.dark,
        };
        let g = match look {
            Some(l) => LiquidGlass { body: l.body, rim: l.rim, bloom: l.bloom, glow: l.glow, glow_accent: l.glow_accent, shadow: l.shadow, ring: l.ring, in_groove: l.in_groove, ..d },
            None => d,
        };
        let (accent_body, accent_rim) = self.accent.map_or((d.accent_body, d.accent_rim), |a| (a.body, a.rim));
        LiquidGlass {
            accent_body,
            accent_rim,
            hover: self.hover.unwrap_or(d.hover),
            press: self.press.unwrap_or(d.press),
            over_content: self.over_content.unwrap_or(d.over_content),
            lens: self.lens.unwrap_or(d.lens),
            disabled: self.disabled.unwrap_or(d.disabled),
            ..g
        }
    }
}

/// `glass.thinPlate`: a look per ground, the thicknesses shared.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ThinRaw {
    groove_depth: Option<f32>,
    bead_depth: Option<f32>,
    key_share: Option<f32>,
    light: Option<ThinLookRaw>,
    dark: Option<ThinLookRaw>,
}

#[derive(Deserialize)]
struct ThinLookRaw {
    body: f32,
    light: f32,
    shade: f32,
    rim: f32,
    edge: f32,
    ring: f32,
    hair: f32,
    contact: f32,
    soft: f32,
    groove: GrooveGlass,
    #[serde(default)]
    bead: Option<String>,
}

impl ThinRaw {
    pub(crate) fn glass(&self, mode: Mode) -> Result<ThinGlass, ThemeError> {
        let d = ThinGlass::designed(mode);
        let look = match mode {
            Mode::Light => &self.light,
            Mode::Dark => &self.dark,
        };
        let g = match look {
            Some(l) => ThinGlass {
                body: l.body,
                light: l.light,
                shade: l.shade,
                rim: l.rim,
                edge: l.edge,
                ring: l.ring,
                hair: l.hair,
                contact: l.contact,
                soft: l.soft,
                groove: l.groove,
                bead: match &l.bead {
                    Some(v) => Some(v.parse().map_err(|source| ThemeError::Color { field: "thinPlate.bead", value: v.clone(), source })?),
                    None => d.bead,
                },
                ..d
            },
            None => d,
        };
        Ok(ThinGlass {
            groove_depth: self.groove_depth.unwrap_or(d.groove_depth),
            bead_depth: self.bead_depth.unwrap_or(d.bead_depth),
            key_share: self.key_share.unwrap_or(d.key_share),
            ..g
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_tokens_are_as_designed() {
        let none = LiquidRaw::default();
        assert_eq!((none.glass(Mode::Light), none.glass(Mode::Dark)), (LiquidGlass::LIGHT, LiquidGlass::DARK));
        let none = ThinRaw::default();
        assert_eq!((none.glass(Mode::Light).unwrap(), none.glass(Mode::Dark).unwrap()), (ThinGlass::LIGHT, ThinGlass::DARK));
    }

    #[test]
    fn a_look_for_one_ground_leaves_the_other_and_the_shared_parts() {
        let raw: LiquidRaw = serde_json::from_str(r#"{"dark":{"body":0.1,"rim":0.5,"bloom":0.3,"glow":0.2,"glowAccent":0.1,"shadow":0.2,"ring":0.3,"inGroove":0.2},"disabled":0.5}"#).unwrap();
        assert_eq!(raw.glass(Mode::Light), LiquidGlass { disabled: 0.5, ..LiquidGlass::LIGHT });
        let dark = raw.glass(Mode::Dark);
        assert_eq!((dark.body, dark.in_groove, dark.press, dark.disabled), (0.1, 0.2, LiquidGlass::DARK.press, 0.5));
    }

    #[test]
    fn a_dark_look_without_a_bead_keeps_the_soft_one() {
        let look = r#"{"body":0.1,"light":0.6,"shade":1.8,"rim":0.4,"edge":0.1,"ring":0.1,"hair":0.4,"contact":0.3,"soft":0.4,"groove":{"fill":0.3,"top":0.4,"lip":0.1,"out":0.1}"#;
        let raw: ThinRaw = serde_json::from_str(&format!(r#"{{"dark":{look}}}}}"#)).unwrap();
        assert_eq!(raw.glass(Mode::Dark).unwrap().bead, ThinGlass::DARK.bead);
        let raw: ThinRaw = serde_json::from_str(&format!(r#"{{"dark":{look},"bead":"blue-ish"}}}}"#)).unwrap();
        assert!(matches!(raw.glass(Mode::Dark), Err(ThemeError::Color { field: "thinPlate.bead", .. })));
    }

    #[test]
    fn a_keycap_is_thinner_than_the_bead() {
        assert_eq!(ThinGlass::LIGHT.key_depth(), 1.5 * 0.65);
    }

    /// The prototype cannot read the tokens: `scripts/glass-css` writes
    /// their glass into it. Here what it wrote is what the shell draws.
    #[test]
    fn the_prototype_draws_the_glass_of_the_tokens() {
        let t = crate::Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        let page = include_str!("../../../design/prototype/index.html");
        let vars = |name: &str| -> Vec<(String, String)> {
            let open = format!("/* glass tokens ({name}) */");
            let at = page.find(&open).unwrap_or_else(|| panic!("no glass tokens ({name}) in the prototype")) + open.len();
            let end = at + page[at..].find("/* end of glass tokens */").unwrap();
            page[at..end].split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())).collect()
        };
        let get = |vars: &[(String, String)], k: &str| vars.iter().find(|(n, _)| n == k).unwrap_or_else(|| panic!("no {k}")).1.clone();
        let num = |vars: &[(String, String)], k: &str| get(vars, k).parse::<f32>().unwrap_or_else(|_| panic!("{k} is no number"));
        let rgb = |c: Color| format!("{},{},{}", (c.r * 255.0).round(), (c.g * 255.0).round(), (c.b * 255.0).round());
        let liquid = |l: &LiquidGlass| [("--lg-body", l.body), ("--lg-rim", l.rim), ("--lg-bloom", l.bloom), ("--lg-glow", l.glow), ("--lg-sh", l.shadow), ("--lg-ring", l.ring)];
        for (name, p) in [("light", &t.light), ("dark", &t.dark)] {
            let v = vars(name);
            let (l, g) = (&p.liquid, &p.thin);
            let plate = [("--gl-body", g.body), ("--gl-hlK", g.light), ("--gl-shK", g.shade), ("--gl-rimA", g.rim), ("--gl-rimBA", g.edge), ("--gl-ringA", g.ring), ("--gl-hairA", g.hair), ("--gl-cA", g.contact), ("--gl-aA", g.soft)];
            let groove = [("--gr-top", g.groove.top), ("--gr-lip", g.groove.lip), ("--gr-out", g.groove.out), ("--gr-plate", l.in_groove), ("--lg-glow-pri", l.glow_accent)];
            for (k, want) in liquid(l).into_iter().chain(plate).chain(groove) {
                assert_eq!(num(&v, k), want, "{name} {k}");
            }
            assert_eq!((get(&v, "--gl-sh"), get(&v, "--gl-edge")), (rgb(p.shadow), rgb(p.edge)), "{name}");
            assert_eq!(get(&v, "--gr-fill").parse::<Color>().unwrap(), p.shadow.with_alpha(g.groove.fill), "{name}");
            assert_eq!(get(&v, "--bead").parse::<Color>().unwrap(), g.bead.unwrap_or(t.chrome.knob), "{name}");
        }
        let (v, l) = (vars("light"), &t.light.liquid);
        let (h, k) = (l.hover, l.press);
        for (name, want) in [
            ("--lg-pri", l.accent_body),
            ("--lg-pri-rim", l.accent_rim),
            ("--lg-hov-body", h.body),
            ("--lg-hov-rim", h.rim),
            ("--lg-hov-spot", h.spot.0),
            ("--lg-hov-spot-mid", h.spot.1),
            ("--lg-prs-spot", k.spot.0),
            ("--lg-prs-spot-mid", k.spot.1),
            ("--lg-prs-rim", k.rim),
            ("--lg-prs-bloom", k.bloom),
            ("--lg-prs-glow", k.glow),
            ("--lg-grow", k.grow),
            ("--lg-prs-drop", k.drop),
            ("--lg-prs-blur", k.blur),
            ("--lg-prs-sh", k.shadow),
            ("--lg-dead", l.disabled),
        ] {
            assert_eq!(num(&v, name), want, "{name}");
        }
        assert_eq!(t.light.liquid.press, t.dark.liquid.press, "the prototype shares what the press does");
        // A terminal's title bar is dark in both themes, and so is the glass of its buttons.
        let term = vars("term");
        for (k, want) in liquid(&t.dark.liquid) {
            assert_eq!(num(&term, k), want, "term {k}");
        }
        assert_eq!(get(&term, "--gl-sh"), rgb(t.dark.shadow));
    }
}
