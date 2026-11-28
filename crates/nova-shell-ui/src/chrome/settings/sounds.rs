// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Звук: «Выход и вход» on top ([`io`]: the volume, where sound
//! goes and what records, «Громкость программ» as a page under this one);
//! «Звуки интерфейса» — on or off, how loud, which set; then two tabs: the
//! events, one row each, in groups ([`events`]), and the library of the
//! user's sound files ([`super::sound_library`]).

mod events;
mod io;

use super::*;
use nova_paint::{slider, Slider};
use nova_settings::{IoMenu, LibraryMenu, SoundMenu, SoundsAction, SoundsModel};

/// Звук in the registry.
pub struct Page;

/// The width of a slider of the page.
pub(super) const SLIDER_W: f32 = 240.0;

/// What the search finds on the page: every control's title.
const ITEMS: &[&str] = &[
    "Звуки интерфейса",
    "Громкость звуков",
    "Щелчки при наведении",
    "Набор звуков",
    "Печать в терминале",
    "Звук печати системы",
    "Громкость",
    "Выход",
    "Вход",
    "Громкость программ",
];
/// The sets, in the order of [`SoundsModel::theme`].
const THEMES: [&str; 3] = ["Мягкий", "Лёгкий", "Стекло"];
const THEME_SUBS: [&str; 3] = ["Короткие мягкие щелчки без звона", "Лёгкий стук без звона", "Стеклянные щелчки и перезвоны"];

impl Section for Page {
    fn name(&self) -> &'static str {
        "Звук"
    }
    fn words(&self) -> &'static str {
        "звук звуки щелчок клик громкость наведение печать набор выход вход микрофон динамики колонки наушники программы \
         sound sounds click volume typing keys output input microphone speakers"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Звук", "Выход, вход и звуки интерфейса")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Volume, a.rose)
    }
    fn items(&self) -> &'static [&'static str] {
        ITEMS
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        tests::sample().into()
    }
}

impl From<SoundsModel> for SettingsView<'_> {
    fn from(v: SoundsModel) -> Self {
        SettingsView::new(section::SOUNDS, v)
    }
}

impl PageAction for SoundsAction {
    fn access(&self, backdrop: bool) -> Option<AccessRow> {
        match self {
            SoundsAction::Play(_) => fixed(Role::Button, "Прослушать"),
            SoundsAction::Theme(_) => drawn(Role::Radio, "Набор звуков"),
            SoundsAction::Menu(_, SoundMenu::Sound) => drawn(Role::Button, "Звук события"),
            SoundsAction::Menu(_, SoundMenu::Set) => drawn(Role::Button, "Набор звука события"),
            SoundsAction::Assign(..) => drawn(Role::MenuItem, "Звук"),
            SoundsAction::AssignSet(..) => drawn(Role::MenuItem, "Набор"),
            SoundsAction::CloseMenu if backdrop => None,
            SoundsAction::CloseMenu => drawn(Role::Button, "Закрыть"),
            SoundsAction::ResetAll => fixed(Role::Button, "Вернуть звуки по умолчанию"),
            SoundsAction::Tab(_) => drawn(Role::Tab, "Вкладка"),
            SoundsAction::LibPlay(_) => drawn(Role::ListItem, "Прослушать"),
            SoundsAction::LibStar(_) => fixed(Role::Toggle, "В избранное"),
            SoundsAction::LibGive(_) => fixed(Role::Button, "Назначить"),
            SoundsAction::LibFilter(_) => drawn(Role::Radio, "Показать"),
            SoundsAction::LibMenu(LibraryMenu::Event) => drawn(Role::Button, "Подбираю звук для"),
            SoundsAction::LibMenu(LibraryMenu::Kind) => drawn(Role::Button, "Раздел"),
            SoundsAction::LibPick(..) => drawn(Role::MenuItem, "Пункт"),
            SoundsAction::LibLen(_) => drawn(Role::Radio, "Длина"),
            SoundsAction::LibFade => fixed(Role::Switch, "Затухание в конце"),
            SoundsAction::LibFolder => fixed(Role::Button, "Открыть папку библиотеки"),
            SoundsAction::IoMenu(IoMenu::Output) => drawn(Role::Button, "Выход"),
            SoundsAction::IoMenu(IoMenu::Input) => drawn(Role::Button, "Вход"),
            SoundsAction::Output(_) => drawn(Role::MenuItem, "Выход"),
            SoundsAction::Input(_) => drawn(Role::MenuItem, "Вход"),
            SoundsAction::Programs(true) => fixed(Role::Link, "Громкость программ"),
            SoundsAction::Programs(false) => fixed(Role::Button, "Назад: Звук"),
            SoundsAction::StreamsFull => fixed(Role::Button, "Вернуть всем программам 100 %"),
        }
    }
}

/// The page's two tabs.
const TABS: [&str; 2] = ["События", "Библиотека"];
/// Inside a tab, at its sides.
const TAB_PAD: f32 = 28.0;

