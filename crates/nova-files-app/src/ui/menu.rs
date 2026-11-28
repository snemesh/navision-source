// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The context menu (`#fctx`) and its submenu on frosted glass
//! ([`nova_paint::Frost`]): the list under it blurred, groups of commands parted by
//! etched hairlines, each row a light icon, a label and its keys (or a
//! check mark, or a chevron for a submenu); the row under the pointer, and
//! the one whose submenu is open, lit by softer glass. Kept inside the
//! window: rows get lower when a long menu would not fit.

use super::{FileAction, F};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::{FilesApp, MenuItem, SortBy, Sub, TagMark, View};
use nova_paint::{accent, Icon};

const W: f32 = 290.0;
/// The widest a menu grows for a long label («Отменить переименование»).
const W_MAX: f32 = 400.0;
const SUB_W: f32 = 260.0;
const RADIUS: f32 = 18.0;
/// Rows are rounded concentric with the panel.
const ROW_RADIUS: f32 = RADIUS - PAD;
/// Around the rows, between rows, between groups (the hairline in its middle).
const PAD: f32 = 6.0;
const ROW_GAP: f32 = 1.0;
const GROUP_GAP: f32 = 11.0;
const ROW_MAX: f32 = 36.0;
const ROW_MIN: f32 = 26.0;
/// The icon's glyph, and where it and the label start in a row.
const ICON: f32 = 16.0;
const ICON_X: f32 = 12.0;
const LABEL_X: f32 = ICON_X + ICON + 12.0;

/// How a row looks.
#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Plain,
    /// «Спросить Nova»: the assistant's violet.
    Nova,
    Danger,
}

struct Look {
    icon: Icon,
    label: String,
    keys: Option<&'static str>,
    tone: Tone,
}

/// The words of menu item `item`, for screen readers and agents.
pub(crate) fn label(app: &FilesApp, item: MenuItem) -> String {
    look(app, item).label
}

