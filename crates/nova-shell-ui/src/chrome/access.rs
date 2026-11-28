// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What each place of the chrome is to a person, for screen readers and
//! agents: a role and a label in the user's words. The label is the name
//! the shell gave the place ([`Scene::names`]: a dock icon's tooltip, a
//! Settings switch's row title, «DemoNet: Подключить» for a row's button),
//! else what it draws in the place (a menu line, a Settings row), else a
//! row of the table below — what an icon button would say as a tooltip. A
//! button whose words are only its state (the clock, a count) says both.

use super::*;
use settings::PageAction;
use nova_paint::access::{words_in, Role};

/// A place bigger than this on both sides is a backdrop that closes a
/// panel when clicked beside it, not a button.
const BACKDROP: (f32, f32) = (600.0, 400.0);

/// The role and label of the place `rect` doing `action` in `scene`;
/// `None` for places nobody presses on purpose (resize bands, backdrops).
pub fn describe(scene: &Scene, rect: RectF, action: &Action) -> Option<(Role, String)> {
    let (role, name, say) = row(action, rect)?;
    // A name the shell gave the place says more than the words in it: a
    // row's «Подключить» button is named with the row's network (#712).
    if let Some((_, named)) = scene.names.iter().find(|(r, _)| *r == rect) {
        return Some((role, named.clone()));
    }
    let words = if say == Say::Fixed { String::new() } else { words_in(&scene.prims, rect) };
    let label = match say {
        Say::Both if !words.is_empty() => format!("{name}: {words}"),
        _ if !words.is_empty() => words,
        _ => name.into_owned(),
    };
    Some((role, label))
}

/// Whether the switch at `rect` is on; `None` for a place that is no switch
/// (#716): a screen reader says «включено» or «выключено» after its name.
pub fn checked(scene: &Scene, rect: RectF) -> Option<bool> {
    scene.checks.iter().find(|(r, _)| *r == rect).map(|(_, on)| *on)
}

/// The places to press of an own app's `scene` (its window body's pixels),
/// as the compositor lists the shell's in `shell_hits`: by what they do,
/// with their role and label. Covers that do nothing are left out. A text
/// field is one place, the caret at its start: it is drawn as a place per
/// letter, and a field of many lines would make a list longer than a line
/// of the control socket takes.
pub fn app_hits(scene: &Scene) -> Vec<nova_ipc::ShellHit> {
    let mut fields: Vec<(Action, RectF)> = Vec::new();
    let mut places: Vec<(RectF, Action)> = Vec::new();
    for h in scene.hits.iter().filter(|h| !matches!(h.action, Action::Noop)) {
        let Some(field) = field_start(&h.action) else {
            places.push((h.rect, h.action.clone()));
            continue;
        };
        match fields.iter_mut().find(|(f, _)| *f == field) {
            Some((_, r)) => {
                let (x, y) = (r.x.min(h.rect.x), r.y.min(h.rect.y));
                *r = RectF::new(x, y, (r.x + r.w).max(h.rect.x + h.rect.w) - x, (r.y + r.h).max(h.rect.y + h.rect.h) - y);
            }
            None => {
                fields.push((field.clone(), h.rect));
                places.push((h.rect, field));
            }
        }
    }
    // Each field's place grows to all of it.
    for (rect, action) in &mut places {
        if let Some((_, whole)) = fields.iter().find(|(f, _)| f == action) {
            *rect = *whole;
        }
    }
    places
        .into_iter()
        .map(|(rect, action)| {
            let (role, label) = describe(scene, rect, &action).map_or_else(Default::default, |(r, l)| (r.atspi().to_owned(), l));
            let checked = checked(scene, rect);
            nova_ipc::ShellHit { x: f64::from(rect.x), y: f64::from(rect.y), w: f64::from(rect.w), h: f64::from(rect.h), action: format!("{action:?}"), role, label, checked }
        })
        .collect()
}

/// Stable field identity also gives its canonical caret action to accessibility.
fn field_start(action: &Action) -> Option<Action> {
    let mut field = action.clone();
    match &mut field {
        Action::Settings(SettingsAction::Speech(SpeechAction::Caret(_, at)))
        | Action::Settings(SettingsAction::Dispatcher(nova_settings::dispatcher::DispatcherAction::Caret(_, at))) => *at = 0,
        Action::SettingsNav(settings::NavAction::Search(at)) => *at = 0,
        _ => return None,
    }
    Some(field)
}

/// Where a place's label comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::chrome) enum Say {
    /// The table's name, whatever is drawn.
    Fixed,
    /// The words drawn there, else the table's name.
    Drawn,
    /// The table's name, and the words drawn there after it.
    Both,
}

