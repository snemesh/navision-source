// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the command bar can find, gathered when it opens and again when
//! the installed apps are read: the windows (on every desktop, minimized
//! too), the dock's apps and the installed programs without a window, the
//! Settings sections and the shell's commands with their shortcuts. Each
//! is an entry for the search worker and an [`Item`]: its row and what
//! choosing it does.

use crate::{input::Shortcut, keyboard::keymap::Action as Key, state::NovaState};
use nova_apps::{app_name, DockEntry};
use nova_core::WindowId;
use nova_paint::Icon;
use nova_search::Entry;
use nova_shell_ui::{Action, CommandFace, CommandRow, SECTIONS};

/// What choosing a row does.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// Bring the window forward, on whatever desktop it is.
    Window(WindowId),
    /// Start an installed program, called `name`, from its `exec` line.
    Program { name: String, exec: Vec<String> },
    /// What the dock's icon of the app does.
    Dock(Action),
    /// Settings at this section.
    Settings(usize),
    /// What the shortcut does.
    Shortcut(Shortcut),
}

/// A row the search can find.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub row: CommandRow,
    pub target: Target,
    /// Stands for it among the rows chosen lately.
    pub key: String,
}

/// Kinds weigh in among equal matches: windows first, the shell's commands last.
const WINDOW: u8 = 4;
const APP: u8 = 3;
const SECTION: u8 = 2;
const COMMAND: u8 = 1;

/// NovaOS's own apps the bar opens as the dock does, in the kit's order:
/// the entry, its name, other names. Every one the dock has, and
/// «Программы» (#963: their .desktop files are hidden from launchers, or
/// there is none, so the installed programs do not bring them).
const DOCK: [(DockEntry, &str, &str); 9] = [
    (DockEntry::Terminal, "Терминал", "terminal консоль console shell foot"),
    (DockEntry::Files, "Файлы", "files файловый менеджер проводник папки finder"),
    (DockEntry::Brain, "Помощник", "nova нова assistant ассистент чат ai ии"),
    (DockEntry::Browser, "Браузер", "browser chrome интернет web сайт"),
    (DockEntry::Claude, "Claude", "клод anthropic ai ии"),
    (DockEntry::Editor, "Редактор", "editor текст код code текстовый"),
    (DockEntry::Monitor, "Мониторинг", "monitor процессы диспетчер задач activity нагрузка"),
    (DockEntry::Settings, "Настройки", "settings параметры preferences"),
    (DockEntry::Programs, "Программы", "programs приложения apps launchpad"),
];
/// The first of [`DOCK`] the bar suggests before anything is typed, as
/// the kit lists them; the rest are found by name.
const DOCK_SUGGESTED: usize = 5;
/// Where Settings → Внешний вид goes among the dock's apps before anything
/// is typed: third, as the kit's «Оформление».
const LOOK_AFTER: usize = 2;

/// The shell's commands: the shortcut's action, its glyph, other names;
/// `window`: it acts on the focused window, so it is offered only with one.
const COMMANDS: [(Key, Icon, &str, bool); 13] = [
    (Key::Terminal, Icon::Terminal, "new terminal консоль окно", false),
    (Key::Tile, Icon::Columns, "разложить окна колонки tile tiling", false),
    (Key::ToggleTheme, Icon::Moon, "тема тёмная светлая theme dark light", false),
    (Key::ControlCentre, Icon::Grid, "пункт управления быстрые настройки control center", false),
    (Key::NextLayout, Icon::Keyboard, "язык раскладка layout language", false),
    (Key::Screenshot, Icon::ShotScreen, "скриншот снимок screenshot", false),
    (Key::ScreenshotArea, Icon::ShotScreen, "скриншот область окно screenshot area", false),
    (Key::ScreenshotPanel, Icon::ShotScreen, "скриншот запись экрана screenshot record", false),
    (Key::Game, Icon::Gamepad, "игры steam game", false),
    (Key::Maximize, Icon::Max, "развернуть окно maximize", true),
    (Key::Minimize, Icon::Min, "свернуть окно minimize", true),
    (Key::Fullscreen, Icon::Max, "полноэкранный режим fullscreen", true),
    (Key::Close, Icon::Close, "закрыть окно выйти close quit", true),
];

/// What the bar lists before anything is typed: windows, then the dock's apps.
const SUGGESTED: usize = nova_shell_ui::cmd::ROWS;