fn look(app: &FilesApp, item: MenuItem) -> Look {
    let n = app.pane().selected_count();
    let dir = app.pane().selected().next().is_some_and(|e| e.is_dir());
    let plain = |icon, label: &str, keys| Look { icon, label: label.to_owned(), keys, tone: Tone::Plain };
    match item {
        MenuItem::Open => plain(if dir { Icon::Folder } else { Icon::File }, "Открыть", Some("Ctrl ↓")),
        MenuItem::QuickLook => plain(Icon::Eye, "Быстрый просмотр", Some("Space")),
        MenuItem::Terminal => plain(Icon::Terminal, "Открыть в терминале", None),
        MenuItem::Rename => plain(Icon::Edit, "Переименовать", Some("F2")),
        MenuItem::Duplicate => plain(Icon::Copy, "Дублировать", Some("Ctrl D")),
        MenuItem::Copy => plain(Icon::Copy, "Копировать", Some("Ctrl C")),
        MenuItem::Cut => plain(Icon::Copy, "Вырезать", Some("Ctrl X")),
        MenuItem::Paste => plain(Icon::Paperclip, "Вставить", Some("Ctrl V")),
        MenuItem::CopyPath => plain(Icon::Copy, "Скопировать путь", None),
        MenuItem::Compress => plain(Icon::Briefcase, "Сжать в ZIP", None),
        MenuItem::Extract => plain(Icon::Download, "Распаковать", None),
        MenuItem::Info => plain(Icon::Wrench, if n == 0 { "Свойства папки" } else { "Свойства и права" }, Some("Ctrl I")),
        MenuItem::Ask => Look { icon: Icon::Spark, label: if n > 1 { format!("Спросить Nova о {n} объектах") } else { "Спросить Nova".into() }, keys: None, tone: Tone::Nova },
        MenuItem::AskFolder => Look { icon: Icon::Spark, label: "Спросить Nova о папке".into(), keys: None, tone: Tone::Nova },
        MenuItem::Trash => Look { icon: Icon::Trash, label: "В корзину".into(), keys: Some("Ctrl ⌫"), tone: Tone::Danger },
        MenuItem::Restore => plain(Icon::Restore, "Вернуть", None),
        MenuItem::DeleteForever => Look { icon: Icon::Trash, label: "Удалить навсегда".into(), keys: Some("⇧ Del"), tone: Tone::Danger },
        MenuItem::EmptyTrash => Look { icon: Icon::Trash, label: "Очистить корзину".into(), keys: None, tone: Tone::Danger },
        MenuItem::Sub(Sub::New) => plain(Icon::Plus, "Создать", None),
        MenuItem::Sub(Sub::Sort) => plain(Icon::List, "Сортировать", None),
        MenuItem::NewFolder => plain(Icon::Folder, "Папку", Some("⇧ Ctrl N")),
        MenuItem::NewFile => plain(Icon::File, "Текстовый документ", None),
        MenuItem::Template(i) => {
            let name = app.templates().get(i).and_then(|t| t.file_stem()).map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            Look { icon: Icon::File, label: name, keys: None, tone: Tone::Plain }
        }
        MenuItem::NewFolderWith => plain(Icon::Folder, "Новая папка с объектами", None),
        MenuItem::SortBy(by) => plain(Icon::List, sort_name(by), None),
        MenuItem::SortDown(down) if matches!(app.pane().sort().by, SortBy::Created | SortBy::Modified) => {
            if down { plain(Icon::ChevronDown, "Сначала новые", None) } else { plain(Icon::ChevronUp, "Сначала старые", None) }
        }
        MenuItem::SortDown(false) => plain(Icon::ChevronUp, "По возрастанию", None),
        MenuItem::SortDown(true) => plain(Icon::ChevronDown, "По убыванию", None),
        MenuItem::Hidden => plain(Icon::Eye, "Показывать скрытые", Some("Ctrl H")),
        MenuItem::View(v) => plain(view_icon(v), view_label(v), None),
        MenuItem::Actions => plain(Icon::More, "Действия", None),
        MenuItem::Search => plain(Icon::Search, "Поиск", Some("Ctrl F")),
        MenuItem::Pin => plain(Icon::Plus, "Добавить в боковое меню", Some("Ctrl T")),
        MenuItem::Unpin(_) => plain(Icon::Close, "Убрать из бокового меню", None),
        MenuItem::ShowStandards => plain(Icon::Restore, "Вернуть стандартные папки", None),
        MenuItem::TagRow => plain(Icon::Tag, "Теги", None),
        MenuItem::Tag(n) => {
            let d = app.menu_circles().get(usize::from(n)).map(|d| d.name.clone()).unwrap_or_default();
            let what = if app.tag_mark(&d) == TagMark::All { "Снять тег" } else { "Добавить тег" };
            plain(Icon::Tag, &format!("{what} «{d}»"), None)
        }
        MenuItem::TagsMore => plain(Icon::Tag, "Теги…", None),
        MenuItem::TagRename => plain(Icon::Edit, "Переименовать", None),
        MenuItem::TagHues => plain(Icon::Tag, "Цвет тега", None),
        MenuItem::TagHue(h) => plain(Icon::Tag, h.map_or("Без цвета", nova_files::tags::Hue::name), None),
        MenuItem::TagHide => plain(Icon::Close, "Убрать из боковой панели", None),
        MenuItem::TagDelete => {
            let name = app.menu_tag().map(|d| d.name.clone()).unwrap_or_default();
            Look { icon: Icon::Trash, label: format!("Удалить тег «{name}»…"), keys: None, tone: Tone::Danger }
        }
        MenuItem::ShowTags => plain(Icon::Restore, "Вернуть все теги", None),
        MenuItem::Undo => Look { icon: Icon::Undo, label: app.undo_label().unwrap_or_else(|| "Отменить".into()), keys: Some("Ctrl Z"), tone: Tone::Plain },
    }
}

/// A view's icon, as the toolbar's segments have it.
fn view_icon(v: View) -> Icon {
    match v {
        View::Icons => Icon::Grid,
        View::List => Icon::List,
        View::Columns => Icon::Columns,
        View::Dual => Icon::Split,
    }
}

/// A view's name, in «»» and for the accessibility tree.
pub(crate) fn view_label(v: View) -> &'static str {
    match v {
        View::Icons => "Значки",
        View::List => "Список",
        View::Columns => "Колонки",
        View::Dual => "Две панели",
    }
}

pub(super) fn sort_name(by: SortBy) -> &'static str {
    match by {
        SortBy::Name => "По имени",
        SortBy::Modified => "По дате изменения",
        SortBy::Created => "По дате создания",
        SortBy::Size => "По размеру",
        SortBy::Kind => "По типу",
    }
}

