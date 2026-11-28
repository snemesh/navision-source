// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The picker's footer, when Files picks for another app: «Новая папка»
//! where it writes, as a Mac's has it, the name to save under (`Имя`), the
//! filter in use and its menu, and on the right
//! «Отмена» and the main button in the accent, as the kit's dialogs end. A
//! save over an existing file asks there whether to replace it.

use super::field::Shown;
use super::{FileAction, F};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::{FilesApp, Focus, PickMode};
use nova_paint::button::{self, Button, Size};
use nova_paint::{Icon, Tint};

/// The label of the button that makes a folder.
const NEW_FOLDER: &str = "Новая папка";

/// The least width of the field for the name to save under.
const MIN_NAME: f32 = 120.0;
/// The footer's height.
pub const FOOTER: f32 = 64.0;
/// Room above the toolbar: the picker has no title bar of the compositor's.
pub const TOP: f32 = 12.0;

/// What the picker's controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickAction {
    Cancel,
    /// The main button.
    Accept,
    /// The filter button: its menu opens or closes.
    Filters,
    /// A filter of the menu.
    Filter(usize),
    /// The answer to "replace it?".
    Replace(bool),
    /// «Новая папка» in the folder shown, named, then gone into.
    NewFolder,
}

/// The footer along the bottom of the window, `r` its whole width.
pub(super) fn footer(f: &mut F, app: &mut FilesApp, r: RectF, m: &mut dyn Measure) {
    let Some(picker) = app.picker.clone() else { return };
    f.rule("pick-line", r.x, r.y, r.w);
    let y = r.y + (r.h - Size::L.height()) / 2.0;
    let ground = f.ground();

    // Right: «Отмена» and the main button, or the question about replacing.
    let replacing = picker.replace.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    let (main, main_action, cancel_action) = match &replacing {
        Some(_) => ("Заменить".to_owned(), PickAction::Replace(true), PickAction::Replace(false)),
        None => (picker.accept_label(), PickAction::Accept, PickAction::Cancel),
    };
    let accent = f.accent[1];
    let enabled = replacing.is_some() || app.can_accept();
    let buttons = [
        Button::new("Отмена", Size::L).pressed(f.press(&FileAction::Pick(cancel_action))),
        Button::new(&main, Size::L).tint(Tint::Accent(accent)).disabled(!enabled).pressed(f.press(&FileAction::Pick(main_action))),
    ];
    let id = f.id("pick-buttons");
    let rects = button::row(f.out, &id, r.x + r.w - 16.0, y, &buttons, &ground, m);
    f.hit(rects[0], FileAction::Pick(cancel_action));
    if enabled {
        f.hit(rects[1], FileAction::Pick(main_action));
    }
    // Where the left side ends: nothing of it lies under «Отмена».
    let end = rects[0].x - 16.0;
    let room = end - (r.x + 16.0);

    let mut x = r.x + 16.0;
    if let Some(name) = replacing {
        let st = f.ts(13.0, 500, f.text1());
        let text = m.ellipsize(&format!("«{name}» уже есть. Заменить его?"), room, &st);
        f.line(x, r.y, r.h, text, st);
        return;
    }
    let saves = picker.mode == PickMode::Save;
    let label = f.ts(13.0, 500, f.text2());
    let label_w = m.text_width("Имя", &label) + 10.0;
    // Far left: «Новая папка», where the picker writes into a folder. In a
    // narrow window it is its plus alone, and goes where even that would
    // leave the name's field less than its least width (#959).
    if picker.makes_folders() && !app.pane().is_virtual() {
        let action = FileAction::Pick(PickAction::NewFolder);
        let needs = if saves { MIN_NAME } else { 0.0 };
        let full = Button::new(NEW_FOLDER, Size::M).icon(Icon::Plus).pressed(f.press(&action));
        let plus = Button::new("", Size::M).icon(Icon::Plus).pressed(f.press(&action));
        if let Some(b) = [full, plus].into_iter().find(|b| x + b.width(m) + 16.0 + needs <= end) {
            let id = f.id("pick-new-folder");
            let br = b.draw(f.out, &id, x, r.y + (r.h - Size::M.height()) / 2.0, &ground, m);
            f.hit(br, action);
            x += br.w + 16.0;
        }
    }
    // Left: the name to save under; its word «Имя» only where the field keeps its least width beside it.
    if saves {
        if x + label_w + MIN_NAME <= end {
            f.line(x, r.y, r.h, "Имя", label);
            x += label_w;
        }
        let filters_w = if picker.filters.len() > 1 { 200.0 } else { 0.0 };
        let w = (end - x - filters_w).clamp(MIN_NAME, 300.0).min((end - x).max(0.0));
        let field = RectF::new(x, r.y + (r.h - 36.0) / 2.0, w, 36.0);
        let focused = app.focus() == Some(Focus::Name);
        f.field_glass("pick-name", field, 18.0, focused);
        let st = f.ts(13.0, 400, f.text1());
        if let Some(name) = app.save_name() {
            let shown = Shown::new(name, if focused { f.preedit } else { "" }, &st, m);
            shown.draw(f, Focus::Name, RectF::new(field.x + 14.0, field.y, field.w - 28.0, field.h), st, focused);
        }
        if focused {
            f.field = Some(field);
        }
        f.hit(field, FileAction::Field(Focus::Name));
        x += w + 12.0;
    }
    // The filter in use, a menu of them when there are several.
    if picker.filters.len() > 1 {
        let name = picker.filters.get(picker.filter).map(|(n, _)| n.as_str()).unwrap_or_default();
        let max = (end - x).max(0.0);
        let label = m.ellipsize(name, (max - 2.0 * Size::M.pad() - 22.0).max(0.0), &f.ts(13.0, 600, f.text1()));
        if max < 80.0 {
            return;
        }
        let b = Button::new(&label, Size::M).pressed(f.press(&FileAction::Pick(PickAction::Filters)));
        let by = r.y + (r.h - Size::M.height()) / 2.0;
        let w = b.width(m) + 20.0;
        let br = RectF::new(x, by, w, Size::M.height());
        // The chevron sits in the room the button keeps on its right.
        f.liquid("pick-filter", br, &b.glass(&ground));
        let st = f.ts(13.0, 600, f.text1());
        f.line(br.x + Size::M.pad(), br.y, br.h, label, st);
        f.icon(RectF::new(br.x + br.w - Size::M.pad() - 12.0, br.y + (br.h - 12.0) / 2.0, 12.0, 12.0), Icon::ChevronDown, f.text2());
        f.hit(br, FileAction::Pick(PickAction::Filters));
        if picker.filter_menu {
            filter_menu(f, &picker.filters, picker.filter, br, m);
        }
    }
}

