// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Мышь и трекпад, as macOS has it: the pointer's speed and
//! acceleration, the scrolling's speed and direction, the trackpad's clicks.

use super::*;
use nova_paint::{slider, Slider};

/// Мышь и трекпад in the registry.
pub struct Page;

/// The width of a speed slider.
const SLIDER_W: f32 = 240.0;

/// What the search finds on the page: every row's title.
const ITEMS: &[&str] = &[
    "Скорость указателя",
    "Ускорение указателя",
    "Скорость прокрутки",
    "Естественная прокрутка",
    "Касание как нажатие",
    "Правый клик двумя пальцами",
    "Трекпад молчит при наборе",
];

impl Section for Page {
    fn name(&self) -> &'static str {
        "Мышь и трекпад"
    }
    fn words(&self) -> &'static str {
        "мышь трекпад прокрутка указатель скорость касание клик mouse trackpad scroll tap"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Мышь и трекпад", "Указатель, прокрутка и нажатия")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Mouse, a.sky)
    }
    fn items(&self) -> &'static [&'static str] {
        ITEMS
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        MouseModel { natural_scroll: true, ..Default::default() }.into()
    }
}

impl From<MouseModel> for SettingsView<'_> {
    fn from(v: MouseModel) -> Self {
        SettingsView::new(section::MOUSE, v)
    }
}

/// A row of a speed: its title and a slider at `value` (0 to 1).
fn speed(c: &mut Ctx, g: &mut Group, id: &str, title: &str, value: f32, key: SliderKey, m: &mut dyn Measure) {
    let sw = SLIDER_W.min(g.width() * 0.45);
    let placed = g.row(c, Row::new(id, title, "", Trail::Space(sw, slider::HEIGHT)), m);
    let track = RectF::new(placed.control.x, placed.control.y, placed.control.w, slider::HEIGHT);
    let s = Slider { value: value.clamp(0.0, 1.0), accent: c.accent(), tip: None, disabled: false };
    let ground = c.ground(false);
    c.prims.extend(s.prims(&format!("{id}-slider"), track, &ground, c.pal().track, c.input.theme.chrome.knob, m));
    let hit = RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0);
    c.hits.push(Hit { rect: hit, action: Action::Slide(key, track) });
}

impl Body for MouseModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w) = (area.x, area.w);
        let switch = |on, key| Trail::Switch(on, Action::Toggle(key));
        let mut g = Group::new(c, "set-pointer-group", x, area.y, w);
        speed(c, &mut g, "set-pointer-speed", ITEMS[0], self.pointer_speed, SliderKey::PointerSpeed, m);
        g.row(c, Row::new("set-pointer-accel", ITEMS[1], "Быстрое движение уводит указатель дальше", switch(self.acceleration, SettingKey::PointerAcceleration)), m);
        let end = g.end(c);
        let mut y = c.group_title(x, end + row::GROUP_GAP, "Прокрутка");
        let mut g = Group::new(c, "set-scroll-group", x, y, w);
        speed(c, &mut g, "set-scroll-speed", ITEMS[2], self.scroll_speed, SliderKey::ScrollSpeed, m);
        g.row(c, Row::new("set-scroll", ITEMS[3], "Как в macOS: содержимое движется за пальцами", switch(self.natural_scroll, SettingKey::NaturalScroll)), m);
        let end = g.end(c);
        y = c.group_title(x, end + row::GROUP_GAP, "Трекпад");
        let mut g = Group::new(c, "set-pad-group", x, y, w);
        g.row(c, Row::new("set-pad-tap", ITEMS[4], "Лёгкое касание нажимает, без щелчка", switch(self.tap_to_click, SettingKey::TapToClick)), m);
        g.row(c, Row::new("set-pad-two", ITEMS[5], "Двумя пальцами — правый, тремя — средний", switch(self.two_finger_click, SettingKey::TwoFingerClick)), m);
        g.row(c, Row::new("set-pad-dwt", ITEMS[6], "Пока печатаете, касания трекпада не считаются", switch(self.typing_rests_trackpad, SettingKey::TypingRestsTrackpad)), m);
        g.end(c);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn every_setting_has_its_control() {
        let t = theme();
        let s = scene(&t, view(section::MOUSE));
        for key in [SettingKey::NaturalScroll, SettingKey::PointerAcceleration, SettingKey::TapToClick, SettingKey::TwoFingerClick, SettingKey::TypingRestsTrackpad] {
            assert!(s.hits.iter().any(|h| h.action == Action::Toggle(key)), "{key:?}");
        }
        for key in [SliderKey::PointerSpeed, SliderKey::ScrollSpeed] {
            assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(k, _) if k == key)), "{key:?}");
        }
        assert!(texts(&s).contains(&"Естественная прокрутка"));
    }

    #[test]
    fn the_page_fits_a_small_window() {
        let t = theme();
        let s = scene_on(&t, (1280.0, 720.0), view(section::MOUSE));
        let win = plate(&s, "settings").unwrap();
        let last = plate(&s, "set-pad-group").unwrap();
        assert!(last.y + last.h <= win.y + win.h, "{} > {}", last.y + last.h, win.y + win.h);
    }
}