/// The words of `text`, split on spaces.
fn words(text: &str) -> Vec<String> {
    text.split(' ').filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

impl NovaState {
    /// Everything the command bar can find now; `recent`: the keys of rows
    /// chosen lately, newest first.
    pub(super) fn command_sources(&self, recent: &[String]) -> Vec<(Entry, Item)> {
        let mut out = Vec::new();
        let windows = self.window_items();
        let open = |entry: DockEntry| windows.iter().any(|(_, id)| entry.claims(self.wm.app_id(*id)));
        for (item, _) in windows.iter() {
            out.push(item.clone());
        }
        let mut dock_words: Vec<(DockEntry, Vec<String>)> = DOCK.iter().map(|(e, _, w)| (*e, words(w))).collect();
        // Installed programs the dock already stands for lend it their names.
        for (i, app) in self.shell.apps().iter().enumerate().filter(|(_, a)| !a.hidden) {
            let program = std::path::Path::new(&app.exec[0]).file_name().and_then(|p| p.to_str()).unwrap_or("");
            let docked = match program {
                "google-chrome-stable" | "google-chrome" | "chromium" | "chromium-browser" => Some(DockEntry::Browser),
                "claude-desktop" => Some(DockEntry::Claude),
                "foot" => Some(DockEntry::Terminal),
                _ => None,
            };
            if let Some(entry) = docked {
                if let Some((_, w)) = dock_words.iter_mut().find(|(e, _)| *e == entry) {
                    w.push(app.name.clone());
                    w.extend(app.keywords.iter().cloned());
                }
                continue;
            }
            let shown = self.shell.launcher().get(i);
            let app_id = shown.map(|l| l.app_id.clone()).unwrap_or_default();
            let stem = app.id.trim_end_matches(".desktop");
            if windows.iter().any(|(_, id)| runs(self.wm.app_id(*id), stem, &app_id)) {
                continue;
            }
            let mut w = app.keywords.clone();
            w.push(stem.to_owned());
            let row = CommandRow { title: app.name.clone(), tag: "Приложение".into(), face: CommandFace::Program { icon: shown.and_then(|l| l.icon.clone()), app_id } };
            let entry = Entry { title: app.name.clone(), words: w, weight: APP, ..Default::default() };
            out.push((entry, Item { row, target: Target::Program { name: app.name.clone(), exec: app.exec.clone() }, key: format!("app:{}", app.id) }));
        }
        let mut suggest = windows.len();
        let mut look_at = None;
        for (n, (entry, w)) in dock_words.into_iter().enumerate() {
            if n == LOOK_AFTER {
                look_at = Some(suggest);
                suggest += 1;
            }
            if open(entry) {
                continue;
            }
            let (_, name, _) = DOCK.iter().find(|(e, ..)| *e == entry).copied().expect("every dock entry");
            let action = nova_shell_ui::dock_action(entry.app_ids()[0]).unwrap_or(Action::OpenBrain);
            let row = CommandRow { title: name.into(), tag: "Приложение".into(), face: CommandFace::App(entry.app_ids()[0].into()) };
            let at = (n < DOCK_SUGGESTED && suggest < SUGGESTED).then_some(suggest as u16);
            suggest += 1;
            let e = Entry { title: name.into(), words: w, weight: APP, suggest: at, ..Default::default() };
            out.push((e, Item { row, target: Target::Dock(action), key: format!("dock:{name}") }));
        }
        for (i, section) in SECTIONS.iter().enumerate() {
            let name = section.name();
            // The Помощник's sections open its own window, and say so: «Внешний вид» is in both.
            let assistant = nova_shell_ui::settings::window_of(nova_shell_ui::SectionId::at(i)) == nova_shell_ui::settings::Window::Assistant;
            let tag = if assistant { "Настройки Помощника" } else { "Настройки" };
            let row = CommandRow { title: name.into(), tag: tag.into(), face: CommandFace::Section(i) };
            let at = look_at.filter(|&at| i == nova_shell_ui::settings_section::APPEARANCE && at < SUGGESTED).map(|at| at as u16);
            let e = Entry { title: name.into(), words: words(section.words()), weight: SECTION, suggest: at, ..Default::default() };
            out.push((e, Item { row, target: Target::Settings(i), key: format!("set:{i}") }));
        }
        self.command_items(&mut out);
        for (entry, item) in &mut out {
            entry.recent = recent.iter().position(|k| *k == item.key).map_or(0, |p| u8::try_from(recent.len() - p).unwrap_or(u8::MAX));
        }
        out
    }

    /// One row per window: its app's name (and its title, when the app has
    /// more than one), where it is in the tag; the focused one first.
    fn window_items(&self) -> Vec<((Entry, Item), WindowId)> {
        let d = self.wm.desktop();
        let focused = d.focused();
        let active_ws = |id: WindowId| d.window(id).and_then(|w| d.output(w.output)).map(|o| o.active_workspace());
        let mut ids: Vec<WindowId> = d.all_windows().filter(|&id| d.window(id).is_some_and(|w| w.parent.is_none())).collect();
        // The focused one, the rest of its desktop, other desktops, the minimized; newest first.
        let rank = |id: WindowId| {
            let w = d.window(id).expect("listed");
            (Some(id) != focused, d.minimized(id), active_ws(id) != Some(w.workspace), std::cmp::Reverse(id))
        };
        ids.sort_by_key(|&id| rank(id));
        let looks = self.shell.looks().all();
        let name_of = |app_id: &str, title: &str| {
            let name = app_name(app_id);
            if !name.is_empty() {
                return name;
            }
            looks.iter().find(|l| l.app_id == app_id).map(|l| l.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| if title.is_empty() { app_id.to_owned() } else { title.to_owned() })
        };
        ids.iter()
            .enumerate()
            .filter_map(|(at, &id)| {
                let w = d.window(id)?;
                let app_id = self.wm.app_id(id).to_owned();
                let name = name_of(&app_id, &w.title);
                let several = ids.iter().filter(|&&o| self.wm.app_id(o) == app_id).count() > 1;
                let title = if several && !w.title.is_empty() && w.title != name { format!("{name} — {}", w.title) } else { name.clone() };
                let tag = match () {
                    _ if Some(id) == focused => "Текущее окно".to_owned(),
                    _ if d.minimized(id) => "Свёрнуто".to_owned(),
                    _ if active_ws(id) != Some(w.workspace) => format!("Стол {}", w.workspace + 1),
                    _ => "Окно".to_owned(),
                };
                let row = CommandRow { title: title.clone(), tag, face: CommandFace::App(app_id.clone()) };
                let entry = Entry { title, words: vec![w.title.clone(), app_id.clone(), name], weight: WINDOW, suggest: (at < SUGGESTED).then_some(at as u16), ..Default::default() };
                Some(((entry, Item { row, target: Target::Window(id), key: format!("win:{app_id}") }), id))
            })
            .collect()
    }

    /// The shell's commands, a desktop each, tagged with their shortcuts.
    fn command_items(&self, out: &mut Vec<(Entry, Item)>) {
        let mac = self.mac_layout();
        let keymap = self.input.keymap();
        let window = self.wm.desktop().focused().is_some();
        for (key, icon, more, needs_window) in COMMANDS {
            if needs_window && !window || key == Key::Game && !self.game.installed() {
                continue;
            }
            let label = keymap.label(key);
            let caps = keymap.caps(key, mac);
            let row = CommandRow { title: label.clone(), tag: if caps.is_empty() { "Команда".into() } else { caps }, face: CommandFace::Glyph(icon) };
            let e = Entry { title: label, words: words(more), weight: COMMAND, ..Default::default() };
            out.push((e, Item { row, target: Target::Shortcut(key.shortcut(0)), key: format!("cmd:{}", key.name()) }));
        }
        let desk_caps = keymap.caps(Key::Desk, mac);
        for i in 0..self.wm.desktop().workspace_count() {
            let n = i + 1;
            let tag = desk_caps.rsplit_once(' ').map_or_else(|| "Стол".to_owned(), |(mods, _)| format!("{mods} {n}"));
            let title = format!("Рабочий стол {n}");
            let row = CommandRow { title: title.clone(), tag, face: CommandFace::Glyph(Icon::Grid) };
            let e = Entry { title, words: words(&format!("desktop стол {n}")), weight: COMMAND, ..Default::default() };
            out.push((e, Item { row, target: Target::Shortcut(Shortcut::Desk(i)), key: format!("desk:{i}") }));
        }
    }
}

/// A window of `window_app` belongs to the installed program of file stem
/// `stem` and window class `class`.
fn runs(window_app: &str, stem: &str, class: &str) -> bool {
    let base = nova_apps::base_app_id(window_app);
    [stem, class].iter().any(|id| !id.is_empty() && id.eq_ignore_ascii_case(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_belongs_to_its_program_by_file_or_class() {
        assert!(runs("org.telegram.desktop", "org.telegram.desktop", ""));
        assert!(runs("TelegramDesktop", "telegram", "telegramdesktop"));
        assert!(!runs("foot", "org.telegram.desktop", ""));
        assert!(!runs("x", "", ""), "an empty class matches nothing");
    }

    #[test]
    fn every_section_and_dock_app_has_other_names() {
        assert!(SECTIONS.iter().map(|s| s.words()).chain(DOCK.iter().map(|(_, _, w)| *w)).all(|w| words(w).len() >= 2));
        assert!(DOCK.iter().all(|(e, ..)| nova_shell_ui::dock_action(e.app_ids()[0]).is_some()), "the dock does something for each");
    }

    /// #963: NovaOS's own apps are found by their names, those of the dock
    /// and «Программы» as the dock's, «Просмотр» as an installed program.
    #[test]
    fn novaos_own_apps_are_found_by_name() {
        for name in ["Терминал", "Файлы", "Помощник", "Редактор", "Мониторинг", "Настройки", "Программы"] {
            assert!(DOCK.iter().any(|(_, n, _)| *n == name), "{name} is among the bar's apps");
        }
        for entry in nova_apps::DockEntry::ALL {
            assert!(DOCK.iter().any(|(e, ..)| *e == entry), "{entry:?}: every app of the dock is found");
        }
        assert!(crate::programs::apps::own().iter().any(|a| a.name == "Просмотр"));
    }
}
