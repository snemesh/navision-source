// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Мониторы, as macOS's Displays: the monitors as pictures on
//! top ([`screens`]), a mode on trial ringed under them ([`trial`]), the
//! interface size as cards ([`scales`]), the size and refresh rate as
//! menus with the colour each goes out in, variable refresh as switches,
//! and the control centre's brightness and night mode.

use super::picker::{self, pk};
use super::*;
use nova_paint::{slider, Slider};
use nova_settings::{MonitorMenu, Screen};

mod modes;
mod scales;
mod screens;
mod trial;

/// The width of the brightness slider, as the other pages' sliders.
const SLIDER_W: f32 = 240.0;

/// Мониторы in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Мониторы"
    }
    fn words(&self) -> &'static str {
        "монитор экран дисплей разрешение масштаб размер частота герцы яркость ночной displays monitor"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Мониторы", "Размер интерфейса, разрешение, частота и яркость")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Monitor, a.mint)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Размер интерфейса", "Разрешение", "Частота обновления", "Адаптивная частота", "Яркость", "Ночной режим"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        tests::model(Some(tests::g8(None, Some(true)))).into()
    }
}

impl PageAction for MonitorAction {
    fn access(&self, backdrop: bool) -> Option<AccessRow> {
        match self {
            MonitorAction::Keep => drawn(Role::Button, "Оставить"),
            MonitorAction::Flip => drawn(Role::Button, "Сравнить"),
            MonitorAction::Revert => drawn(Role::Button, "Вернуть"),
            MonitorAction::Monitor(_) => drawn(Role::Radio, "Монитор"),
            MonitorAction::Scale(_) => drawn(Role::Radio, "Размер интерфейса"),
            MonitorAction::Resolution(_) => drawn(Role::MenuItem, "Разрешение"),
            MonitorAction::Refresh(_) => drawn(Role::MenuItem, "Частота обновления"),
            MonitorAction::Menu(MonitorMenu::Size) => drawn(Role::Button, "Разрешение"),
            MonitorAction::Menu(MonitorMenu::Refresh) => drawn(Role::Button, "Частота обновления"),
            MonitorAction::CloseMenu if backdrop => None,
            MonitorAction::CloseMenu => drawn(Role::Button, "Закрыть"),
            MonitorAction::Night(_) => fixed(Role::Toggle, "Ночной режим"),
        }
    }
    /// Pictures, cards, menus and their choices light under the pointer;
    /// a switch does not.
    fn highlights(&self) -> bool {
        !matches!(self, MonitorAction::CloseMenu | MonitorAction::Night(_))
    }
    /// Dialog buttons: the glass brightens, and they act when let go.
    fn pressable(&self) -> bool {
        matches!(self, MonitorAction::Keep | MonitorAction::Flip | MonitorAction::Revert)
    }
}

impl From<MonitorsModel> for SettingsView<'static> {
    fn from(v: MonitorsModel) -> Self {
        SettingsView::new(section::MONITORS, v)
    }
}

impl Body for MonitorsModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

fn section(c: &mut Ctx, v: &MonitorsModel, area: RectF, m: &mut dyn Measure) {
    let (mx, mw, bottom) = (area.x, area.w, area.y + area.h);
    let (y, open) = match &v.displays {
        Some(d) => displays(c, d, area, m),
        None => (c.footnotes(mx, area.y - row::NOTE.0, mw, bottom, &["Этот сеанс Navision не управляет мониторами"], m), None),
    };
    let mut g = Group::new(c, "set-mon-light-group", mx, y + row::GROUP_GAP, mw);
    brightness(c, &mut g, v, m);
    let night = MonitorAction::Night(!v.night).into();
    g.row(c, Row::new("set-mon-night", "Ночной режим", "Тёплые цвета экрана: меньше синего вечером", Trail::Switch(v.night, night)), m);
    g.end(c);
    // Open last, over the rest of the page.
    if let (Some(d), Some(anchor)) = (&v.displays, open) {
        modes::menu(c, d, anchor, m);
    }
}

