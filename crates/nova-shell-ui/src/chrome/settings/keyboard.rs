// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Клавиатура, as the page of the kit has it: the languages,
//! the layout now and the keys that switch it; the smart switcher; Apple
//! keyboards; key repeat with a field to try it; the pages under it —
//! Сочетания and «Залипание и повторы».

use super::*;
use nova_settings::{Field, KeySlider};

/// Two switches of a group: what each sets, its title, subtitle and state.
type Switches<'a> = [(SettingKey, &'a str, &'a str, bool); 2];

/// Клавиатура in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Клавиатура"
    }
    fn words(&self) -> &'static str {
        "язык раскладка автоисправление keyboard layout language"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Клавиатура", "Языки, переключение, автоисправление и клавиатуры Apple")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Keyboard, a.mint)
    }
    fn items(&self) -> &'static [&'static str] {
        &[
            "Языки",
            "Раскладка сейчас",
            "Переключение раскладки",
            "Скорость повтора",
            "Задержка до повтора",
            "Проверить",
            "Сочетания клавиш",
            "Залипание, медленные клавиши и повторы",
        ]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        KeyboardView { auto_layout: true, double_shift: true, repeat_rate: 25, repeat_delay: 200, ..Default::default() }.into()
    }
}

/// What Клавиатура shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyboardView<'a> {
    /// (name, badge) per layout, in switching order.
    pub layouts: &'a [(String, String)],
    pub active_layout: usize,
    /// The ways to switch layouts, and the chosen one.
    pub switches: &'a [&'a str],
    pub switch: usize,
    /// Every language offered, and whether it is enabled.
    pub langs: &'a [(&'a str, bool)],
    pub mac_layout: bool,
    pub iso_swap: bool,
    /// The layout switcher: words fixed as typed, double Shift.
    pub auto_layout: bool,
    pub double_shift: bool,
    /// Key repeat: a second, and the delay in ms.
    pub repeat_rate: u32,
    pub repeat_delay: u32,
    /// «Проверить».
    pub try_field: Option<&'a Field>,
}

/// «Проверить»'s field when the model has none.
static NO_FIELD: std::sync::LazyLock<Field> = std::sync::LazyLock::new(Field::default);

/// The field of «Проверить»: its width at most, and what it asks for.
const TRY_W: f32 = 260.0;
const TRY_HINT: &str = "Зажмите здесь любую клавишу";

impl PageAction for KeyboardAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            KeyboardAction::Layout(_) | KeyboardAction::Switch(_) => drawn(Role::Radio, "Вариант"),
            KeyboardAction::Lang(_) => drawn(Role::Switch, "Переключатель"),
            KeyboardAction::TryFocus => drawn(Role::TextField, "Проверить"),
        }
    }
}

impl<'a> From<KeyboardView<'a>> for SettingsView<'a> {
    fn from(v: KeyboardView<'a>) -> Self {
        SettingsView::new(section::KEYBOARD, v)
    }
}

impl Body for KeyboardView<'_> {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