pub(in crate::chrome) type Row = (Role, std::borrow::Cow<'static, str>, Say);

pub(in crate::chrome) fn fixed(role: Role, name: impl Into<std::borrow::Cow<'static, str>>) -> Option<Row> {
    Some((role, name.into(), Say::Fixed))
}

pub(in crate::chrome) fn drawn(role: Role, name: impl Into<std::borrow::Cow<'static, str>>) -> Option<Row> {
    Some((role, name.into(), Say::Drawn))
}

pub(in crate::chrome) fn both(role: Role, name: impl Into<std::borrow::Cow<'static, str>>) -> Option<Row> {
    Some((role, name.into(), Say::Both))
}

/// The table: one row per kind of action.
fn row(action: &Action, rect: RectF) -> Option<Row> {
    use Role::*;
    let backdrop = rect.w > BACKDROP.0 && rect.h > BACKDROP.1;
    match action {
        Action::Close(_) => fixed(Button, "Закрыть"),
        Action::ToggleMaximize(_) => fixed(Button, "Развернуть"),
        Action::Minimize(_) => fixed(Button, "Свернуть в Dock"),
        Action::Grab(_) => drawn(Label, "Заголовок окна"),
        Action::Tab(_) => drawn(Tab, "Вкладка"),
        Action::CloseTab(_) => fixed(Button, "Закрыть вкладку"),
        Action::NewTab(_) => fixed(Button, "Новая вкладка"),
        Action::ShowTab(_, false) => fixed(Button, "Вкладки левее"),
        Action::ShowTab(_, true) => fixed(Button, "Вкладки правее"),
        Action::Resize(..) | Action::Noop | Action::Client(_) | Action::Layers(_) => None,
        Action::FieldMenu(i) => match super::settings::FIELD_MENU.get(*i) {
            Some(label) => fixed(MenuItem, label.split("  ").next().unwrap_or(label)),
            None => None,
        },
        Action::SwitchWorkspace(i) => fixed(Tab, format!("Рабочий стол {}", i + 1)),
        Action::ShowGame => fixed(Tab, "Игровой режим"),
        Action::Launch(cmd) => drawn(Button, *cmd),
        Action::OpenFiles => drawn(Button, "Файлы"),
        Action::OpenEditor => drawn(Button, "Редактор"),
        Action::OpenMonitor => drawn(Button, "Мониторинг"),
        Action::OpenBrain => both(Button, "Помощник"),
        Action::OpenApps => drawn(Button, "Программы"),
        Action::LaunchApp(_) => drawn(Button, "Программа"),
        Action::Apps(AppsAction::CloseMenu) | Action::CloseApps | Action::CloseControl | Action::ClosePop | Action::ClosePower | Action::CloseWindowMenu | Action::CloseTrayMenu | Action::CloseCommandBar if backdrop => None,
        Action::Apps(AppsAction::CloseMenu) | Action::CloseApps | Action::CloseControl | Action::ClosePop | Action::ClosePower | Action::CloseWindowMenu | Action::CloseTrayMenu | Action::CloseCommandBar | Action::CloseSheet => drawn(Button, "Закрыть"),
        Action::Apps(AppsAction::Hide(_)) => drawn(MenuItem, "Скрыть"),
        Action::Apps(AppsAction::Unhide(_)) => drawn(MenuItem, "Показать"),
        Action::Apps(AppsAction::ShowHidden(_)) => drawn(Toggle, "Скрытые программы"),
        Action::Apps(AppsAction::AskRemove(_)) => drawn(MenuItem, "Удалить"),
        Action::Apps(AppsAction::ConfirmRemove) => drawn(Button, "Удалить"),
        Action::Apps(AppsAction::CancelRemove) => drawn(Button, "Отмена"),
        Action::Unavailable(name) => drawn(Button, *name),
        Action::DevBuild => drawn(Button, "Сборка из рабочей папки"),
        Action::StopRecording => fixed(Button, "Остановить запись экрана"),
        Action::FocusApp(app) => drawn(Button, app.clone()),
        Action::NextLayout => fixed(Button, "Раскладка клавиатуры"),
        Action::Settings(a) => a.access(backdrop),
        Action::SettingsNav(a) => a.access(),
        Action::Slide(key, _) => drawn(Slider, slider(*key)),
        Action::Toggle(_) => drawn(Switch, "Переключатель"),
        Action::ToggleCommandBar => fixed(Button, "Поиск и команды"),
        Action::CommandRow(_) => drawn(ListItem, "Строка"),
        Action::Nova(n) => drawn(Button, nova(*n)),
        Action::ToggleControl => both(Button, "Пункт управления"),
        Action::System(change) => system(change),
        Action::Focus(_) => drawn(Button, "Фокусирование"),
        Action::OpenSheet(sheet) => drawn(Button, sheet_name(*sheet)),
        Action::JoinNetwork(name) => drawn(ListItem, name.clone()),
        Action::JoinHidden => drawn(Button, "Другая сеть…"),
        Action::Round(b) => drawn(Toggle, round(*b)),
        Action::OpenPop(kind) => fixed(Button, pop(*kind)),
        Action::Agents(a) => drawn(Button, agents(*a)),
        Action::Music(m) => music(m),
        Action::Notice(NoticeAction::Open) => drawn(Button, "Уведомление Помощника"),
        Action::Notice(NoticeAction::Close) => fixed(Button, "Закрыть уведомление"),
        Action::LaunchCard(LaunchAction::Hide) => drawn(Button, "Скрыть"),
        Action::LaunchCard(LaunchAction::Details) => drawn(Button, "Подробнее"),
        Action::LaunchCard(LaunchAction::Stop) => drawn(Button, "Остановить"),
        Action::OpenPower => fixed(Button, "Выключение"),
        Action::PickPower(p) => drawn(MenuItem, power(*p)),
        Action::ConfirmPower => drawn(Button, "Подтвердить"),
        Action::CancelRestart => drawn(MenuItem, "Отменить перезапуск"),
        Action::OpenWindowMenu => both(Button, "Меню окна"),
        // A layout's picture has no words: its name.
        Action::WindowMenu(WindowMenuItem::Layout(i)) => {
            fixed(MenuItem, format!("Раскладка «{}»", nova_core::layout::LAYOUTS.get(*i).map_or("", |l| l.title())))
        }
        Action::WindowMenu(_) => drawn(MenuItem, "Пункт меню"),
        // Named by the bar (`Scene::names`): the program, the pin's window and desktop.
        Action::Tray(_) => fixed(Button, "Значок в трее"),
        Action::TrayMore(_) => fixed(Button, "Показать остальные значки трея"),
        Action::Pin(_) => fixed(Button, "Закреплённое окно"),
        Action::PinDrop => drawn(Button, "Закрепить окно"),
        Action::TrayMenuItem(_) => drawn(MenuItem, "Пункт меню"),
        Action::PasswordSubmit => drawn(Button, "Готово"),
        Action::PasswordCancel => drawn(Button, "Отмена"),
        Action::Lock(LockAction::User(_)) => drawn(Button, "Пользователь"),
        Action::Lock(LockAction::Submit) => fixed(Button, "Войти"),
        Action::Lock(LockAction::Layout) => drawn(Button, "Раскладка клавиатуры"),
        Action::Lock(LockAction::Wake) => None,
        Action::Lock(LockAction::Button(_)) => drawn(Button, "Кнопка"),
        Action::LockScreen => drawn(MenuItem, "Заблокировать экран"),
    }
}

fn slider(key: SliderKey) -> &'static str {
    match key {
        SliderKey::Transparency => "Прозрачность",
        SliderKey::Blur => "Размытие",
        SliderKey::Volume => "Громкость",
        SliderKey::Brightness => "Яркость",
        SliderKey::MusicPosition => "Позиция трека",
        SliderKey::MusicVolume => "Громкость музыки",
        SliderKey::SpeechSpeed => "Скорость речи",
        SliderKey::PointerSpeed => "Скорость указателя",
        SliderKey::ScrollSpeed => "Скорость прокрутки",
        SliderKey::DockMagnify => "Размер увеличения",
        SliderKey::SoundsVolume => "Громкость звуков",
        SliderKey::ChatTextSize => "Размер текста",
        SliderKey::Stream(_) => "Громкость программы",
        SliderKey::Key(k) => key_slider(k),
    }
}

