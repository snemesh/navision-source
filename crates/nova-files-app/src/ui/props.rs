// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Свойства» as Finder's inspector, on frosted glass at the right of the
//! window: what the item is (for an item of the trash, where it was deleted
//! from and when), its size, dates, owner and disk in sections
//! that fold away, and the permissions as nine boxes (whose × what) that
//! change with a click, with the octal and `rwx` forms under them; a file
//! gets «Разрешить запуск», a folder «Применить к вложенным»; one file
//! «Открывать в программе» ([`super::open_with`]).

use super::thumb;
use super::{g, kind_name, when, FileAction, F};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::{ops::mode_text, FilesApp, Kind, PERMS};
use nova_paint::{Glass, Icon, PlateStyle, Tint};

const W: f32 = 340.0;
const LINE: f32 = 22.0;
const BOX: f32 = 18.0;
/// The top with the art and the name; a section's heading; the labels'
/// column; a permission column.
const TOP: f32 = 70.0;
const HEAD: f32 = 30.0;
const LABEL_W: f32 = 104.0;
const COL: f32 = 62.0;

/// A tick box: accent and a check when on, a hollow groove when off.
fn tick(f: &mut F, r: RectF, on: bool, live: bool) {
    let a = f.accent[1].with_alpha(if live { 1.0 } else { 0.45 });
    if on {
        f.plate("tick", r, PlateStyle::fill(6.0, a, a));
        f.icon(RectF::new(r.x + 3.0, r.y + 3.0, r.w - 6.0, r.h - 6.0), Icon::Check, nova_theme::Color::WHITE);
    } else {
        f.field_glass("tick", r, 6.0, false);
    }
}

/// One section of the inspector: which it is (`i`, for folding), its
/// heading, whether it is folded and its lines of `label: value`.
struct Section<'a> {
    i: usize,
    title: &'a str,
    folded: bool,
    rows: &'a [(&'a str, String)],
}

/// Draw section `s` at `x, y`, `w` wide: its heading (▾ open, ▸ folded)
/// and, open, its lines. Returns the height it took.
fn section(f: &mut F, (x, y, w): (f32, f32, f32), s: Section, m: &mut dyn Measure) -> f32 {
    let Section { i, title, folded, rows } = s;
    f.rule("props-rule", x + 4.0, y, w - 8.0);
    let head = RectF::new(x, y + 2.0, w, HEAD);
    f.icon(RectF::new(x + 6.0, head.y + (HEAD - 12.0) / 2.0, 12.0, 12.0), if folded { Icon::ChevronRight } else { Icon::ChevronDown }, f.text2());
    let hs = f.ts(13.0, 600, f.text1());
    f.line(x + 24.0, head.y, HEAD, title, hs);
    f.hit(head, FileAction::PropsSection(i));
    if folded {
        return 2.0 + HEAD;
    }
    let label = f.ts(12.0, 400, f.text2());
    let value = f.ts(12.0, 500, f.text1());
    let vx = x + LABEL_W;
    for (k, (name, v)) in rows.iter().enumerate() {
        let ly = head.y + HEAD + k as f32 * LINE;
        f.line(x + 24.0, ly, LINE, *name, label);
        f.line(vx, ly, LINE, m.ellipsize(v, x + w - 8.0 - vx, &value), value);
    }
    2.0 + HEAD + rows.len() as f32 * LINE + 6.0
}

