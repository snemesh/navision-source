// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Внешний вид: the theme as three round previews, the accent as
//! a row of swatches and whether other apps take the look in one group,
//! and glass — «Уменьшить прозрачность» over the sliders of transparency and
//! blur. The wallpaper has a section of its own.

use super::*;
use nova_paint::{slider, Slider, Swatch};

/// The accent row, the kit's `.sw-row`: swatches 28 px, 10 apart.
const SWATCH: f32 = 28.0;
const SWATCH_GAP: f32 = 10.0;
/// The sliders' row: their labels (13 / 600 with the value at the right),
/// the gap to the slider, the row's padding above and below.
const LAB_H: f32 = 18.0;
const LAB_GAP: f32 = 10.0;
const SLIDERS_PAD: f32 = 14.0;
/// Between the two sliders.
const COL_GAP: f32 = 28.0;

/// Внешний вид in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Внешний вид"
    }
    fn words(&self) -> &'static str {
        "оформление тема акцент стекло прозрачность размытие appearance theme accent"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Внешний вид", "Тема, акцент и стекло окон")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Sun, a.chosen)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Акцент", "Оформлять другие приложения", "Уменьшить прозрачность", "Прозрачность", "Размытие"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        AppearanceModel { app_look: true, ..Default::default() }.into()
    }
}

impl PageAction for AppearanceAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            AppearanceAction::Theme(_) => drawn(Role::Radio, "Вариант"),
            AppearanceAction::Accent(i) => fixed(Role::Radio, format!("Акцент {}", i + 1)),
            // Drawn on Стол и Док's page now; the action stays Внешний вид's.
            AppearanceAction::DeskLook(_) => drawn(Role::Radio, "Смена стола"),
        }
    }
    /// Pictures to choose from: the name under it brightens; a swatch does not.
    fn highlights(&self) -> bool {
        matches!(self, AppearanceAction::Theme(_))
    }
}

impl From<AppearanceModel> for SettingsView<'_> {
    fn from(v: AppearanceModel) -> Self {
        SettingsView::new(section::APPEARANCE, v)
    }
}

impl Body for AppearanceModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

fn section(c: &mut Ctx, v: &AppearanceModel, area: RectF, m: &mut dyn Measure) {
    let (mx, mw) = (area.x, area.w);
    let mut g = Group::new(c, "set-look-group", mx, area.y, mw);
    let r = g.custom(c, set::THEMES_H, 0.0);
    themes(c, v, r, m);
    accents(c, v, &mut g, m);
    // GTK's colours and every app's faces (`nova-comp/src/programs/look`).
    let sub = "GTK, Electron и другие — в цветах и шрифтах Navision";
    g.row(c, Row::new("set-app-look", "Оформлять другие приложения", sub, Trail::Switch(v.app_look, Action::Toggle(SettingKey::AppLook))), m);
    let y = g.end(c);
    let y = c.group_title(mx, y + row::GROUP_GAP, "Стекло");
    let mut g = Group::new(c, "set-glass-group", mx, y, mw);
    let sub = "Окна плотнее, фон почти не просвечивает";
    g.row(c, Row::new("set-solid", "Уменьшить прозрачность", sub, Trail::Switch(c.input.solid, Action::Toggle(SettingKey::Solid))), m);
    let r = g.custom(c, 2.0 * SLIDERS_PAD + LAB_H + LAB_GAP + slider::HEIGHT, 0.0);
    glass(c, v, r, m);
    g.end(c);
}