/// The filters over the filter button, the one in use ticked.
fn filter_menu(f: &mut F, filters: &[(String, Vec<String>)], current: usize, button: RectF, m: &mut dyn Measure) {
    let st = f.ts(13.0, 400, f.text1());
    let row_h = 34.0;
    let w = filters.iter().map(|(n, _)| m.text_width(n, &st)).fold(0.0, f32::max).clamp(140.0, 360.0) + 12.0 + 22.0 + 12.0 + 12.0;
    let h = 12.0 + filters.len() as f32 * row_h;
    let r = RectF::new(button.x, (button.y - 8.0 - h).max(8.0), w, h);
    f.panel("pick-menu", r, 18.0);
    f.hit(r, FileAction::Nothing);
    for (i, (name, _)) in filters.iter().enumerate() {
        let row = RectF::new(r.x + 6.0, r.y + 6.0 + i as f32 * row_h, r.w - 12.0, row_h);
        if i == current {
            f.lit("pick-menu-on", row, 12.0);
            f.icon(RectF::new(row.x + 10.0, row.y + (row_h - 14.0) / 2.0, 14.0, 14.0), Icon::Check, f.accent[1]);
        }
        let name = m.ellipsize(name, row.w - 46.0, &st);
        f.line(row.x + 34.0, row.y, row_h, name, st);
        f.hit(row, FileAction::Pick(PickAction::Filter(i)));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body, texts};
    use super::*;
    use nova_files::Picker;

    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-picker-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Pictures")).unwrap();
        std::fs::write(d.join("photo.png"), "").unwrap();
        std::fs::write(d.join("notes.txt"), "").unwrap();
        d
    }

    fn picking(name: &str, picker: Picker) -> (std::path::PathBuf, FilesApp) {
        let d = folder(name);
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.start_picking(picker, Some("report.txt"));
        (d, app)
    }

    #[test]
    fn open_ends_with_cancel_and_the_main_button() {
        let filters = vec![("Изображения".into(), vec!["*.png".into()]), ("Все файлы".into(), vec![])];
        let (d, mut app) = picking("open", Picker { filters, title: "Открыть файл".into(), ..Picker::default() });
        let b = body(&mut app);
        let t = texts(&b.prims);
        assert!(t.contains(&"Отмена") && t.contains(&"Открыть") && t.contains(&"Изображения"), "{t:?}");
        assert!(t.contains(&"Открыть файл"), "the app's title in the toolbar");
        assert!(!t.contains(&"Корзина") && !t.contains(&"Фиолетовый"), "no trash or tags to pick from");
        assert!(b.hits.iter().any(|h| h.action == FileAction::Pick(PickAction::Cancel)));
        assert!(!b.hits.iter().any(|h| h.action == FileAction::Pick(PickAction::Accept)), "nothing selected: the main button is dead");
        assert!(!b.hits.iter().any(|h| matches!(h.action, FileAction::SetView(nova_files::View::Dual) | FileAction::AskFolder)));
        let items: Vec<_> = b.hits.iter().filter_map(|h| if let FileAction::Item { path, .. } = &h.action { Some(path.file_name().unwrap().to_string_lossy().into_owned()) } else { None }).collect();
        assert_eq!(items, ["Pictures", "photo.png"], "the filter hides the text file");
        let first = app.panes[0].position("photo.png").unwrap();
        app.click(0, first, nova_files::Mods::default());
        let b = body(&mut app);
        let main = b.hits.iter().find(|h| h.action == FileAction::Pick(PickAction::Accept)).expect("a file selected: the main button works");
        let cancel = b.hits.iter().find(|h| h.action == FileAction::Pick(PickAction::Cancel)).unwrap();
        assert!(main.rect.x > cancel.rect.x && main.rect.x + main.rect.w <= 1200.0 - 16.0 + 0.5, "the main button last, at the right");
        assert!(main.rect.y > 700.0 - FOOTER, "in the footer");

        app.picker.as_mut().unwrap().filter_menu = true;
        let b = body(&mut app);
        assert!(b.hits.iter().any(|h| h.action == FileAction::Pick(PickAction::Filter(1))), "the menu offers every filter");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_picker_that_writes_has_a_new_folder_button_at_the_far_left() {
        let (d, mut app) = picking("newdir", Picker { mode: PickMode::Save, ..Picker::default() });
        let b = body(&mut app);
        let new = b.hits.iter().find(|h| h.action == FileAction::Pick(PickAction::NewFolder)).expect("«Новая папка» in the footer");
        let name = b.hits.iter().find(|h| h.action == FileAction::Field(Focus::Name)).unwrap();
        let cancel = b.hits.iter().find(|h| h.action == FileAction::Pick(PickAction::Cancel)).unwrap();
        assert!(new.rect.x < 20.0 && new.rect.x + new.rect.w < name.rect.x, "left of the name: {:?} {:?}", new.rect, name.rect);
        assert!(name.rect.x + name.rect.w < cancel.rect.x, "the name still fits before the buttons");
        assert!(texts(&b.prims).contains(&"Новая папка"));
        let (d2, mut open) = picking("newdir-open", Picker::default());
        let b = body(&mut open);
        assert!(!b.hits.iter().any(|h| h.action == FileAction::Pick(PickAction::NewFolder)), "opening files makes no folders, as on a Mac");
        std::fs::remove_dir_all(d).unwrap();
        std::fs::remove_dir_all(d2).unwrap();
    }

    /// #959: in a tile 380 px wide the name's field lay 22 px under «Отмена».
    #[test]
    fn a_narrow_save_keeps_the_name_clear_of_the_buttons() {
        let filters = vec![("Изображения".into(), vec!["*.png".into()]), ("Все файлы".into(), vec![])];
        for (n, filters) in [vec![], filters].into_iter().enumerate() {
            let (d, mut app) = picking(&format!("narrow-{n}"), Picker { mode: PickMode::Save, filters, ..Picker::default() });
            for wide in [380.0, 480.0, 640.0, 900.0] {
                let b = super::super::tests::body_at(&mut app, (wide, 700.0));
                let cancel = b.hits.iter().find(|h| h.action == FileAction::Pick(PickAction::Cancel)).unwrap().rect;
                let name = b.hits.iter().find(|h| h.action == FileAction::Field(Focus::Name)).expect("the name is always there").rect;
                assert!(name.x >= 16.0 && name.x + name.w <= cancel.x, "the name at {wide} px: {name:?}, «Отмена» {cancel:?}");
                for h in b.hits.iter().filter(|h| matches!(h.action, FileAction::Pick(PickAction::NewFolder | PickAction::Filters))) {
                    assert!(h.rect.x + h.rect.w <= name.x || h.rect.x >= name.x + name.w, "{:?} on the name at {wide} px", h.action);
                    assert!(h.rect.x + h.rect.w <= cancel.x, "{:?} under «Отмена» at {wide} px", h.action);
                }
            }
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn save_has_the_name_and_asks_about_replacing() {
        let (d, mut app) = picking("save", Picker { mode: PickMode::Save, ..Picker::default() });
        let b = body(&mut app);
        let t = texts(&b.prims);
        assert!(t.contains(&"Имя") && t.contains(&"report.txt") && t.contains(&"Сохранить"), "{t:?}");
        assert!(b.field.is_some(), "the name field has the keys");
        assert!(b.hits.iter().any(|h| h.action == FileAction::Field(Focus::Name)));
        app.set_save_name("notes.txt");
        app.accept();
        let b = body(&mut app);
        let t = texts(&b.prims);
        assert!(t.contains(&"«notes.txt» уже есть. Заменить его?") && t.contains(&"Заменить"), "{t:?}");
        assert!(b.hits.iter().any(|h| h.action == FileAction::Pick(PickAction::Replace(true))));
        std::fs::remove_dir_all(d).unwrap();
    }
}
