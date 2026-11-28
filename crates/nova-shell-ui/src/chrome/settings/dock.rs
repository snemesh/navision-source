// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Стол и Док (macOS's «Рабочий стол и Dock»): the dock always
//! there, hidden until the pointer comes to the bottom edge, or off; the top
//! bar full, or drawn in to its clock and power button (the kit's «Док и
//! панель»); the dock's icons growing under the pointer and how much, as
//! macOS's «Увеличение» with its slider; the music capsule in the bar, or
//! none; then the windows — new ones tiled or not, how one desktop gives way
//! to the next — how each desktop tiles ([`tiles`]), and Claude's dialogs
//! shared between desktops.

mod tiles;

use super::*;
use nova_paint::{slider, Slider};

/// The dock's modes, in the order of [`DockModel::dock`].
pub const DOCK_MODES: [&str; 3] = ["Всегда", "Автоскрытие", "Выкл."];
/// The top bar's, in the order of [`DockModel::bar`].
pub const BAR_MODES: [&str; 2] = ["Полная", "Минимальная"];

/// What each mode does, under its card's title.
const DOCK_SUBS: [&str; 3] = ["Всегда внизу экрана", "Выезжает, когда курсор у нижнего края", "Приложения — из «Программ» и с клавиатуры"];
const BAR_SUBS: [&str; 2] = ["Сеть, раскладка, рабочие столы и часы", "Только часы и кнопка питания"];
const MUSIC_SUB: &str = "Обложка, трек и кнопки плеера в панели, пока играет музыка";
const MAGNIFY_SUB: &str = "Значки под курсором растут, Док раздвигается";

/// How desktops switch, in the order of [`DockModel::desk_look`]
/// (`nova_settings::DESK_LOOKS`), and what each does.
pub const DESK_LOOKS: [&str; 4] = ["Сдвиг", "Глубина", "Обзор", "Растворение"];
const DESK_SUBS: [&str; 4] = [
    "Столы уезжают вбок лентой",
    "Столы отступают вглубь и проходят мимо",
    "Столы сжимаются в карточки и вырастают снова",
    "Один стол тает, другой проявляется на месте",
];
/// The width of the magnification's slider, as Мышь и трекпад's.
const SLIDER_W: f32 = 240.0;

/// Стол и Док in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Стол и Док"
    }
    fn words(&self) -> &'static str {
        "dock док увеличение magnification значки верхняя панель top bar рабочий стол окна тайлинг плитки раскладка смена стола desktop tiling layout claude"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Стол и Док", "Док, верхняя панель, окна и столы, раскладка плиток")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Dock, a.rose)
    }
    fn items(&self) -> &'static [&'static str] {
        &[
            "Док", "Увеличение", "Размер увеличения", "Верхняя панель", "Управление музыкой", "Тайлинг для новых окон", "Смена стола", "Раскладка плиток",
            "Общие диалоги",
        ]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        sample().into()
    }
}

/// The page as [`Section::sample`] fills it: three desktops.
#[cfg(test)]
fn sample() -> DockModel {
    let desks = vec![nova_settings::DeskTile { layout: 2, masters: 1, ratio: 60, tiled: true }; 3];
    DockModel { music_bar: true, claude_shared_sessions: true, magnify: true, magnify_size: 0.375, layouts: tiles::tests::layouts(), desks, ..Default::default() }
}

impl PageAction for DockAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            DockAction::Dock(_) | DockAction::Bar(_) => drawn(Role::Radio, "Вариант"),
            DockAction::Menu(..) => drawn(Role::Button, "Меню"),
            DockAction::Layout(..) | DockAction::Masters(..) | DockAction::Ratio(..) => drawn(Role::MenuItem, "Вариант"),
            DockAction::CloseMenu => drawn(Role::Button, "Закрыть"),
        }
    }
}

impl From<DockModel> for SettingsView<'_> {
    fn from(v: DockModel) -> Self {
        SettingsView::new(section::DOCK, v)
    }
}

impl Body for DockModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