/// The monitor shown and its modes; returns where they end, and where the
/// button of the menu that is open is.
fn displays(c: &mut Ctx, d: &DisplaysModel, area: RectF, m: &mut dyn Measure) -> (f32, Option<RectF>) {
    let (mx, mw, bottom) = (area.x, area.w, area.y + area.h);
    let mut y = area.y;
    if !d.screens.is_empty() {
        let mut g = Group::new(c, "set-mon-screens", mx, y, mw);
        screens::draw(c, &mut g, d, m);
        y = g.end(c) + row::GROUP_GAP;
    }
    if let Some(left) = d.trial {
        y = trial::draw(c, mx, y, mw, left, d, m) + row::GROUP_GAP;
    }
    y = c.group_title(mx, y, "Размер интерфейса");
    let mut g = Group::new(c, "set-mon-scales", mx, y, mw);
    let note = scales::draw(c, &mut g, d, m);
    y = g.end(c);
    y = c.footnotes(mx, y, mw, bottom, &[&note], m) + row::GROUP_GAP;
    let mut g = Group::new(c, "set-mon-group", mx, y, mw);
    let open = modes::rows(c, &mut g, d, m);
    if let Some(on) = d.vrr {
        g.row(c, Row::new("set-mon-vrr", "Адаптивная частота", &d.vrr_note, Trail::Switch(on, Action::Toggle(SettingKey::Vrr))), m);
        if let Some(always) = d.vrr_always {
            let sub = "Кадры стола приходят неровно: отклик хуже";
            g.row(c, Row::new("set-mon-vrr-always", "И на рабочем столе", sub, Trail::Switch(always, Action::Toggle(SettingKey::VrrAlways))), m);
        }
    }
    y = g.end(c);
    let vrr = if d.vrr.is_none() { "Адаптивной частоты (FreeSync) у этого монитора нет" } else { "" };
    let trial = "Новый режим включается на пробу: 15 секунд можно сравнить со старым (пробел) и оставить или вернуть";
    (c.footnotes(mx, y, mw, bottom, &[vrr, trial, "Без ответа вернётся прежний"], m), open)
}

