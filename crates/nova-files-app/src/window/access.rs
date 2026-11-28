// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Files window for screen readers and agents: what each of its
//! actions is to a person ([`spec`], one row per action), and the values a
//! client may put in its fields.

use super::FilesWindow;
use crate::ui::{FileAction, PickAction};
use nova_app::{
    access::{from_hits, Act, Node, Role, Spec},
    Cx, Prim, RectF,
};
use nova_files::{FilesApp, Focus, View};

impl FilesWindow {
    pub(super) fn access_nodes(&self, drawn: &[Prim]) -> Vec<Node> {
        let hits: Vec<(RectF, &FileAction)> = self.hits.iter().map(|h| (h.rect, &h.action)).collect();
        from_hits(&hits, drawn, |a| spec(&self.app, a))
    }

    /// A field's text from a client; the rest is a click at the centre.
    pub(super) fn access_do(&mut self, cx: &mut Cx, node: &Node, act: &Act) -> bool {
        let Some(FileAction::Field(which)) = self.hits.iter().find(|h| format!("{:?}", h.action) == node.key).map(|h| h.action.clone()) else { return false };
        let app = &mut self.app;
        match act {
            Act::Focus if which == Focus::Search => app.focus_search(),
            Act::SetValue(text) if which == Focus::Search => {
                app.focus_search();
                app.set_query(text);
            }
            Act::SetValue(text) if app.focus() == Some(which) => {
                app.edit_field(|f| *f = nova_edit::Field::new(text));
            }
            _ => return false,
        }
        cx.redraw();
        true
    }
}

/// What an action of the window is to a person; `None` for the places
/// that only take the pointer (a pane's empty space, a panel's backdrop).
pub fn spec(app: &FilesApp, a: &FileAction) -> Option<Spec> {
    use Role::*;
    Some(match a {
        FileAction::Item { pane, index, path } => {
            let p = &app.panes[*pane];
            let selected = p.locate(*index, path).is_some_and(|i| p.is_selected(i));
            Spec::called(ListItem, shown(app, path)).selected(selected)
        }
        FileAction::Column { name, .. } => Spec::called(ListItem, name.clone()),
        FileAction::GoPath(path) => Spec::named(ListItem, shown(app, path)),
        FileAction::GoPlace(place) => Spec::named(ListItem, format!("{place:?}")).selected(app.place == *place),
        FileAction::SearchTag(name) => Spec::named(ListItem, format!("Тег: {name}")),
        FileAction::DropSearchTag(name) => Spec::called(Button, format!("Убрать тег «{name}» из поиска")),
        FileAction::PropsUntag(name) => Spec::called(Button, format!("Снять тег «{name}»")),
        FileAction::Tag(name) => Spec::named(ListItem, format!("Тег «{name}»")).selected(app.sidebar_key() == nova_files::SidebarKey::Tag(name.clone())),
        FileAction::MakeXdgDirs => Spec::named(Button, "Создать папки"),
        FileAction::Back => Spec::called(Button, "Назад"),
        FileAction::Forward => Spec::called(Button, "Вперёд"),
        FileAction::SetView(v) => Spec::called(Tab, view_name(*v)).selected(app.view == *v),
        FileAction::Field(which) => field(app, *which),
        FileAction::ClearSearch => Spec::called(Button, "Очистить поиск"),
        FileAction::AskFolder => Spec::called(Button, "Спросить Nova о папке"),
        FileAction::Up { .. } => Spec::called(Button, "Вверх"),
        FileAction::Crumb { path, .. } => Spec::named(Link, shown(app, path)),
        // By its own words: the row's shortcut and a submenu's rows beside it are not its name.
        FileAction::Menu(item) => {
            use nova_files::MenuItem as M;
            let row = Spec::called(MenuItem, crate::ui::menu_label(app, *item));
            match item {
                M::SortBy(_) | M::SortDown(_) | M::View(_) | M::Hidden | M::TagHue(_) => row.checked(app.checked(*item)),
                _ => row,
            }
        }
        FileAction::ActionMenu => Spec::called(Button, "Действия"),
        FileAction::SortMenu => Spec::called(Button, "Сортировка"),
        FileAction::Overflow(_) => Spec::called(Button, "Ещё"),
        // Named by its words; cut off at the sidebar's edge, by what it is.
        FileAction::Section(i) => Spec::named(Button, ["Избранное", "Места", "Теги"].get(*i).copied().unwrap_or("Раздел")),
        FileAction::PropsSection(_) => Spec::new(Button),
        FileAction::SortBy(by) => Spec::named(Button, format!("Сортировать: {by:?}")),
        FileAction::GoTo => Spec::called(Button, "Ввести адрес папки"),
        FileAction::Perm(bit) => {
            let p = nova_files::PERMS.iter().find(|p| p.bit == *bit)?;
            let on = app.props().and_then(|p| p.info.as_ref()).and_then(|i| i.as_ref().ok()).is_some_and(|i| i.mode & bit != 0);
            Spec::called(CheckBox, format!("{}: {}", p.who, p.what.to_lowercase())).checked(on)
        }
        FileAction::PropsExec | FileAction::PropsRecursive(_) => Spec::new(CheckBox),
        FileAction::Programs => {
            let with = app.props().and_then(|p| p.open_with.as_ref());
            let current = with.and_then(|w| w.current().map(|id| w.name_of(id))).unwrap_or_else(|| "Не выбрана".into());
            Spec::called(Button, "Открывать в программе").value(current)
        }
        FileAction::Program(i) => {
            let with = app.props().and_then(|p| p.open_with.as_ref());
            let h = with.and_then(|w| w.programs.get(*i));
            Spec::named(MenuItem, h.map_or_else(String::new, |h| h.name.clone())).selected(h.is_some_and(|h| with.and_then(|w| w.current()) == Some(h.id.as_str())))
        }
        FileAction::ProgramForAll => Spec::named(Button, "Для всех файлов этого типа"),
        FileAction::CloseProps | FileAction::CloseQuickLook => Spec::called(Button, "Закрыть"),
        FileAction::Answer(yes) => Spec::named(Button, if *yes { "Да" } else { "Нет" }),
        FileAction::Clash(Some(c)) => Spec::named(Button, nova_files::choice_label(*c)),
        FileAction::Clash(None) => Spec::called(CheckBox, "Для всех следующих"),
        FileAction::Pick(p) => pick(*p),
        FileAction::Background { .. } | FileAction::Blank { .. } | FileAction::Nothing | FileAction::Sidebar | FileAction::PropsBody => return None,
        FileAction::PinSlot(_) => return None,
    })
}