/// «Свойства» as Finder's inspector: a panel at the right of the window
/// under the toolbar — the item's art, name, kind and size at the top, then
/// sections that fold away: «Основные», «Подробнее», «Общий доступ и права».
pub(super) fn props_panel(f: &mut F, app: &mut FilesApp, area: RectF, m: &mut dyn Measure) {
    let Some(p) = app.props().cloned() else { return };
    let size = app.props_size();
    let info = p.info.clone();
    let many = p.paths.len() > 1;
    let kind = if many { "Несколько объектов".to_owned() } else { p.entry.as_ref().map_or("Папка", kind_name).to_owned() };
    let mut basics: Vec<(&str, String)> = vec![("Тип", kind.clone()), ("Размер", size.clone())];
    // An item of the trash: where it was deleted from, not the trash's own folder.
    let deleted = info.as_ref().and_then(|i| i.as_ref().ok()).filter(|_| !many).and_then(|i| i.deleted_from.as_ref().map(|from| (from.clone(), i.deleted_at)));
    if let Some((from, at)) = &deleted {
        basics.push(("Откуда", app.tilde(from.parent().unwrap_or(from))));
        basics.push(("Удалён", when(*at, true)));
    } else if let Some(parent) = p.paths[0].parent() {
        basics.push(("Где", app.tilde(parent)));
    }
    let mut more: Vec<(&str, String)> = Vec::new();
    if let Some(Ok(i)) = &info {
        if !many {
            basics.extend([("Создан", when(i.created, true)), ("Изменён", when(i.modified, true))]);
            more.push(("Открыт", when(i.accessed, true)));
        }
        if let Some(l) = &i.link {
            more.push(("Ссылка на", l.display().to_string()));
        }
        more.extend([("Владелец", i.owner.clone()), ("Группа", i.group.clone())]);
        if let Some(d) = &i.device {
            more.push(("Диск", d.clone()));
        }
    }
    let file = p.entry.as_ref().is_some_and(|e| e.kind == Kind::File);
    // «Открывать в программе»: one file.
    let programs = file && !many;
    let extra = if p.is_dir() || file { 1.0 } else { 0.0 };
    let open = |i: usize, h: f32| 2.0 + HEAD + if p.folded[i] { 0.0 } else { h };
    let perms_h = LINE + 3.0 * (BOX + 10.0) + extra * (LINE + 6.0) + 18.0 + 8.0;
    let with_h = if programs { open(3, super::open_with::height(&p)) } else { 0.0 };
    let w = W.min(area.w - 24.0);
    let tags_h = super::props_tags::height(f, app, w - 16.0, m);
    let h = TOP + tags_h + open(0, basics.len() as f32 * LINE + 6.0) + if more.is_empty() { 0.0 } else { open(1, more.len() as f32 * LINE + 6.0) } + with_h + open(2, perms_h) + 8.0;
    let top = area.y + g::TOOL_BLOCK + 4.0;
    let r = RectF::new(area.x + area.w - w - 12.0, top, w, h.min(area.y + area.h - 12.0 - top));
    f.panel("props", r, 22.0);
    f.hit(r, FileAction::Nothing);
    // The top: the art, the name, what it is and how big.
    let title = match (&p.entry, many) {
        (_, true) => nova_words::count(p.paths.len(), nova_files::OBJECTS),
        (Some(e), false) => e.name.clone(),
        (None, false) => p.paths[0].file_name().map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned()),
    };
    if let Some(e) = &p.entry {
        thumb::art(f, app, e, r.x + 14.0, r.y + 14.0, 44.0);
    } else {
        f.glyph(RectF::new(r.x + 14.0, r.y + 14.0, 44.0, 44.0), Icon::Folder, f.text2(), 32.0);
    }
    let ns = f.ts(15.0, 600, f.text1());
    f.line(r.x + 68.0, r.y + 16.0, 20.0, m.ellipsize(&title, r.w - 68.0 - 52.0, &ns), ns);
    let ks = f.ts(12.0, 400, f.text2());
    f.line(r.x + 68.0, r.y + 36.0, 16.0, m.ellipsize(&format!("{kind} · {size}"), r.w - 68.0 - 52.0, &ks), ks);
    let x = RectF::new(r.x + r.w - 14.0 - 28.0, r.y + 14.0, 28.0, 28.0);
    f.liquid("propsx", x, &Glass::button(x.h, Tint::Clear, &f.ground()).pressed(f.press(&FileAction::CloseProps)));
    f.icon(RectF::new(x.x + 8.0, x.y + 8.0, 12.0, 12.0), Icon::Close, f.text1());
    f.hit(x, FileAction::CloseProps);
    // The sections scroll under the top when they are taller than the
    // panel (a short window): cut at its edges, the offset clamped.
    let body = RectF::new(r.x, r.y + TOP, r.w, (r.h - TOP).max(0.0));
    let scrolls = h > r.h + 0.5;
    app.props_scroll = if scrolls { app.props_scroll.clamp(0.0, h - r.h) } else { 0.0 };
    f.hit(body, FileAction::PropsBody);
    if scrolls {
        f.clip(Some(body));
    }
    let from = f.out.len();
    let (sx, sw) = (r.x + 8.0, r.w - 16.0);
    let mut y = r.y + TOP - app.props_scroll;
    super::props_tags::block(f, app, (sx, y, sw), m);
    y += tags_h;
    y += section(f, (sx, y, sw), Section { i: 0, title: "Основные", folded: p.folded[0], rows: &basics }, m);
    if !more.is_empty() {
        y += section(f, (sx, y, sw), Section { i: 1, title: "Подробнее", folded: p.folded[1], rows: &more }, m);
    }
    if programs {
        let folded = p.folded[3];
        y += section(f, (sx, y, sw), Section { i: 3, title: "Открывать в программе", folded, rows: &[] }, m);
        if !folded {
            super::open_with::body(f, &p, (sx, y - 6.0, sw), m);
            y += super::open_with::height(&p);
        }
    }
    let folded = p.folded[2];
    y += section(f, (sx, y, sw), Section { i: 2, title: "Общий доступ и права", folded, rows: &[] }, m);
    if !folded {
        perms(f, &p, file, (sx, y, sw), m);
    }
    if scrolls {
        f.scrolled(super::Part::Props, from, body, h - r.h);
        f.clip(None);
    }
}