fn section(c: &mut Ctx, v: &KeyboardView, area: RectF, m: &mut dyn Measure) {
    let (mx, mw) = (area.x, area.w);
    let mut g = Group::new(c, "set-langs-group", mx, area.y, mw);
    let toggle = |i| KeyboardAction::Lang(i).into();
    let langs = Row::new("set-langs", "Языки", "Нажмите, чтобы включить или выключить язык", Trail::Segments { items: v.langs.to_vec(), tint: Tint::Clear, checks: true, action: &toggle });
    g.row(c, langs.icon(Icon::Globe, c.input.theme.accent.sky), m);
    let names: Vec<&str> = v.layouts.iter().map(|(n, b)| if n.is_empty() { b.as_str() } else { n.as_str() }).collect();
    let layout = |i| KeyboardAction::Layout(i).into();
    let now = Row::new("set-layout", "Раскладка сейчас", "Также переключается кликом по индикатору в верхней панели", Trail::Segments { items: one_of(&names, v.active_layout), tint: Tint::Clear, checks: false, action: &layout });
    g.row(c, now.icon(Icon::Keyboard, c.input.theme.accent.mint), m);
    let switch = |i| KeyboardAction::Switch(i).into();
    let keys = Row::new("set-switch", "Переключение раскладки", "Сочетание клавиш для смены языка", Trail::Segments { items: one_of(v.switches, v.switch), tint: Tint::Clear, checks: false, action: &switch });
    g.row(c, keys.icon(Icon::Focus, c.violet()), m);
    let mut y = g.end(c);
    let groups: [(&str, &str, Switches); 2] = [
        ("Умное переключение", "set-autolayout", [
            (SettingKey::AutoLayout, "Исправлять раскладку", "ghbdtn → привет после пробела", v.auto_layout),
            (SettingKey::DoubleShift, "Двойной левый Shift", "Сменить язык слова или отменить исправление", v.double_shift),
        ]),
        ("Клавиатура Apple", "set-apple", [
            (SettingKey::MacLayout, "Как в macOS", "⌘C, ⌘V, ⌘Tab, раскладка Mac", v.mac_layout),
            (SettingKey::IsoSwap, "Поменять § и `", "Для клавиатур Apple ISO", v.iso_swap),
        ]),
    ];
    for (head, id, rows) in groups {
        y = c.group_title(mx, y + row::GROUP_GAP, head);
        let mut g = Group::new(c, format!("{id}-group"), mx, y, mw);
        for (k, (key, title, sub, on)) in rows.into_iter().enumerate() {
            g.row(c, Row::new(&format!("{id}-{k}"), title, sub, Trail::Switch(on, Action::Toggle(key))), m);
        }
        y = g.end(c);
    }
    y = c.group_title(mx, y + row::GROUP_GAP, "Повтор клавиш");
    let mut g = Group::new(c, "set-repeat-group", mx, y, mw);
    key_slider::row(c, &mut g, ("set-repeat-rate", "Скорость повтора", "Как быстро повторяется зажатая клавиша"), KeySlider::RepeatRate, v.repeat_rate, m);
    let sub = "Сколько держать клавишу до первого повтора";
    key_slider::row(c, &mut g, ("set-repeat-delay", "Задержка до повтора", sub), KeySlider::RepeatDelay, v.repeat_delay, m);
    let h = field::geo::H;
    let fw = TRY_W.min(g.width() * 0.5);
    let placed = g.row(c, Row::new("set-repeat-try", "Проверить", "", Trail::Space(fw, h)), m);
    let field = v.try_field.unwrap_or(&NO_FIELD);
    let shown = FieldView { placeholder: TRY_HINT, ..FieldView::of(field) };
    c.field("set-repeat-field", placed.control, &shown, 1, &|_| KeyboardAction::TryFocus.into(), m);
    y = g.end(c);
    let mut g = Group::new(c, "set-keys-links", mx, y + row::GROUP_GAP, mw);
    let open = |to: usize| Trail::Link(SettingsAction::Section(to).into());
    let shortcuts = Row::new("set-shortcuts", "Сочетания клавиш", "Окна, рабочие столы и панели", open(section::SHORTCUTS));
    g.row(c, shortcuts.icon(Icon::Keyboard, c.input.theme.accent.peach), m);
    let sub = "Как считать нажатия: по одной клавише, с задержкой, без случайных двойных";
    let access = Row::new("set-key-access", "Залипание, медленные клавиши и повторы", sub, open(section::KEY_ACCESS));
    g.row(c, access.icon(Icon::Keyboard, c.input.theme.accent.sky), m);
    g.end(c);
}

impl Body for KeyboardModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let switches: Vec<&str> = self.switches.iter().map(String::as_str).collect();
        let langs: Vec<(&str, bool)> = self.langs.iter().map(|(name, on)| (name.as_str(), *on)).collect();
        let v = KeyboardView {
            layouts: &self.layouts,
            active_layout: self.active_layout,
            switches: &switches,
            switch: self.switch,
            langs: &langs,
            mac_layout: self.mac_layout,
            iso_swap: self.iso_swap,
            auto_layout: self.auto_layout,
            double_shift: self.double_shift,
            repeat_rate: self.repeat_rate,
            repeat_delay: self.repeat_delay,
            try_field: Some(&self.try_field),
        };
        v.draw(c, area, m)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn repeat_and_the_pages_under_it_are_on_the_page() {
        let t = theme();
        let s = scene_on(&t, (1920.0, 1600.0), view(section::KEYBOARD));
        for k in [KeySlider::RepeatRate, KeySlider::RepeatDelay] {
            assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::Key(x), _) if x == k)), "{k:?}");
        }
        for to in [section::SHORTCUTS, section::KEY_ACCESS] {
            assert!(s.hits.iter().any(|h| h.action == Action::Settings(SettingsAction::Section(to))), "{to}");
        }
        assert!(s.hits.iter().any(|h| h.action == KeyboardAction::TryFocus.into()), "«Проверить» takes a click");
        let words = texts(&s);
        for w in ["Как быстро повторяется зажатая клавиша · 25 в секунду", "Сколько держать клавишу до первого повтора · 0,2 с", "Зажмите здесь любую клавишу", "Медленно", "Коротко"] {
            assert!(words.contains(&w), "{w}: {words:?}");
        }
        // Nothing of before is gone.
        for key in [SettingKey::AutoLayout, SettingKey::DoubleShift, SettingKey::MacLayout, SettingKey::IsoSwap] {
            assert!(s.hits.iter().any(|h| h.action == Action::Toggle(key)), "{key:?}");
        }
    }
}