/// Системная, Светлая, Тёмная: round previews in a row of the group, the
/// chosen one ringed.
fn themes(c: &mut Ctx, v: &AppearanceModel, tile: RectF, m: &mut dyn Measure) {
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode);
    let bw = (tile.w - 20.0 - 2.0 * set::GAP) / 3.0;
    let previews = [(Icon::ThemeSystem, "Системная"), (Icon::ThemeLight, "Светлая"), (Icon::ThemeDark, "Тёмная")];
    for (i, (icon, label)) in previews.into_iter().enumerate() {
        let b = RectF::new(tile.x + 10.0 + i as f32 * (bw + set::GAP), tile.y + 10.0, bw, 116.0);
        let on = v.theme == i;
        let pv = RectF::new(b.x + (b.w - set::PREVIEW) / 2.0, b.y + 14.0, set::PREVIEW, set::PREVIEW);
        // `.tprev`: 0 8px 18px -8px ws2; selected adds `0 0 0 3px ring-gap, 0 0 0 5px` accent.
        let lift = (8.0, 18.0, -8.0, p.shadow);
        if on {
            c.shadows(&format!("settings-theme-pv-{i}"), pv, pv.w / 2.0, &[(0.0, 0.0, 3.0, p.ring_gap), (0.0, 0.0, 5.0, c.accent()[0]), lift]);
        } else {
            c.shadows(&format!("settings-theme-pv-{i}"), pv, pv.w / 2.0, &[lift]);
        }
        c.icon(pv, icon, Color::WHITE);
        let glaze = PlateStyle { rim: theme.chrome.preview_glaze, ring: p.hair_soft, ..PlateStyle::fill(pv.w / 2.0, Color::TRANSPARENT, Color::TRANSPARENT) };
        c.plate(format!("settings-theme-glaze-{i}"), pv, glaze);
        let action: Action = AppearanceAction::Theme(i).into();
        c.choice_label(b, pv.y + set::PREVIEW + 10.0, label, on || c.hovered(b, &action), m);
        c.hits.push(Hit { rect: b, action });
    }
}

/// «Акцент» with the chosen one's name, and the swatches at the right.
fn accents(c: &mut Ctx, v: &AppearanceModel, g: &mut Group, m: &mut dyn Measure) {
    let accents = &c.input.theme.accents;
    let n = accents.len();
    let chosen = v.accent.min(n.saturating_sub(1));
    let width = n as f32 * SWATCH + n.saturating_sub(1) as f32 * SWATCH_GAP;
    let name = accents.get(chosen).map_or("", |a| a.name.as_str());
    let placed = g.row(c, Row::new("set-accent", "Акцент", name, Trail::Space(width, SWATCH)), m);
    let text = c.text_color();
    let (mut x, y, r) = (placed.control.x, placed.control.y, placed.rect);
    for (i, a) in accents.iter().enumerate() {
        c.prims.extend(Swatch { gradient: a.gradient, chosen: i == chosen }.prims(&format!("set-accent-{i}"), RectF::new(x, y, SWATCH, SWATCH), text));
        // Each takes half the gap on both sides and the row's height: no dead spots in the row.
        c.hits.push(Hit { rect: RectF::new(x - SWATCH_GAP / 2.0, r.y, SWATCH + SWATCH_GAP, r.h), action: AppearanceAction::Accent(i).into() });
        x += SWATCH + SWATCH_GAP;
    }
}