/// The section's content inside `area`: the dock's group, the top bar's,
/// the windows and desktops, how each desktop tiles, Claude.
fn section(c: &mut Ctx, v: &DockModel, area: RectF, m: &mut dyn Measure) {
    let (x, w, bottom) = (area.x, area.w, area.y + area.h);
    let (dock, bar) = (v.dock.min(DOCK_MODES.len() - 1), v.bar.min(BAR_MODES.len() - 1));
    let y = c.group_title(x, area.y, "Док");
    let mut g = Group::new(c, "set-dock-group", x, y, w);
    let set_dock = |i| DockAction::Dock(i).into();
    let set_bar = |i| DockAction::Bar(i).into();
    let segments = Trail::Segments { items: one_of(&DOCK_MODES, dock), tint: Tint::Clear, checks: false, action: &set_dock };
    g.row(c, Row::new("set-dock", "Док", DOCK_SUBS[dock], segments).icon(Icon::Dock, c.input.theme.accent.rose), m);
    g.row(c, Row::new("set-magnify", "Увеличение", MAGNIFY_SUB, Trail::Switch(v.magnify, Action::Toggle(SettingKey::DockMagnify))), m);
    magnify_size(c, &mut g, v, m);
    let y = g.end(c);
    let y = c.footnotes(x, y, w, bottom, &["Без дока окна занимают и его место у нижнего края. Приложения — из «Программ» и с клавиатуры."], m);
    let y = c.group_title(x, y + row::GROUP_GAP, "Верхняя панель");
    let mut g = Group::new(c, "set-bar-group", x, y, w);
    let segments = Trail::Segments { items: one_of(&BAR_MODES, bar), tint: Tint::Clear, checks: false, action: &set_bar };
    g.row(c, Row::new("set-bar", "Верхняя панель", BAR_SUBS[bar], segments).icon(Icon::TopBar, c.accent()), m);
    let music = Trail::Switch(v.music_bar, Action::Toggle(SettingKey::MusicBar));
    g.row(c, Row::new("set-music", "Управление музыкой", MUSIC_SUB, music).icon(Icon::Music, c.input.theme.accent.mint), m);
    let y = g.end(c);
    let y = c.group_title(x, y + row::GROUP_GAP, "Окна и столы");
    let mut g = Group::new(c, "set-autotile-group", x, y, w);
    let autotile = Trail::Switch(v.autotile, Action::Toggle(SettingKey::Autotile));
    g.row(c, Row::new("set-autotile", "Тайлинг для новых окон", "Новые окна сразу встают в плитки", autotile), m);
    let look = v.desk_look.min(DESK_LOOKS.len() - 1);
    let set_look = |i| AppearanceAction::DeskLook(i).into();
    let segments = Trail::Segments { items: one_of(&DESK_LOOKS, look), tint: Tint::Clear, checks: false, action: &set_look };
    g.row(c, Row::new("set-desk-look", "Смена стола", DESK_SUBS[look], segments), m);
    let y = g.end(c);
    let (y, menu) = if v.desks.is_empty() { (y, tiles::Menu::default()) } else { tiles::draw(v, c, x, y + row::GROUP_GAP, w, bottom, m) };
    let y = c.group_title(x, y + row::GROUP_GAP, "Claude");
    let mut g = Group::new(c, "set-claude-shared-group", x, y, w);
    let sub = "Один список диалогов Code на всех столах, при своём аккаунте на каждом";
    g.row(c, Row::new("set-claude-shared", "Общие диалоги", sub, Trail::Switch(v.claude_shared_sessions, Action::Toggle(SettingKey::ClaudeSharedSessions))), m);
    g.end(c);
    // The open menu, over everything else of the page.
    tiles::menu(v, c, &menu, m);
}