fn key_slider(k: nova_settings::KeySlider) -> &'static str {
    use nova_settings::KeySlider::*;
    match k {
        RepeatRate => "Скорость повтора",
        RepeatDelay => "Задержка до повтора",
        SlowDelay => "Задержка срабатывания",
        BounceInterval => "Сколько ждать между нажатиями",
    }
}

/// A change of the system: a switch turns a radio or the sound on and off,
/// the rest are buttons and rows. A switch is named by its row
/// ([`Scene::names`]); the table's name is for one drawn alone.
fn system(change: &SystemChange) -> Option<Row> {
    use Role::*;
    match change {
        SystemChange::Wifi(_) => drawn(Switch, "Wi‑Fi"),
        SystemChange::Bluetooth(_) => drawn(Switch, "Bluetooth"),
        SystemChange::Muted(_) => drawn(Switch, "Звук"),
        SystemChange::WifiScan(_) => drawn(Button, "Обновить список сетей"),
        SystemChange::Join { ssid, .. } => drawn(Button, format!("Подключиться к {ssid}")),
        SystemChange::DismissJoin => drawn(Button, "Закрыть"),
        SystemChange::ForgetNetwork { ssid } => drawn(Button, format!("Забыть сеть {ssid}")),
        SystemChange::Device { connect: true, .. } => drawn(Button, "Подключить"),
        SystemChange::Device { connect: false, .. } => drawn(Button, "Отключить"),
        SystemChange::Discover(_) => drawn(Button, "Искать устройства"),
        SystemChange::Pair { .. } => drawn(Button, "Подключить"),
        SystemChange::Confirm(true) => drawn(Button, "Подключить"),
        SystemChange::Confirm(false) => drawn(Button, "Отменить"),
        SystemChange::Forget { .. } => drawn(Button, "Забыть"),
        SystemChange::Headset { set: nova_system::HeadsetSet::Noise(m), .. } => drawn(Radio, format!("Управление шумом: {}", m.label())),
        SystemChange::Headset { set: nova_system::HeadsetSet::Mic(_), .. } => drawn(Radio, "Микрофон"),
        SystemChange::Headset { .. } => drawn(Switch, "Наушники"),
        SystemChange::BluetoothSet(set) => {
            use nova_system::BluetoothSet as B;
            match set {
                B::Name(_) => drawn(Button, "Сохранить имя"),
                B::Visible(_) => drawn(Switch, "Виден другим устройствам"),
                B::AutoConnect { .. } => drawn(Switch, "Подключаться автоматически"),
                B::Rescan => drawn(Button, "Искать заново"),
                B::Reset => drawn(Button, "Сбросить адаптер Bluetooth"),
            }
        }
        SystemChange::Output(_) => drawn(Radio, "Выход звука"),
        SystemChange::Input(_) => drawn(Radio, "Вход звука"),
        SystemChange::StreamVolume { .. } => drawn(Button, "Вернуть 100%"),
        SystemChange::StreamMuted { muted: true, .. } => drawn(Button, "Выключить звук программы"),
        SystemChange::StreamMuted { muted: false, .. } => drawn(Button, "Включить звук программы"),
        SystemChange::Profile(_) => drawn(Radio, "Режим питания"),
        SystemChange::Remove(_) => drawn(Button, "Удалить"),
        SystemChange::Media(_) => drawn(Button, "Музыка"),
        SystemChange::Volume(_) | SystemChange::VolumeStep(_) => drawn(Slider, "Громкость"),
        SystemChange::ToggleMute => drawn(Button, "Звук"),
        SystemChange::Brightness(_) => drawn(Slider, "Яркость"),
        SystemChange::Metering(_) => drawn(Switch, "Замер отрисовки"),
    }
}