/// The sliders of transparency and blur side by side in the row `r`,
/// faded and still while «Уменьшить прозрачность» is on.
fn glass(c: &mut Ctx, v: &AppearanceModel, r: RectF, m: &mut dyn Measure) {
    let mut g = c.input.theme.glass;
    if let Some((transparency, blur)) = v.glass {
        (g.transparency, g.blur) = (transparency, blur);
    }
    let col = (r.w - 2.0 * row::PAD - COL_GAP) / 2.0;
    let sliders = [
        (SliderKey::Transparency, "Прозрачность", g.transparency / 100.0, format!("{}%", g.transparency.round())),
        (SliderKey::Blur, "Размытие", g.blur / g.blur_max.max(1.0), format!("{}", g.blur.round())),
    ];
    for (i, (key, label, value, shown)) in sliders.into_iter().enumerate() {
        let x = r.x + row::PAD + i as f32 * (col + COL_GAP);
        let ly = r.y + SLIDERS_PAD;
        let ls = c.ts(13.0, 500, c.text_color());
        let vs = c.ts(13.0, 500, c.text2());
        let vw = m.text_width(&shown, &vs);
        c.text((x, ly + (LAB_H - 13.0 * 1.3) / 2.0), m.ellipsize(label, col - vw - 8.0, &ls), ls);
        c.text((x + col - vw, ly + (LAB_H - 13.0 * 1.3) / 2.0), shown.clone(), vs);
        let track = RectF::new(x, ly + LAB_H + LAB_GAP, col, slider::HEIGHT);
        let tip = (v.sliding == Some(key)).then_some(shown.as_str());
        let s = Slider { value, accent: c.accent(), tip, disabled: c.input.solid };
        let ground = c.ground(false);
        c.prims.extend(s.prims(&format!("set-glass-{i}"), track, &ground, c.pal().track, c.input.theme.chrome.knob, m));
        if !c.input.solid {
            // The knob overhangs the ends by half; a press a little above or below still lands.
            let hit = RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0);
            c.hits.push(Hit { rect: hit, action: Action::Slide(key, track) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;
    use nova_theme::{Appearance, GlassPrefs};

    /// The section, and whether «Уменьшить прозрачность» is on.
    fn view(accent: usize, solid: bool, sliding: Option<SliderKey>) -> (SettingsView<'static>, bool) {
        (AppearanceModel { accent, sliding, app_look: true, theme: 0, glass: None, desk_look: 0, solid }.into(), solid)
    }

    fn scene(t: &Theme, (v, solid): (SettingsView<'static>, bool)) -> Scene {
        let mut inp = input(t, &[]);
        inp.solid = solid;
        inp.settings = Some(&v);
        build(&inp, &mut Mono)
    }

    fn shadow_color(s: &Scene, name: &str) -> Option<Color> {
        s.prims.iter().find_map(|p| match p { Prim::Shadow { id, style, .. } if id == name => Some(style.color), _ => None })
    }

    #[test]
    fn each_switch_is_named_by_its_row() {
        let s = scene(&theme(), view(0, false, None));
        for (key, name) in [(SettingKey::AppLook, "Оформлять другие приложения"), (SettingKey::Solid, "Уменьшить прозрачность")] {
            let hit = s.hits.iter().find(|h| h.action == Action::Toggle(key)).expect("the switch takes a press");
            let said = crate::chrome::access::describe(&s, hit.rect, &hit.action);
            assert_eq!(said, Some((nova_paint::access::Role::Switch, name.into())), "not just «Переключатель»");
        }
        // The model has «Оформлять другие приложения» on; «Уменьшить прозрачность» follows `solid`.
        for solid in [false, true] {
            let s = scene(&theme(), view(0, solid, None));
            let on = |key| s.hits.iter().find(|h| h.action == Action::Toggle(key)).and_then(|h| crate::chrome::access::checked(&s, h.rect));
            assert_eq!((on(SettingKey::AppLook), on(SettingKey::Solid)), (Some(true), Some(solid)), "a screen reader hears whether it is on (#716)");
        }
        let s = scene(&theme(), view(0, false, None));
        let swatch = s.hits.iter().find(|h| !matches!(h.action, Action::Toggle(_))).expect("other places");
        assert_eq!(crate::chrome::access::checked(&s, swatch.rect), None, "only switches are on or off");
    }

    #[test]
    fn six_swatches_the_chosen_one_ringed() {
        let t = theme();
        let s = scene(&t, view(3, false, None));
        // Hits are topmost first: the last drawn comes first.
        let hits: Vec<usize> = s.hits.iter().rev().filter_map(|h| match h.action { Action::Settings(SettingsAction::Appearance(AppearanceAction::Accent(i))) => Some(i), _ => None }).collect();
        assert_eq!(hits, [0, 1, 2, 3, 4, 5]);
        let rings: Vec<usize> = (0..6).filter(|i| shadow_color(&s, &format!("set-accent-{i}-sh2")).is_some()).collect();
        assert_eq!(rings, [3], "only the chosen swatch has its ring");
        let ring = shadow_color(&s, "set-accent-3-sh2").unwrap();
        assert_eq!(ring, nova_paint::accent::ring(t.accents[3].gradient[1], t.light.text));
        let card = plate(&s, "set-look-group").unwrap();
        let last = plate(&s, "set-accent-5").unwrap();
        assert_eq!(card.x + card.w - (last.x + last.w), row::PAD, "the row ends where a switch would");
    }

    #[test]
    fn the_chosen_accent_colours_the_section() {
        let t = theme();
        let rose = t.styled(&Appearance { accent: "rose".into(), ..Default::default() });
        let s = scene(&rose, view(2, false, None));
        let style = |name: &str| s.prims.iter().find_map(|p| match p { Prim::Plate { id, style, .. } if id == name => Some(*style), _ => None }).unwrap();
        assert_eq!(style(&format!("settings-nav-ic-{}", section::APPEARANCE)).top, rose.accent.chosen[0], "the section's icon");
        assert_eq!(style("set-glass-0-fill").top, rose.accent.chosen[0], "the slider's fill");
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "Роза")), "the subtitle names it");
    }

    #[test]
    fn sliders_show_the_theme_s_glass_and_map_the_track() {
        let t = theme().styled(&Appearance { glass: GlassPrefs { transparency: Some(25.0), blur: Some(48.0), blur_in_vm: None }, ..Default::default() });
        let s = scene(&t, view(0, false, Some(SliderKey::Blur)));
        let slides: Vec<(SliderKey, RectF)> = s.hits.iter().rev().filter_map(|h| match h.action { Action::Slide(k, r) => Some((k, r)), _ => None }).collect();
        assert_eq!(slides.iter().map(|s| s.0).collect::<Vec<_>>(), [SliderKey::Transparency, SliderKey::Blur]);
        let (_, track) = slides[0];
        let knob = plate(&s, "set-glass-0-knob").unwrap();
        assert_eq!(knob.x + knob.w / 2.0, track.x + track.w * 0.25);
        let texts: Vec<&str> = s.prims.iter().filter_map(|p| match p { Prim::Text { text, .. } => Some(text.as_str()), _ => None }).collect();
        assert!(texts.contains(&"25%") && texts.contains(&"48"));
        assert!(plate(&s, "set-glass-1-tip").is_some() && plate(&s, "set-glass-0-tip").is_none(), "the held slider shows its tip");
    }

    #[test]
    fn reduced_transparency_stills_the_sliders() {
        let t = theme();
        let s = scene(&t, view(0, true, None));
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Slide(..))));
        assert!(plate(&s, "set-glass-0-knob").is_some(), "still shown, faded");
    }

    #[test]
    fn the_section_fits_the_window_on_1080p_and_1440x900() {
        let t = theme();
        for output in [(1920.0, 1080.0), (1440.0, 900.0)] {
            let mut inp = input(&t, &[]);
            inp.output = output;
            inp.zone = RectF::new(0.0, 0.0, output.0, output.1);
            let (v, _) = view(0, false, None);
            inp.settings = Some(&v);
            let s = build(&inp, &mut Mono);
            let last = plate(&s, "set-glass-group").unwrap();
            assert!(last.y + last.h <= super::super::tests::floor(&s), "{output:?}: {} > {}", last.y + last.h, super::super::tests::floor(&s));
            assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Settings(SettingsAction::Appearance(AppearanceAction::DeskLook(_))))), "«Смена стола» is Стол и Док's");
        }
    }

    #[test]
    fn a_pointed_at_theme_brightens_its_name() {
        let t = theme();
        let mut inp = input(&t, &[]);
        let (v, _) = view(0, false, None);
        inp.settings = Some(&v);
        let s = build(&inp, &mut Mono);
        let hit = s.hits.iter().find(|h| h.action == AppearanceAction::Theme(1).into()).unwrap().clone();
        assert!(highlights(&hit.action));
        inp.hover = Some(&hit);
        let s = build(&inp, &mut Mono);
        let color = s.prims.iter().find_map(|p| match p { Prim::Text { text, style, .. } if text == "Светлая" => Some(style.color), _ => None }).unwrap();
        assert_eq!(color, t.light.text);
    }
}