impl Body for SoundsModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        if self.programs {
            return io::programs(self, c, area, m);
        }
        let (x, w) = (area.x, area.w);
        let mut io_menu = io::Menus::default();
        let y = io::group(self, c, x, area.y, w, &mut io_menu, m);
        let y = interface(self, c, x, y + row::GROUP_GAP, w, m);
        // The tabs as wide as their words, as the kit's segmented control.
        let tab = self.tab.min(TABS.len() - 1);
        let tw = TABS.iter().map(|t| m.text_width(t, &c.ts(13.0, 600, c.text_color())) + TAB_PAD).sum::<f32>().min(w);
        let tabs = RectF::new(x, y + row::GROUP_GAP, tw, Size::M.height());
        c.segmented("set-sounds-tabs", tabs, &TABS, tab, Tint::Clear, |i| SoundsAction::Tab(i).into(), m);
        let below = RectF::new(x, tabs.y + tabs.h + row::GROUP_GAP, w, area.h);
        if tab == 1 {
            super::sound_library::draw(&self.library, c, below, m);
        } else if !self.sounds.is_empty() {
            events::draw(self, c, below, m);
        }
        // Over the rest of the page.
        io::menu(self, c, &io_menu, m);
    }
}

/// «Звуки интерфейса»: on or off, how loud over the system, which set;
/// returns its bottom.
fn interface(v: &SoundsModel, c: &mut Ctx, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, ITEMS[0]);
    let mut g = Group::new(c, "set-sounds-group", x, y, w);
    g.row(c, Row::new("set-sounds-on", ITEMS[0], "Лёгкие щелчки в Доке и панели, звуки окон", Trail::Switch(v.on, Action::Toggle(SettingKey::Sounds))), m);
    let sw = SLIDER_W.min(g.width() * 0.45);
    let placed = g.row(c, Row::new("set-sounds-volume", ITEMS[1], "Поверх общей громкости системы", Trail::Space(sw, slider::HEIGHT)), m);
    let track = RectF::new(placed.control.x, placed.control.y, placed.control.w, slider::HEIGHT);
    slide(c, "set-sounds-volume-slider", track, (v.volume, !v.on), SliderKey::SoundsVolume, m);
    let theme = v.theme.min(THEMES.len() - 1);
    let set_theme = |i| SoundsAction::Theme(i).into();
    let segments = Trail::Segments { items: one_of(&THEMES, theme), tint: Tint::Clear, checks: false, action: &set_theme };
    g.row(c, Row::new("set-sounds-theme", ITEMS[3], THEME_SUBS[theme], segments), m);
    g.end(c)
}

/// A slider of the page on `track` at `value` (0 to 1), dim when
/// `disabled`; moving it moves `key`.
pub(super) fn slide(c: &mut Ctx, id: &str, track: RectF, (value, disabled): (f32, bool), key: SliderKey, m: &mut dyn Measure) {
    let s = Slider { value: value.clamp(0.0, 1.0), accent: c.accent(), tip: None, disabled };
    let ground = c.ground(false);
    c.prims.extend(s.prims(id, track, &ground, c.pal().track, c.input.theme.chrome.knob, m));
    let hit = RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0);
    c.hits.push(Hit { rect: hit, action: Action::Slide(key, track) });
}