fn nova(n: NovaAction) -> &'static str {
    match n {
        NovaAction::Allow => "Разрешить",
        NovaAction::Deny => "Запретить",
        NovaAction::Open => "Открыть в Помощнике",
        NovaAction::Pick(_) => "Вариант ответа",
        NovaAction::Reply => "Ответить",
    }
}

fn sheet_name(s: ControlSheet) -> &'static str {
    match s {
        ControlSheet::Wifi => "Wi‑Fi",
        ControlSheet::Bluetooth => "Bluetooth",
        ControlSheet::Sound => "Звук",
        ControlSheet::Mic => "Вход звука",
        ControlSheet::Focus => "Фокусирование",
        ControlSheet::Battery => "Питание",
    }
}

fn round(b: RoundButton) -> &'static str {
    match b {
        RoundButton::Night => "Ночной режим",
        RoundButton::Game => "Игровой режим",
        RoundButton::SecondScreen => "Второй экран",
        RoundButton::Appearance => "Светлая и тёмная тема",
    }
}

fn pop(k: PopKind) -> &'static str {
    match k {
        PopKind::Agents => "Помощник: служба",
        PopKind::Wifi => "Wi‑Fi",
        PopKind::Sound => "Звук",
        PopKind::Music => "Музыка",
    }
}

fn agents(a: AgentsAction) -> &'static str {
    match a {
        AgentsAction::Restart => "Перезапустить",
        AgentsAction::Confirm => "Подтвердить",
        AgentsAction::Cancel => "Отмена",
        AgentsAction::Open => "Открыть Помощник",
    }
}