/// Width of a menu of `groups`: `W`, wider when a label and its keys need
/// more room (up to `W_MAX`, then the label is cut).
fn width(f: &F, app: &FilesApp, groups: &[Vec<MenuItem>], m: &mut dyn Measure) -> f32 {
    let st = f.ts(14.0, 500, f.text1());
    let ks = f.ts(12.5, 500, f.text1());
    let need = groups.iter().flatten().map(|&item| {
        if item == MenuItem::TagRow {
            // The circles and the longest name one of them may say beside them.
            let longest = (0..app.menu_circles().len()).map(|i| m.text_width(&label(app, MenuItem::Tag(i as u8)), &ks)).fold(0.0, f32::max);
            return 2.0 * PAD + super::menu_tags::row_width(app.menu_circles().len()) + longest + 12.0;
        }
        let lk = look(app, item);
        let keys = lk.keys.map_or(16.0, |k| m.text_width(k, &ks));
        // A pixel to spare: a label exactly as wide as its room is cut.
        2.0 * PAD + LABEL_X + m.text_width(&lk.label, &st) + 10.0 + keys + 12.0 + 2.0
    });
    need.fold(W, f32::max).min(W_MAX)
}

/// Height of `groups` with rows `row` high.
fn height(groups: &[Vec<MenuItem>], row: f32) -> f32 {
    let rows: usize = groups.iter().map(Vec::len).sum();
    let gaps: usize = groups.iter().map(|g| g.len().saturating_sub(1)).sum();
    2.0 * PAD + rows as f32 * row + gaps as f32 * ROW_GAP + groups.len().saturating_sub(1) as f32 * GROUP_GAP
}

/// The tallest rows (up to 36) that let `groups` fit in `room`.
fn row_height(groups: &[Vec<MenuItem>], room: f32) -> f32 {
    let rows: usize = groups.iter().map(Vec::len).sum();
    let fixed = height(groups, 0.0);
    ((room - fixed) / rows.max(1) as f32).clamp(ROW_MIN, ROW_MAX)
}

pub(super) fn context_menu(f: &mut F, app: &FilesApp, area: RectF, m: &mut dyn Measure) {
    let Some(menu) = app.menu else { return };
    let groups = app.menu_groups();
    if groups.is_empty() {
        return;
    }
    let row = row_height(&groups, area.h - 16.0);
    let h = height(&groups, row);
    let w = width(f, app, &groups, m).min(area.w - 16.0);
    // At the pointer, kept inside the window.
    let x = menu.at.0.min(area.x + area.w - w - 8.0).max(area.x);
    let y = menu.at.1.min(area.y + area.h - h - 8.0).max(area.y);
    let r = RectF::new(x, y, w, h);
    let sub_row = panel(f, app, "fctx", r, &groups, row, menu.sub, m);
    if let (Some(sub), Some(at)) = (menu.sub, sub_row) {
        let items = vec![app.sub_items(sub)];
        let row = row_height(&items, area.h - 16.0);
        let sh = height(&items, row);
        // To the right of the menu, else to its left; level with its row.
        let sx = if r.x + r.w + 4.0 + SUB_W <= area.x + area.w { r.x + r.w + 4.0 } else { (r.x - 4.0 - SUB_W).max(area.x) };
        let sy = (at - PAD).min(area.y + area.h - sh - 8.0).max(area.y);
        panel(f, app, "fsub", RectF::new(sx, sy, SUB_W, sh), &items, row, None, m);
    }
}