/// A round glass button with a play triangle.
pub(super) fn play(c: &mut Ctx, id: &str, r: RectF, action: Action) {
    let hovered = c.hovered(r, &action);
    c.glass_round(id.to_string(), r, false, hovered, nova_paint::Press::default());
    let g = (r.w * 0.46).round();
    // A triangle looks centred a little to the right of the middle.
    c.icon(RectF::new(r.x + (r.w - g) / 2.0 + 1.0, r.y + (r.h - g) / 2.0, g, g), Icon::Play, c.text_color());
    c.hits.push(Hit { rect: r, action });
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;
    use nova_settings::{EventGroup, SoundRow};
    use nova_system::{AudioInput, AudioOutput, Part, PlayStream, Sound};

    /// The system's sound: two outputs, two inputs, three programs.
    pub(in crate::chrome::settings) fn system() -> Part<Sound> {
        let out = |id, name: &str, current| AudioOutput { id, name: name.into(), current, ..Default::default() };
        let inp = |id, name: &str, current| AudioInput { id, name: name.into(), current, ..Default::default() };
        let stream = |id, name: &str, volume, ducked| PlayStream { id, name: name.into(), volume, ducked, ..Default::default() };
        Part::Ready(Sound {
            volume: 80,
            output: "ALC1220 Analog".into(),
            outputs: vec![out(40, "ALC1220 Analog", true), out(41, "U28E590 HDMI", false)],
            inputs: vec![inp(50, "HyperX QuadCast", true), inp(51, "AirPods Pro", false)],
            streams: vec![stream(60, "Pear Desktop", 80, false), stream(61, "Google Chrome", 100, false), stream(62, "Telegram", 30, true)],
            ..Default::default()
        })
    }

    /// The page as the compositor makes it: the fifteen events in their groups.
    pub(in crate::chrome::settings) fn sample() -> SoundsModel {
        use EventGroup::*;
        let events: [(&str, EventGroup, Option<SettingKey>); 15] = [
            ("Наведение", Pointer, Some(SettingKey::SoundsHover)),
            ("Нажатие", Pointer, None),
            ("Переключатель включён", Pointer, None),
            ("Переключатель выключен", Pointer, None),
            ("Смена рабочего стола", Windows, None),
            ("Окно открылось", Windows, None),
            ("Окно закрылось", Windows, None),
            ("Панель или меню", Panels, None),
            ("Командная строка", Panels, None),
            ("Снимок экрана", Panels, None),
            ("Уведомление", Panels, None),
            ("Нельзя", Pointer, None),
            ("Клавиша", Terminal, Some(SettingKey::SoundsTyping)),
            ("Печать системы", Terminal, Some(SettingKey::SoundsTypingOut)),
            ("Прокрутка", Pointer, None),
        ];
        let mut choices = vec!["Без звука".to_string(), "★ ascent-braam-magma".to_string()];
        choices.extend(events.iter().map(|e| e.0.to_string()));
        let sounds = events
            .iter()
            .enumerate()
            .map(|(i, &(name, group, lead))| {
                let (heard, file) = match i {
                    6 => (1, true),
                    14 => (0, false),
                    i => (i + 2, false),
                };
                SoundRow { name: name.into(), about: "Когда звучит".into(), heard, set: usize::from(i == 0), file, group, changed: i == 0 || i == 6, lead }
            })
            .collect();
        let sets = ["Общий набор", "Мягкий", "Лёгкий", "Стекло"].map(String::from).to_vec();
        let order = vec![0, 1, 2, 3, 14, 11, 5, 6, 4, 7, 8, 9, 10, 12, 13];
        SoundsModel { sounds, choices, sets, reassigned: true, system: system(), order, ..Default::default() }
    }

    pub(in crate::chrome::settings) fn app(v: &SettingsView<'static>, size: (f32, f32), offset: f32) -> Scene {
        app_hovered(v, size, offset, None)
    }

    /// As [`app`], the pointer on `hover` (a hit of the scene before).
    pub(in crate::chrome::settings) fn app_hovered(v: &SettingsView<'static>, size: (f32, f32), offset: f32, hover: Option<&Hit>) -> Scene {
        let t = theme();
        let mut inp = input(&t, &[]);
        inp.settings = Some(v);
        inp.hover = hover;
        let scrolls = Scrolls { page: ScrollAsk { offset, over: 0.0 }, ..Default::default() };
        crate::build_settings(&inp, size, size.0, scrolls, &mut Mono)
    }

    pub(in crate::chrome::settings) fn has(s: &Scene, a: impl Into<Action>) -> bool {
        let a = a.into();
        s.hits.iter().any(|h| h.action == a)
    }

    #[test]
    fn every_setting_has_its_control() {
        let s = app(&view(section::SOUNDS), (1331.0, 2600.0), 0.0);
        for key in [SettingKey::Sounds, SettingKey::SoundsHover, SettingKey::SoundsTyping, SettingKey::SoundsTypingOut] {
            assert!(has(&s, Action::Toggle(key)), "{key:?}");
        }
        assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::SoundsVolume, _))));
        assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::Volume, _))), "the system's volume");
        assert!(has(&s, SoundsAction::Theme(2)), "«Стекло» can be chosen");
        assert!(has(&s, SoundsAction::IoMenu(IoMenu::Output)) && has(&s, SoundsAction::IoMenu(IoMenu::Input)));
        assert!(has(&s, SoundsAction::Programs(true)));
        assert!(has(&s, SoundsAction::Tab(1)));
        for title in ["Выход и вход", "Звуки интерфейса", "ALC1220 Analog", "HyperX QuadCast", "3 программы", "Мягкий"] {
            assert!(texts(&s).contains(&title), "{title}");
        }
    }

    #[test]
    fn the_tabs_are_as_wide_as_their_words() {
        let s = app(&sample().into(), (1331.0, 922.0), 0.0);
        let tabs = plate(&s, "set-sounds-tabs-track").expect("the tabs");
        assert!(tabs.w < 300.0, "{tabs:?}");
    }

    #[test]
    fn the_library_tab_shows_in_place_of_the_events() {
        let mut v = sample();
        v.tab = 1;
        let s = app(&v.into(), (1331.0, 922.0), 0.0);
        assert!(!has(&s, SoundsAction::Play(0)));
        assert!(has(&s, SoundsAction::LibFolder));
        assert!(has(&s, SoundsAction::IoMenu(IoMenu::Output)), "«Выход и вход» stays over both tabs");
    }
}