fn music(m: &MusicAction) -> Option<Row> {
    let (role, name, say) = match m {
        MusicAction::Toggle => (Role::Button, "Пауза или воспроизведение", Say::Fixed),
        MusicAction::Previous => (Role::Button, "Предыдущий трек", Say::Fixed),
        MusicAction::Next => (Role::Button, "Следующий трек", Say::Fixed),
        MusicAction::Open => (Role::Button, "Музыка", Say::Both),
        MusicAction::Pick(_) => (Role::ListItem, "Плеер", Say::Drawn),
        MusicAction::Like => (Role::Button, "Нравится", Say::Fixed),
        MusicAction::Dislike => (Role::Button, "Не нравится", Say::Fixed),
    };
    Some((role, name.into(), say))
}

fn power(p: PowerAction) -> &'static str {
    match p {
        PowerAction::RestartShell => "Перезапустить NovaOS",
        PowerAction::RestartWhenIdle => "Перезапустить, когда агенты закончат",
        PowerAction::ExitToConsole => "Выйти в консоль",
        PowerAction::Reboot => "Перезагрузить",
        PowerAction::PowerOff => "Выключить",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::TextStyle;

    fn scene(prims: Vec<Prim>, names: Vec<(RectF, String)>) -> Scene {
        Scene { prims, names, ..Scene::default() }
    }

    fn text(x: f32, y: f32, s: &str) -> Prim {
        Prim::Text { pos: (x, y), text: s.into(), style: TextStyle { size: 13.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false } }
    }

    #[test]
    fn icon_buttons_are_named_by_the_table() {
        let s = scene(Vec::new(), Vec::new());
        let r = RectF::new(0.0, 0.0, 28.0, 28.0);
        assert_eq!(describe(&s, r, &Action::OpenPower), Some((Role::Button, "Выключение".into())));
        assert_eq!(describe(&s, r, &Action::SwitchWorkspace(1)), Some((Role::Tab, "Рабочий стол 2".into())));
        assert_eq!(describe(&s, r, &Action::OpenPop(PopKind::Wifi)), Some((Role::Button, "Wi‑Fi".into())));
        assert_eq!(describe(&s, r, &Action::Resize(nova_core::WindowId(1), Edge::Top)), None);
    }

    #[test]
    fn drawn_words_and_dock_names_come_first() {
        let row = RectF::new(100.0, 100.0, 300.0, 36.0);
        let icon = RectF::new(500.0, 1000.0, 52.0, 52.0);
        let s = scene(vec![text(112.0, 108.0, "Bluetooth")], vec![(icon, "Терминал".into())]);
        assert_eq!(describe(&s, row, &Action::Settings(SettingsAction::Section(9))), Some((Role::Tab, "Bluetooth".into())));
        assert_eq!(describe(&s, icon, &Action::Launch("foot")), Some((Role::Button, "Терминал".into())));
        assert_eq!(describe(&s, RectF::new(0.0, 0.0, 30.0, 30.0), &Action::Launch("foot")), Some((Role::Button, "foot".into())), "no name: the command");
        let clock = scene(vec![text(1750.0, 16.0, "06:58")], Vec::new());
        assert_eq!(describe(&clock, RectF::new(1747.0, 8.0, 124.0, 34.0), &Action::ToggleControl), Some((Role::Button, "Пункт управления: 06:58".into())), "a state says what it is of");
    }

    #[test]
    fn a_backdrop_that_closes_a_panel_is_no_button() {
        let s = scene(Vec::new(), Vec::new());
        assert_eq!(describe(&s, RectF::new(0.0, 0.0, 1920.0, 1000.0), &Action::CloseControl), None);
        assert_eq!(describe(&s, RectF::new(0.0, 0.0, 28.0, 28.0), &Action::Settings(SettingsAction::Close)), Some((Role::Button, "Закрыть".into())));
    }

    /// The Settings sidebar's search field is one place, the caret at its start, not one for every letter
    /// (#2674).
    #[test]
    fn the_search_field_is_one_place() {
        use super::super::testkit::{input, theme, Mono};
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = Ctx::new(&inp);
        let v = FieldView { text: "звук", caret: 0, anchor: 0, focused: true, ..Default::default() };
        c.field("settings-search", RectF::new(0.0, 0.0, 240.0, 32.0), &v, 1, &|i| Action::SettingsNav(settings::NavAction::Search(i)), &mut Mono);
        let scene = c.finish(Parts::default());
        let places: Vec<String> = app_hits(&scene).into_iter().filter(|h| h.action.contains("Search")).map(|h| h.action).collect();
        assert_eq!(places, ["SettingsNav(Search(0))"], "one field, one place");
    }
}