/// «Общий доступ и права» under its heading at `y`: who, and three boxes
/// each (read, write, run), the octal and `rwx` forms, «Разрешить запуск»
/// for a file or «Применить к вложенным» for a folder, and a note.
fn perms(f: &mut F, p: &nova_files::Props, file: bool, (sx, y, sw): (f32, f32, f32), m: &mut dyn Measure) {
    let info = &p.info;
    let (mode, live, owner, group) = match info {
        Some(Ok(i)) => (Some(i.mode), i.mine, i.owner.clone(), i.group.clone()),
        _ => (None, false, String::new(), String::new()),
    };
    let y = y - 6.0;
    let small = f.ts(11.5, 400, f.text2());
    let value = f.ts(12.0, 500, f.text1());
    let cols = [sx + sw - 3.0 * COL, sx + sw - 2.0 * COL, sx + sw - COL];
    for (c, what) in ["Чтение", "Запись", "Запуск"].iter().enumerate() {
        f.line(cols[c], y, LINE, *what, small);
    }
    let mut ry = y + LINE;
    for (row, chunk) in PERMS.chunks(3).enumerate() {
        let who = match row {
            0 if live => format!("{owner} (вы)"),
            0 => owner.clone(),
            1 => format!("группа {group}"),
            _ => "все остальные".to_owned(),
        };
        f.line(sx + 24.0, ry, BOX, m.ellipsize(&who, cols[0] - sx - 32.0, &value), value);
        for (c, perm) in chunk.iter().enumerate() {
            let b = RectF::new(cols[c] + 10.0, ry, BOX, BOX);
            tick(f, b, mode.is_some_and(|m| m & perm.bit != 0), live);
            if live {
                f.hit(RectF::new(cols[c], ry - 4.0, COL, BOX + 8.0), FileAction::Perm(perm.bit));
            }
        }
        ry += BOX + 10.0;
    }
    if let Some(mode) = mode {
        let code = format!("{:04o} · {}", mode, mode_text(mode, p.is_dir()));
        let cs = nova_paint::TextStyle { mono: true, ..f.ts(11.5, 500, f.text2()) };
        f.line(sx + 24.0, ry - 4.0, 18.0, code, cs);
        ry += 18.0;
    }
    if file || p.is_dir() {
        let (on, text, action) = if file {
            (mode.is_some_and(|m| m & 0o111 != 0), "Разрешить запуск как программы", FileAction::PropsExec)
        } else {
            (p.recursive, "Применить к вложенным файлам и папкам", FileAction::PropsRecursive(!p.recursive))
        };
        let b = RectF::new(sx + 24.0, ry + 4.0, BOX, BOX);
        tick(f, b, on, live);
        f.line(b.x + BOX + 10.0, ry + 4.0, BOX, m.ellipsize(text, sx + sw - b.x - BOX - 14.0, &value), value);
        if live {
            f.hit(RectF::new(sx + 16.0, ry, sw - 24.0, BOX + 8.0), action);
        }
        ry += LINE + 6.0;
    }
    let note = match info {
        None => Some("Читаю сведения…".to_owned()),
        Some(Err(err)) => Some(format!("Не удалось прочитать: {err}")),
        Some(Ok(i)) if !i.mine => Some(format!("Права меняет только владелец ({})", i.owner)),
        Some(Ok(_)) => None,
    };
    if let Some(note) = note {
        f.line(sx + 24.0, ry, 18.0, m.ellipsize(&note, sw - 32.0, &small), small);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body, texts};
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn the_permissions_are_boxes_that_change_them() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-props-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("run.sh"), "echo").unwrap();
        fs::set_permissions(d.join("run.sh"), fs::Permissions::from_mode(0o644)).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.panes[0].select_only(0);
        app.open_props();
        app.wait_idle();
        let b = body(&mut app);
        let t = texts(&b.prims);
        assert!(t.contains(&"Общий доступ и права") && t.contains(&"Разрешить запуск как программы"));
        assert!(t.contains(&"Основные") && t.contains(&"Подробнее"), "Finder's sections");
        assert!(t.contains(&"0644 · -rw-r--r--"));
        let perms = b.hits.iter().filter(|h| matches!(h.action, FileAction::Perm(_))).count();
        assert_eq!(perms, 9, "my own file: every box can be clicked");
        assert!(b.hits.iter().any(|h| h.action == FileAction::CloseProps));
        assert!(b.hits.iter().any(|h| h.action == FileAction::PropsSection(0)), "a heading folds its section");
        let panel = b.hits.iter().find(|h| h.action == FileAction::Nothing).unwrap().rect;
        assert!(panel.x + panel.w > 1100.0 && panel.x > 600.0, "an inspector at the right: {panel:?}");
        app.fold_props(0);
        let b = body(&mut app);
        assert!(!texts(&b.prims).contains(&"Тип"), "folded away");
        assert!(texts(&b.prims).contains(&"Основные"), "its heading stays");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_short_window_scrolls_the_sections_to_the_permissions() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-props-short-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("run.sh"), "echo").unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.panes[0].select_only(0);
        app.open_props();
        app.wait_idle();
        let short = |app: &mut FilesApp| super::super::files_body(app, &mut Default::default(), (1000.0, 500.0), None, &super::super::tests::theme(), nova_app::Mode::Light, "", &[], &mut Default::default(), &mut super::super::tests::Mono);
        let b = short(&mut app);
        let body = b.hits.iter().find(|h| h.action == FileAction::PropsBody).map(|h| h.rect).expect("the wheel scrolls the sections");
        let boxes = |b: &super::super::Body| b.hits.iter().filter(|h| matches!(h.action, FileAction::Perm(_))).count();
        assert!(boxes(&b) < 9, "the permissions do not fit unscrolled");
        app.props_scroll = 10_000.0;
        let b = short(&mut app);
        assert!(app.props_scroll > 0.0 && app.props_scroll < 10_000.0, "clamped to what there is: {}", app.props_scroll);
        assert_eq!(boxes(&b), 9, "scrolled to the end, every box can be clicked");
        assert!(b.hits.iter().filter(|h| matches!(h.action, FileAction::Perm(_))).all(|h| h.rect.y >= body.y && h.rect.y + h.rect.h <= body.y + body.h + 0.5), "inside the panel");
        assert!(b.hits.iter().any(|h| h.action == FileAction::CloseProps), "the top stays");
        fs::remove_dir_all(d).unwrap();
    }
}
