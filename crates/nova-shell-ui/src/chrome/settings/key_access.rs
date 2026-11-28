// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Клавиатура → «Залипание и повторы», as macOS «Универсальный
//! доступ → Клавиатура»: how key presses count — sticky keys, slow keys
//! and bounce keys (`nova-comp`'s `keyboard::access`).

use super::*;
use nova_settings::{KeyAccessModel, KeySlider};

/// «Залипание и повторы» in the registry.
pub struct Page;

/// What the search finds on the page: every row's title.
const ITEMS: &[&str] = &[
    "Залипание клавиш",
    "Пять нажатий Shift",
    "Двойное нажатие закрепляет",
    "Показывать нажатые клавиши на экране",
    "Звук при нажатии модификатора",
    "Медленные клавиши",
    "Задержка срабатывания",
    "Звук нажатия и срабатывания",
    "Не считать быстрые повторные нажатия",
    "Сколько ждать между нажатиями",
];

impl Section for Page {
    fn name(&self) -> &'static str {
        "Залипание и повторы"
    }
    fn words(&self) -> &'static str {
        "залипание залипающие медленные клавиши дребезг повторы универсальный доступ sticky slow bounce keys accessibility"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Залипание и повторы", "Как считать нажатия клавиш")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Keyboard, a.sky)
    }
    fn parent(&self) -> Option<SectionId> {
        Some(SectionId::Keyboard)
    }
    fn items(&self) -> &'static [&'static str] {
        ITEMS
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        KeyAccessModel { sticky: true, ..Default::default() }.into()
    }
}

impl From<KeyAccessModel> for SettingsView<'_> {
    fn from(v: KeyAccessModel) -> Self {
        SettingsView::new(section::KEY_ACCESS, v)
    }
}

/// A group of switches: (what it sets, title, subtitle, on).
type Switches<'a> = &'a [(SettingKey, &'a str, &'a str, bool)];

fn switches(c: &mut Ctx, g: &mut Group, id: &str, rows: Switches, m: &mut dyn Measure) {
    for (k, (key, title, sub, on)) in rows.iter().enumerate() {
        g.row(c, Row::new(&format!("{id}-{k}"), title, sub, Trail::Switch(*on, Action::Toggle(*key))), m);
    }
}

impl Body for KeyAccessModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w) = (area.x, area.w);
        let y = c.group_title(x, area.y, "Залипание клавиш");
        let mut g = Group::new(c, "set-sticky-group", x, y, w);
        switches(c, &mut g, "set-sticky", &[
            (SettingKey::StickyKeys, ITEMS[0], "⌘, ⌥, ⌃ и ⇧ можно нажимать по очереди, а не держать: ⌘ потом C — это ⌘C", self.sticky),
            (SettingKey::StickyShift5, ITEMS[1], "Включают и выключают залипание с клавиатуры", self.sticky_shift5),
            (SettingKey::StickyLock, ITEMS[2], "Модификатор держится, пока не нажать его в третий раз", self.sticky_lock),
            (SettingKey::StickyShow, ITEMS[3], "Значок модификатора в углу, пока он «залип»", self.sticky_show),
            (SettingKey::StickySound, ITEMS[4], "", self.sticky_sound),
        ], m);
        let end = g.end(c);
        let y = c.group_title(x, end + row::GROUP_GAP, "Медленные клавиши");
        let mut g = Group::new(c, "set-slow-group", x, y, w);
        let sub = "Клавиша срабатывает, только если её подержать: случайные касания не считаются";
        switches(c, &mut g, "set-slow", &[(SettingKey::SlowKeys, ITEMS[5], sub, self.slow)], m);
        key_slider::row(c, &mut g, ("set-slow-delay", ITEMS[6], ""), KeySlider::SlowDelay, self.slow_delay, m);
        let sub = "Щелчок, когда клавиша нажата, и второй, когда она принята";
        switches(c, &mut g, "set-slow-sound", &[(SettingKey::SlowSound, ITEMS[7], sub, self.slow_sound)], m);
        let end = g.end(c);
        let y = c.group_title(x, end + row::GROUP_GAP, "Случайные повторы");
        let mut g = Group::new(c, "set-bounce-group", x, y, w);
        let sub = "Второе нажатие той же клавиши сразу после первого не считается: помогает при дребезге клавиш и дрожании рук";
        switches(c, &mut g, "set-bounce", &[(SettingKey::BounceKeys, ITEMS[8], sub, self.bounce)], m);
        key_slider::row(c, &mut g, ("set-bounce-interval", ITEMS[9], ""), KeySlider::BounceInterval, self.bounce_interval, m);
        let end = g.end(c);
        let note = "Как в macOS: «Универсальный доступ → Клавиатура». Действует везде: в окнах, играх и на экране блокировки.";
        c.footnotes(x, end, w, area.y + area.h, &[note], m);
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
        let s = scene(&t, view(section::KEY_ACCESS));
        for key in [SettingKey::StickyKeys, SettingKey::StickyShift5, SettingKey::StickyLock, SettingKey::StickyShow, SettingKey::StickySound, SettingKey::SlowKeys, SettingKey::SlowSound, SettingKey::BounceKeys] {
            assert!(s.hits.iter().any(|h| h.action == Action::Toggle(key)), "{key:?}");
        }
        for k in [KeySlider::SlowDelay, KeySlider::BounceInterval] {
            assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::Key(x), _) if x == k)), "{k:?}");
        }
        assert!(texts(&s).contains(&"0,3 с"), "the value in words: {:?}", texts(&s));
    }

    #[test]
    fn on_a_tall_screen_the_whole_page_is_in_sight() {
        let t = theme();
        let s = scene_on(&t, (1920.0, 1440.0), view(section::KEY_ACCESS));
        let win = plate(&s, "settings").unwrap();
        let last = plate(&s, "set-bounce-group").unwrap();
        assert!(last.y + last.h <= win.y + win.h, "{} > {}", last.y + last.h, win.y + win.h);
        assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::Key(KeySlider::BounceInterval), _))));
    }
}