/// One menu panel; returns the top of the row of submenu `open`, if drawn.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn panel(f: &mut F, app: &FilesApp, tag: &str, r: RectF, groups: &[Vec<MenuItem>], row: f32, open: Option<Sub>, m: &mut dyn Measure) -> Option<f32> {
    let glass = f.panel(tag, r, RADIUS);
    f.hit(r, FileAction::Nothing);
    let hot = app.menu.and_then(|m| m.hot);
    let mut open_at = None;
    let mut y = r.y + PAD;
    let (x, w) = (r.x + PAD, r.w - 2.0 * PAD);
    for (gi, group) in groups.iter().enumerate() {
        if gi > 0 {
            let rule = glass.rule(&format!("f-{tag}-rule{gi}"), x + ICON_X, y + (GROUP_GAP - ROW_GAP) / 2.0 - 1.0, w - 2.0 * ICON_X);
            f.out.extend(rule);
            y += GROUP_GAP - ROW_GAP;
        }
        for &item in group {
            let rr = RectF::new(x, y, w, row);
            if matches!(item, MenuItem::TagRow | MenuItem::TagHues) {
                super::menu_tags::circles(f, app, item, rr, hot, m);
                y += row + ROW_GAP;
                continue;
            }
            let lk = look(app, item);
            let opened = matches!(item, MenuItem::Sub(s) if open == Some(s));
            if opened {
                open_at = Some(rr.y);
            }
            if opened || hot == Some(item) {
                f.plate("mrow-lit", rr, glass.row(ROW_RADIUS));
            }
            // Nova's violet and danger's red: their light ends on dark glass.
            let fg = match lk.tone {
                Tone::Nova => accent::mark(f.theme.accent.focus_on, f.dark),
                Tone::Danger => accent::mark(f.theme.accent.danger_soft, f.dark),
                Tone::Plain => f.text2(),
            };
            f.icon(RectF::new(rr.x + ICON_X, rr.y + (row - ICON) / 2.0, ICON, ICON), lk.icon, fg);
            let st = f.ts(14.0, if lk.tone == Tone::Nova { 500 } else { 400 }, if lk.tone == Tone::Plain { f.text1() } else { fg });
            let lx = rr.x + LABEL_X;
            // What stands at the right end: a check, a chevron or the keys.
            let mut right = rr.x + rr.w - 12.0;
            if matches!(item, MenuItem::Sub(_)) {
                right -= 14.0;
                f.icon(RectF::new(right, rr.y + (row - 14.0) / 2.0, 14.0, 14.0), Icon::ChevRight, f.text2());
            } else if app.checked(item) {
                right -= 16.0;
                f.icon(RectF::new(right, rr.y + (row - 16.0) / 2.0, 16.0, 16.0), Icon::Check, f.accent[1]);
            } else if let Some(k) = lk.keys {
                let ks = f.ts(12.5, 500, f.text2().with_alpha(f.text2().a * 0.85));
                let kw = m.text_width(k, &ks);
                right -= kw;
                f.line(right, rr.y, row, k, ks);
            }
            f.line(lx, rr.y, row, m.ellipsize(&lk.label, (right - 10.0 - lx).max(0.0), &st), st);
            f.hit(rr, FileAction::Menu(item));
            y += row + ROW_GAP;
        }
    }
    open_at
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body, texts};
    use super::*;
    use std::fs;

    #[test]
    fn a_long_menu_fits_and_the_submenu_opens_beside_it() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-menu-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("folder")).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.open_menu(0, 0, (900.0, 600.0));
        let b = body(&mut app);
        let rows: Vec<RectF> = b.hits.iter().filter(|h| matches!(h.action, FileAction::Menu(_))).map(|h| h.rect).collect();
        assert!(rows.len() >= 12, "every command of a folder");
        assert!(rows.iter().all(|r| r.y >= 0.0 && r.y + r.h <= 700.0), "inside the window");
        assert!(texts(&b.prims).contains(&"Открыть в терминале"));
        app.open_folder_menu(0, (300.0, 200.0));
        app.menu_action(MenuItem::Sub(Sub::New));
        let b = body(&mut app);
        let t = texts(&b.prims);
        assert!(t.contains(&"Папку") && t.contains(&"Текстовый документ"), "the submenu is drawn");
        let new = b.hits.iter().find(|h| h.action == FileAction::Menu(MenuItem::NewFolder)).unwrap().rect;
        let create = b.hits.iter().find(|h| h.action == FileAction::Menu(MenuItem::Sub(Sub::New))).unwrap().rect;
        assert!(new.x > create.x + create.w, "beside the menu");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_long_label_widens_the_menu_instead_of_being_cut() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-menu-wide-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.txt"), "a").unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.panes[0].select_only(0);
        app.start_rename();
        app.insert("переименованный файл.txt");
        app.commit_rename();
        app.wait_idle();
        app.open_folder_menu(0, (300.0, 200.0));
        let b = body(&mut app);
        assert!(texts(&b.prims).contains(&"Отменить переименование"), "whole: {:?}", texts(&b.prims));
        let undo = b.hits.iter().find(|h| h.action == FileAction::Menu(MenuItem::Undo)).unwrap().rect;
        assert!(undo.w > W - 2.0 * PAD, "wider than the usual menu: {undo:?}");
        fs::remove_dir_all(d).unwrap();
    }
}