/// «Яркость»: the control centre's slider, by DDC/CI or NovaOS's own dimming.
fn brightness(c: &mut Ctx, g: &mut Group, v: &MonitorsModel, m: &mut dyn Measure) {
    let sub = match (v.brightness, v.brightness_ddc) {
        (None, _) => "Ещё не известна: спрашиваю мониторы",
        (Some(_), true) => "Мониторы, которые отвечают по DDC/CI",
        (Some(_), false) => "Монитор не отвечает по DDC/CI: Navision приглушает картинку сама",
    };
    let sw = SLIDER_W.min(g.width() * 0.45);
    let placed = g.row(c, Row::new("set-mon-brightness", "Яркость", sub, Trail::Space(sw, slider::HEIGHT)), m);
    let track = RectF::new(placed.control.x, placed.control.y, placed.control.w, slider::HEIGHT);
    let value = v.brightness.map_or(0.0, |p| f32::from(p) / 100.0);
    let s = Slider { value, accent: c.accent(), tip: None, disabled: v.brightness.is_none() };
    let ground = c.ground(false);
    c.prims.extend(s.prims("set-mon-brightness-slider", track, &ground, c.pal().track, c.input.theme.chrome.knob, m));
    if v.brightness.is_some() {
        let hit = RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0);
        c.hits.push(Hit { rect: hit, action: Action::Slide(SliderKey::Brightness, track) });
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    pub(super) fn model(displays: Option<DisplaysModel>) -> MonitorsModel {
        MonitorsModel { displays, brightness: Some(70), brightness_ddc: true, night: false }
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    pub(super) fn g8(trial: Option<u32>, vrr: Option<bool>) -> DisplaysModel {
        DisplaysModel {
            monitors: Vec::new(),
            monitor: 0,
            title: "Samsung Odyssey G8".into(),
            subtitle: "HDMI-A-1 · 32″ · 3840 × 2160 при 240 Гц".into(),
            sizes: strings(&["3840×2160", "2560×1440", "1920×1080"]),
            size: 0,
            refreshes: strings(&["240", "120", "60"]),
            refresh: 0,
            hz_note: String::new(),
            scales: strings(&["100", "125", "150", "175", "200"]),
            scale: 2,
            vrr,
            vrr_note: "FreeSync 48–240 Гц в полноэкранных играх и видео".into(),
            vrr_always: vrr.filter(|on| *on).map(|_| false),
            size_colors: Vec::new(),
            refresh_colors: Vec::new(),
            trial,
            trial_before: false,
            trial_other: String::new(),
            screens: vec![Screen { name: "Odyssey G8".into(), facts: "32″ · HDMI".into(), pixels: (3840, 2160), cm: (70, 39) }],
            wallpaper: 0,
            size_native: Some(0),
            scale_auto: Some(2),
            looks_like: strings(&["3840 × 2160", "3072 × 1728", "2560 × 1440", "2194 × 1234", "1920 × 1080"]),
            menu: None,
        }
    }

    pub(super) fn scene_of(v: MonitorsModel) -> Scene {
        let t = theme();
        let mut inp = input(&t, &[]);
        // Tall enough for the whole page: it scrolls in a lower window.
        inp.output = (1920.0, 2400.0);
        let view: SettingsView = v.into();
        inp.settings = Some(&view);
        build(&inp, &mut Mono)
    }

    pub(super) fn actions(s: &Scene) -> Vec<Action> {
        s.hits.iter().map(|h| h.action.clone()).collect()
    }

    pub(super) fn has_text(s: &Scene, want: &str) -> bool {
        s.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.contains(want)))
    }

    #[test]
    fn variable_refresh_on_the_desktop_too_is_a_switch_of_its_own() {
        let off = actions(&scene_of(model(Some(g8(None, Some(false))))));
        assert!(off.contains(&Action::Toggle(SettingKey::Vrr)) && !off.contains(&Action::Toggle(SettingKey::VrrAlways)), "off: only the switch");
        let on = actions(&scene_of(model(Some(g8(None, Some(true))))));
        assert!(on.contains(&Action::Toggle(SettingKey::VrrAlways)), "on, for fullscreen windows: «and on the desktop» below it");
    }

    #[test]
    fn every_setting_of_the_page_is_a_click() {
        let s = scene_of(model(Some(g8(None, Some(false)))));
        let a = actions(&s);
        for want in [
            Action::from(MonitorAction::Menu(MonitorMenu::Size)),
            MonitorAction::Menu(MonitorMenu::Refresh).into(),
            MonitorAction::Scale(0).into(),
            MonitorAction::Scale(4).into(),
            MonitorAction::Night(true).into(),
            Action::Toggle(SettingKey::Vrr),
        ] {
            assert!(a.contains(&want), "{want:?}");
        }
        assert!(a.iter().any(|a| matches!(a, Action::Slide(SliderKey::Brightness, _))), "brightness, as the control centre's");
        assert!(!a.contains(&MonitorAction::Keep.into()), "no trial, no buttons");
        assert!(!a.iter().any(|a| matches!(a, Action::Settings(SettingsAction::Monitors(MonitorAction::Monitor(_))))), "one monitor: nothing to pick");
        assert!(plate(&s, "set-mon-group").is_some() && plate(&s, "set-mon-screens").is_some() && plate(&s, "set-mon-light-group").is_some());
        assert!(has_text(&s, "Сейчас выглядит как 2560 × 1440"));
    }

    #[test]
    fn the_groups_go_as_the_mockup_has_them() {
        let s = scene_of(model(Some(g8(None, Some(true)))));
        let order = ["set-mon-screens", "set-mon-scales", "set-mon-group", "set-mon-light-group"].map(|id| plate(&s, id).unwrap());
        assert!(order.windows(2).all(|w| w[0].y + w[0].h < w[1].y), "screens, sizes, modes, light: top to bottom");
    }

    #[test]
    fn night_mode_says_what_it_turns_to_and_brightness_how_it_dims() {
        let mut v = model(Some(g8(None, None)));
        v.night = true;
        v.brightness_ddc = false;
        let s = scene_of(v);
        assert!(actions(&s).contains(&MonitorAction::Night(false).into()), "on: a click turns it off");
        assert!(has_text(&s, "Navision приглушает картинку сама"));
        let mut unknown = model(Some(g8(None, None)));
        unknown.brightness = None;
        assert!(!actions(&scene_of(unknown)).iter().any(|a| matches!(a, Action::Slide(SliderKey::Brightness, _))), "not known yet: nothing to drag");
    }

    #[test]
    fn a_session_without_monitors_to_change_still_has_brightness_and_night() {
        let s = scene_of(model(None));
        assert!(has_text(&s, "не управляет мониторами"));
        let a = actions(&s);
        assert!(a.contains(&MonitorAction::Night(true).into()) && a.iter().any(|a| matches!(a, Action::Slide(SliderKey::Brightness, _))));
    }

    #[test]
    fn without_variable_refresh_the_page_says_so() {
        let s = scene_of(model(Some(g8(None, None))));
        assert!(!actions(&s).contains(&Action::Toggle(SettingKey::Vrr)), "no variable refresh: no switch");
        assert!(has_text(&s, "FreeSync) у этого монитора нет"));
        assert!(has_text(&s, "на пробу: 15 секунд"));
    }
}