fn field(app: &FilesApp, which: Focus) -> Spec {
    let label = match which {
        Focus::Search => "Поиск",
        Focus::Rename => "Новое имя",
        Focus::Name => "Имя файла",
        Focus::GoTo => "Перейти к папке",
        Focus::Tag => "Имя тега",
    };
    let role = if which == Focus::Search { Role::SearchField } else { Role::TextField };
    let text = app.field(which).map(|f| f.text().to_owned()).unwrap_or_default();
    Spec::called(role, label).value(text).focused(app.focus() == Some(which))
}

fn pick(p: PickAction) -> Spec {
    match p {
        PickAction::Cancel => Spec::named(Role::Button, "Отмена"),
        PickAction::Accept => Spec::named(Role::Button, "Выбрать"),
        PickAction::Filters => Spec::named(Role::Button, "Тип файлов"),
        PickAction::Filter(_) => Spec::new(Role::MenuItem),
        PickAction::Replace(yes) => Spec::named(Role::Button, if yes { "Заменить" } else { "Отмена" }),
        PickAction::NewFolder => Spec::named(Role::Button, "Новая папка"),
    }
}

fn view_name(v: View) -> &'static str {
    crate::ui::view_label(v)
}

/// A path's last part, or the path itself (`/`).
/// The name an item is shown by: a standard folder by its label
/// («Документы» for `~/Documents`), as the window draws it.
fn shown(app: &FilesApp, path: &std::path::Path) -> String {
    app.standard_label(path).map_or_else(|| name(path), str::to_owned)
}

fn name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{files_body, Body};
    use nova_app::{access::Act, slide::Plates, Theme};
    use nova_paint::Measure;
    use std::path::Path;

    struct M;
    impl Measure for M {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    /// A folder with two files and a subfolder, shown and laid out.
    fn window(dir: &Path) -> (FilesWindow, Vec<Prim>) {
        std::fs::create_dir_all(dir.join("Проекты")).unwrap();
        std::fs::write(dir.join("отчёт.txt"), "май").unwrap();
        std::fs::write(dir.join("план.md"), "#").unwrap();
        let mut w = FilesWindow::new(dir, std::sync::Arc::new(|| {}));
        w.app.set_view(View::List);
        w.app.go(dir);
        w.app.wait_idle();
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let mut plates = Plates::default();
        let Body { prims, mut hits, .. } = files_body(&mut w.app, &mut w.fields, (1100.0, 700.0), None, &theme, nova_app::Mode::Light, "", &[], &mut plates, &mut M);
        hits.reverse();
        w.hits = hits;
        (w, prims)
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-access-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_search_field_and_the_rows_are_there_by_name() {
        let dir = tmp("rows");
        let (w, prims) = window(&dir);
        let nodes = w.access_nodes(&prims);
        let find = |label: &str| nodes.iter().find(|n| n.label == label);
        let search = find("Поиск").expect("the search field");
        assert_eq!(search.role, Role::SearchField);
        assert_eq!(search.value.as_deref(), Some(""));
        for name in ["отчёт.txt", "план.md", "Проекты"] {
            let row = find(name).unwrap_or_else(|| panic!("row {name} in {:#?}", nodes.iter().map(|n| (&n.label, n.role)).collect::<Vec<_>>()));
            assert_eq!(row.role, Role::ListItem);
            // A click at its centre lands on the row.
            let (x, y) = row.centre();
            assert!(matches!(super::super::under(&w.hits, (x, y)).map(|h| &h.action), Some(FileAction::Item { .. })), "{name}");
        }
        assert!(find("Сортировка").is_some_and(|n| n.role == Role::Button), "an icon button by the table");
        assert!(nodes.iter().any(|n| n.role == Role::Tab && n.label == "Список" && n.selected), "the view shown is chosen: {:#?}", nodes.iter().map(|n| (&n.label, n.role, n.selected, n.rect)).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_client_types_into_the_search() {
        let dir = tmp("search");
        let (mut w, prims) = window(&dir);
        let search = w.access_nodes(&prims).into_iter().find(|n| n.label == "Поиск").unwrap();
        let mut cx = Cx::default();
        assert!(w.access_do(&mut cx, &search, &Act::SetValue("отчёт".into())));
        assert_eq!(w.app.query().text(), "отчёт");
        assert_eq!(w.app.focus(), Some(Focus::Search));
        assert!(cx.redraws());
        let row = w.access_nodes(&prims).into_iter().find(|n| n.label == "план.md").unwrap();
        assert!(!w.access_do(&mut cx, &row, &Act::Click), "a row is clicked at its centre by the toolkit");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