/// «Размер увеличения»: how much the icons grow, a slider from small to
/// large as macOS's; dimmed while «Увеличение» is off.
fn magnify_size(c: &mut Ctx, g: &mut Group, v: &DockModel, m: &mut dyn Measure) {
    let sw = SLIDER_W.min(g.width() * 0.45);
    let placed = g.row(c, Row::new("set-magnify-size", "Размер увеличения", "", Trail::Space(sw, slider::HEIGHT)), m);
    let track = RectF::new(placed.control.x, placed.control.y, placed.control.w, slider::HEIGHT);
    let s = Slider { value: v.magnify_size.clamp(0.0, 1.0), accent: c.accent(), tip: None, disabled: !v.magnify };
    let ground = c.ground(false);
    c.prims.extend(s.prims("set-magnify-size-slider", track, &ground, c.pal().track, c.input.theme.chrome.knob, m));
    if v.magnify {
        let hit = RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0);
        c.hits.push(Hit { rect: hit, action: Action::Slide(SliderKey::DockMagnify, track) });
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    fn scene(dock: usize, bar: usize) -> Scene {
        let t = theme();
        let v: SettingsView = DockModel { dock, bar, music_bar: true, ..Default::default() }.into();
        let mut inp = input(&t, &[]);
        inp.settings = Some(&v);
        build(&inp, &mut Mono)
    }

    fn choices(s: &Scene, of: fn(&Action) -> Option<usize>) -> Vec<usize> {
        s.hits.iter().rev().filter_map(|h| of(&h.action)).collect()
    }

    #[test]
    fn two_rows_of_segments_name_the_modes_and_what_they_do() {
        let s = scene(1, 1);
        assert_eq!(choices(&s, |a| match a { Action::Settings(SettingsAction::Dock(DockAction::Dock(i))) => Some(*i), _ => None }), [0, 1, 2]);
        assert_eq!(choices(&s, |a| match a { Action::Settings(SettingsAction::Dock(DockAction::Bar(i))) => Some(*i), _ => None }), [0, 1]);
        let texts = texts(&s);
        for want in ["Док", "Верхняя панель", "Автоскрытие", "Минимальная", DOCK_SUBS[1], BAR_SUBS[1], "Стол и Док", "Тайлинг для новых окон", "Общие диалоги"] {
            assert!(texts.contains(&want), "{want:?} in {texts:?}");
        }
        let dock = plate(&s, "set-dock-ic").unwrap();
        let bar = plate(&s, "set-bar-ic").unwrap();
        assert!(bar.y - dock.y > row::H_SUB, "one group, the magnification between");
        assert!(texts.contains(&DOCK_SUBS[1]) && !texts.contains(&DOCK_SUBS[0]), "the subtitle follows the mode");
    }

    #[test]
    fn magnification_has_a_switch_and_a_slider_that_rests_while_it_is_off() {
        let t = theme();
        let slides = |on: bool| {
            let v: SettingsView = DockModel { magnify: on, magnify_size: 0.5, ..Default::default() }.into();
            let mut inp = input(&t, &[]);
            inp.settings = Some(&v);
            let s = build(&inp, &mut Mono);
            assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::DockMagnify)));
            assert!(texts(&s).contains(&"Увеличение") && texts(&s).contains(&"Размер увеличения"));
            s.hits.iter().filter(|h| matches!(h.action, Action::Slide(SliderKey::DockMagnify, _))).count()
        };
        assert_eq!(slides(true), 1);
        assert_eq!(slides(false), 0, "off: the slider takes no clicks");
    }

    #[test]
    fn the_music_capsule_has_a_switch() {
        let s = scene(0, 0);
        assert!(texts(&s).contains(&"Управление музыкой"));
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::MusicBar)));
        let bar = plate(&s, "set-bar-ic").unwrap();
        assert_eq!(plate(&s, "set-music-ic").unwrap().y - bar.y, row::H_SUB, "under the top bar's row");
    }

    #[test]
    fn on_1440x900_the_page_scrolls_to_claude_and_a_menu_stays_over_it() {
        let t = theme();
        let mut inp = input(&t, &[]);
        let v: SettingsView = sample().into();
        inp.settings = Some(&v);
        let claude = Action::Toggle(SettingKey::ClaudeSharedSessions);
        let s = crate::build_settings(&inp, (998.0, 640.0), 800.0, Scrolls::default(), &mut Mono);
        assert!(s.scroll(ScrollPart::Page).unwrap().max > 0.0, "the page is taller than the window");
        let far = Scrolls { page: ScrollAsk { offset: f32::MAX, over: 0.0 }, ..Scrolls::default() };
        let s = crate::build_settings(&inp, (998.0, 640.0), 800.0, far, &mut Mono);
        assert!(s.hits.iter().any(|h| h.action == claude), "scrolled to its end, Claude's switch takes a press");
        let open = DockModel { menu: Some((0, nova_settings::TileMenu::Layout)), ..sample() };
        let v: SettingsView = open.into();
        inp.settings = Some(&v);
        let s = crate::build_settings(&inp, (998.0, 640.0), 800.0, far, &mut Mono);
        for k in 0..tiles::tests::layouts().len() {
            let choice = s.hits.iter().find(|h| h.action == DockAction::Layout(0, k).into()).expect("every choice of the menu");
            let (cx, cy) = (choice.rect.x + choice.rect.w / 2.0, choice.rect.y + choice.rect.h / 2.0);
            assert_eq!(s.hit_test(cx, cy), Some(&DockAction::Layout(0, k).into()), "choice {k}: the menu is over the page");
        }
    }
}
