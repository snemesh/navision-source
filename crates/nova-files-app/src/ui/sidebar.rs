// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar on a glass panel of its own, laid out as Finder's and as
//! the sidebar of Settings: «Избранное» with the standard folders among
//! them and the folders pinned there after them, «Места» and «Теги» under
//! headings that fold them away, and at its foot the disk of the shown
//! folder — free of total, with a bar. Between the pinned rows lie the
//! slots a dragged folder is dropped into to be pinned there.

use super::entry::folder_icon;
use super::{g, FileAction, F};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::{FilesApp, Focus, PickMode, Place, SidebarKey, TagFor};
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;
use std::path::PathBuf;

/// The disk's block at the foot of the panel.
const DISK_H: f32 = 58.0;
/// The rows' inset inside the panel, and their icon's and name's inside a row.
const PAD: f32 = 8.0;
const ROW_ICON: f32 = 8.0;
const ROW_TEXT: f32 = 34.0;

/// The sidebar's column `r`: a glass panel [`g::INSET`] inside it on every
/// side, its corners concentric with the window's.
pub(super) fn sidebar(f: &mut F, app: &mut FilesApp, r: RectF, m: &mut dyn Measure) {
    let i = g::INSET;
    let panel = RectF::new(r.x + i, r.y + i, r.w - 2.0 * i, r.h - 2.0 * i);
    f.sheet("side", panel, f.theme.radius.outer - i, false);
    let end = places(f, app, panel, m);
    disk(f, app, panel, end, m);
}

impl F<'_> {
    /// The sidebar's icons: all in the accent, as Finder's.
    fn side_ink(&self) -> Color {
        if self.dark { self.accent[0] } else { self.accent[1] }
    }

    /// The chosen row: lit with the accent, as in Settings.
    fn side_on(&mut self, rect: RectF) {
        let fill = self.accent[1].with_alpha(if self.dark { 0.34 } else { 0.16 });
        self.plate("side-on", rect, PlateStyle::fill(ROW_RADIUS, fill, fill));
    }
}

/// Finder's sections, by the index `FilesApp::fold` takes.
const FAVOURITES: usize = 0;
const PLACES: usize = 1;
const TAGS_SECTION: usize = 2;
/// A section heading's height, the rows' corners (concentric with the
/// panel's) and the gap between rows.
const HEAD: f32 = 26.0;
const ROW_RADIUS: f32 = 10.0;
const ROW_GAP: f32 = 2.0;
/// How tall the band between two rows is that pins a folder dropped on it.
const SLOT: f32 = 10.0;

/// The standard folders Finder shows among the favourites (by their icon
/// tag): not the templates or the public folder.
fn favourite(icon: &str) -> Option<Icon> {
    (!matches!(icon, "copy" | "globe")).then(|| folder_icon(icon))
}

/// One line of the sidebar, top to bottom.
enum Line {
    /// A section's heading, open or folded.
    Head { section: usize, text: &'static str, folded: bool },
    /// A row that goes where it names; `dim`: a pinned folder that is
    /// not there any more.
    Row { name: String, icon: Icon, on: bool, action: FileAction, dim: bool },
    /// Where a folder dropped is pinned: before pin `at`, at the top
    /// edge of the line after it (no height of its own).
    Slot { at: usize },
    /// A tag's row: its dot's colour (none: a ring), and its name in a
    /// field while it is renamed.
    Tag { name: String, color: Option<u32>, on: bool, renaming: bool },
    /// The room between two sections.
    Gap,
}

impl Line {
    fn height(&self) -> f32 {
        match self {
            Line::Head { .. } => HEAD,
            Line::Row { .. } | Line::Tag { .. } => g::SIDE_ROW + ROW_GAP,
            Line::Gap => 6.0,
            Line::Slot { .. } => 0.0,
        }
    }
}

/// Finder's sidebar: «Избранное» (Недавние, home, projects and the
/// standard folders), «Места» and «Теги», each under a heading that folds
/// it away; a row each that goes where it names.
fn lines(app: &FilesApp) -> Vec<Line> {
    let key = app.sidebar_key();
    let mut out = Vec::new();
    let head = |out: &mut Vec<Line>, section: usize, text: &'static str| {
        let folded = app.folded(section);
        out.push(Line::Head { section, text, folded });
        !folded
    };
    let row = |name: &str, icon: Icon, on: bool, action: FileAction| Line::Row { name: name.to_owned(), icon, on, action, dim: false };
    let home = app.home.clone();
    let on_path = |p: &PathBuf| key == SidebarKey::Path(p.clone());
    // A picker picks files that are there: from Недавние only to open them,
    // never from the trash or a tag.
    let picker = app.picker.as_ref().map(|p| p.mode);
    if head(&mut out, FAVOURITES, "Избранное") {
        if matches!(picker, None | Some(PickMode::Open)) {
            out.push(row("Недавние", Icon::Clock, key == SidebarKey::Recent, FileAction::GoPlace(Place::Recent)));
        }
        out.push(row(&app.folder_name(&home), Icon::Home, on_path(&home), FileAction::GoPath(home.clone())));
        if let Some(projects) = app.projects_dir() {
            out.push(row("projects", Icon::Code, on_path(&projects), FileAction::GoPath(projects.clone())));
        }
        if app.xdg_dirs().is_empty() && app.places_ready() {
            out.push(row("Стандартные папки", Icon::Plus, false, FileAction::MakeXdgDirs));
        }
        for (name, icon, path) in app.shown_standards() {
            if let Some(icon) = favourite(icon) {
                out.push(row(&name, icon, on_path(&path), FileAction::GoPath(path.clone())));
            }
        }
        for (at, pin) in app.pins().iter().enumerate() {
            out.push(Line::Slot { at });
            let action = FileAction::GoPath(pin.path.clone());
            out.push(Line::Row { name: pin.name(), icon: Icon::Folder, on: on_path(&pin.path), action, dim: !pin.present });
        }
        out.push(Line::Slot { at: app.pins().len() });
    }
    out.push(Line::Gap);
    if head(&mut out, PLACES, "Места") {
        let root = PathBuf::from("/");
        out.push(row("Компьютер", Icon::Monitor, on_path(&root), FileAction::GoPath(root.clone())));
        for d in app.disks() {
            out.push(row(&d.name, if d.removable { Icon::Usb } else { Icon::Hdd }, on_path(&d.path), FileAction::GoPath(d.path.clone())));
        }
        if picker.is_none() {
            out.push(row("Корзина", Icon::Trash, key == SidebarKey::Trash, FileAction::GoPlace(Place::Trash)));
        }
    }
    if picker.is_some() {
        return out;
    }
    out.push(Line::Gap);
    if head(&mut out, TAGS_SECTION, "Теги") {
        let renamed = match app.tag_field_for() {
            Some(TagFor::Rename(name)) => Some(name.clone()),
            _ => None,
        };
        for d in app.tag_catalog().shown() {
            let on = key == SidebarKey::Tag(d.name.clone());
            let renaming = renamed.as_deref() == Some(d.name.as_str());
            out.push(Line::Tag { name: d.name.clone(), color: d.hue.map(nova_files::tags::Hue::rgb), on, renaming });
        }
    }
    out
}

/// The sidebar's lines in `panel`, scrolled by `app.side_scroll` when
/// they are taller than the panel (a short window, the picker in a tile):
/// cut at the panel's edges, the offset clamped to what there is to
/// show. Returns where the lines end unscrolled, for the disk below them.
fn places(f: &mut F, app: &mut FilesApp, panel: RectF, m: &mut dyn Measure) -> f32 {
    let lines = lines(app);
    let top = panel.y + 4.0;
    let total: f32 = lines.iter().map(Line::height).sum();
    let view = RectF::new(panel.x, top, panel.w, panel.y + panel.h - 4.0 - top);
    let scrolls = total > view.h;
    app.side_scroll = if scrolls { app.side_scroll.clamp(0.0, total - view.h) } else { 0.0 };
    // Under the rows: the wheel anywhere over the sidebar scrolls it.
    f.hit(view, FileAction::Sidebar);
    if scrolls {
        f.clip(Some(view));
    }
    let from = f.out.len();
    let x = panel.x + PAD;
    let w = panel.w - 2.0 * PAD;
    let mut y = top - app.side_scroll - if scrolls { app.side_over } else { 0.0 };
    // Only what shows (and what the window's viewer may scroll into
    // sight) is drawn; the clicks are cut to the view.
    let reach = nova_app::reach(view);
    for line in &lines {
        let h = line.height();
        if y + h < reach.y || y > reach.y + reach.h {
            y += h;
            continue;
        }
        match line {
            // A heading: its words over the rows' icons, the chevron at the
            // rows' right edge, quiet until it matters.
            Line::Head { section, text, folded } => {
                let st = f.ts(11.0, 600, f.text2());
                f.line(x + ROW_ICON, y + 4.0, HEAD - 4.0, *text, st);
                let chev = if *folded { Icon::ChevronRight } else { Icon::ChevronDown };
                f.icon(RectF::new(x + w - ROW_ICON - 10.0, y + 4.0 + (HEAD - 4.0 - 10.0) / 2.0, 10.0, 10.0), chev, f.text2().with_alpha(0.45));
                f.hit(RectF::new(x, y, w, HEAD), FileAction::Section(*section));
            }
            Line::Row { name, icon, on, action, dim } => {
                let rr = RectF::new(x, y, w, g::SIDE_ROW);
                if *on {
                    f.side_on(rr);
                }
                let fade = if *dim { 0.4 } else { 1.0 };
                let ink = f.side_ink();
                f.glyph(RectF::new(x + ROW_ICON, y, 18.0, g::SIDE_ROW), *icon, ink.with_alpha(ink.a * fade), 16.0);
                let text = f.text1();
                let st = f.ts(13.0, if *on { 500 } else { 400 }, text.with_alpha(text.a * fade));
                let name = m.ellipsize(name, w - ROW_TEXT - ROW_ICON, &st);
                f.line(x + ROW_TEXT, y, g::SIDE_ROW, name, st);
                f.hit(rr, action.clone());
            }
            Line::Tag { name, color, on, renaming } => {
                let rr = RectF::new(x, y, w, g::SIDE_ROW);
                if *on {
                    f.side_on(rr);
                }
                // `.tagdot`: 10 px, a hairline, centred where the rows' icons are.
                let dot = RectF::new(x + ROW_ICON + 4.0, y + (g::SIDE_ROW - 10.0) / 2.0, 10.0, 10.0);
                // The dot is named by its tag, wherever its row moves.
                let was = f.ids.item(Some(nova_paint::Ids::key(name)));
                tag_dot(f, dot, *color);
                f.ids.item(was);
                let st = f.ts(13.0, if *on { 500 } else { 400 }, f.text1());
                f.hit(rr, FileAction::Tag(name.clone()));
                if *renaming {
                    if let Some(field) = app.field(Focus::Tag) {
                        let shown = super::field::Shown::new(field, f.preedit, &st, m);
                        let max = w - ROW_TEXT - ROW_ICON;
                        let pill = super::field::name_pill(f, Focus::Tag, shown, (x + ROW_TEXT, y + (g::SIDE_ROW - 18.0) / 2.0), max, st);
                        f.hit(pill, FileAction::Field(Focus::Tag));
                    }
                } else {
                    let name = m.ellipsize(name, w - ROW_TEXT - ROW_ICON, &st);
                    f.line(x + ROW_TEXT, y, g::SIDE_ROW, name, st);
                }
            }
            Line::Gap => {}
            Line::Slot { .. } => {}
        }
        y += h;
    }
    // The slots last, over the rows' edges: a drop there pins, a drop on
    // the middle of a row goes into its folder. Clicks pass through them.
    let mut y = top - app.side_scroll - if scrolls { app.side_over } else { 0.0 };
    for line in &lines {
        if let Line::Slot { at } = line {
            f.hit(RectF::new(x, y - SLOT / 2.0, w, SLOT), FileAction::PinSlot(*at));
        }
        y += line.height();
    }
    if scrolls {
        f.scrolled(super::Part::Sidebar, from, view, total - view.h);
        f.clip(None);
    }
    top + total
}

/// A tag's dot in `r`: its colour with a hairline, or a ring for a tag
/// with none (Finder's plain tags).
pub(super) fn tag_dot(f: &mut F, r: RectF, color: Option<u32>) {
    let style = match color {
        Some(c) => PlateStyle { ring: Color::rgba(0.0, 0.0, 0.0, 0.1), ..PlateStyle::fill(r.w / 2.0, Color::hex(c), Color::hex(c)) },
        None => {
            let clear = Color::rgba(0.0, 0.0, 0.0, 0.0);
            PlateStyle { ring: f.text2().with_alpha(0.7), ring_w: 1.2, ..PlateStyle::fill(r.w / 2.0, clear, clear) }
        }
    };
    f.plate("tagdot", r, style);
}

/// The disk of the shown folder at the foot of `panel`, when the rows
/// (ending at `end`) leave room for it: free of total and a bar of what
/// is used, red when it is nearly full.
fn disk(f: &mut F, app: &mut FilesApp, panel: RectF, end: f32, m: &mut dyn Measure) {
    let Some(space) = app.disk().filter(|s| s.total > 0) else { return };
    // On the rows' edges: the icon where theirs are, the words where their names are.
    let d = RectF::new(panel.x + PAD + ROW_ICON, panel.y + panel.h - 12.0 - DISK_H, panel.w - 2.0 * (PAD + ROW_ICON), DISK_H);
    if d.y - 8.0 < end {
        return;
    }
    f.rule("side-disk", d.x, d.y, d.w);
    let x = d.x;
    let tx = panel.x + PAD + ROW_TEXT;
    f.glyph(RectF::new(x, d.y + 12.0, 18.0, 18.0), Icon::Hdd, f.text2(), 16.0);
    let st = f.ts(12.5, 500, f.text1());
    let free = format!("{} свободно", nova_words::size(space.free));
    f.line(tx, d.y + 12.0, 18.0, m.ellipsize(&free, d.x + d.w - tx, &st), st);
    let small = f.ts(11.0, 400, f.text2());
    let of = format!("из {} · занято {} %", nova_words::size(space.total), (space.used() * 100.0).round());
    f.line(tx, d.y + 30.0, 16.0, m.ellipsize(&of, d.x + d.w - tx, &small), small);
    // The bar: a groove, the used share filled in the accent.
    let bar = RectF::new(x, d.y + d.h - 4.0, d.w, 4.0);
    let groove = if f.dark { Color::WHITE.with_alpha(0.10) } else { f.p.edge.with_alpha(0.10) };
    f.plate("side-disk-bar", bar, PlateStyle::fill(2.0, groove, groove));
    let used = space.used();
    if used > 0.0 {
        let [a, b] = if used > FULL { f.theme.accent.danger_soft } else { f.accent };
        let fill = RectF::new(bar.x, bar.y, (bar.w * used).max(bar.h), bar.h);
        f.plate("side-disk-used", fill, PlateStyle { across: true, ..PlateStyle::fill(2.0, a, b) });
    }
}

/// Used beyond this share, the disk's bar turns red.
const FULL: f32 = 0.9;

#[cfg(test)]
mod tests {
    use super::super::tests::{body, texts, theme, Mono};
    use super::*;
    use crate::field::FieldViews;
    use nova_app::{slide::Plates, Prim};
    use nova_theme::Mode;

    #[test]
    fn a_sidebar_taller_than_the_window_scrolls_cut_at_the_panels_edges() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-side-scroll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        let short = |app: &mut FilesApp| super::super::files_body(app, &mut FieldViews::default(), (900.0, 300.0), None, &theme(), Mode::Light, "", &[], &mut Plates::default(), &mut Mono);
        short(&mut app);
        app.wait_idle();
        let panel = |b: &super::super::Body| b.hits.iter().find(|h| h.action == FileAction::Sidebar).map(|h| h.rect).expect("the sidebar takes the wheel");
        let gray = nova_files::tags::Hue::Gray.name().to_owned();
        let tag = |b: &super::super::Body| b.hits.iter().find(|h| h.action == FileAction::Tag(gray.clone())).map(|h| h.rect);
        let b = short(&mut app);
        let view = panel(&b);
        assert!(b.prims.iter().any(|p| matches!(p, Prim::Clip(Some(r)) if *r == view)), "the rows are cut at the panel's edges");
        assert!(b.hits.iter().filter(|h| matches!(h.action, FileAction::GoPath(_) | FileAction::GoPlace(_) | FileAction::Section(_))).all(|h| h.rect.y + h.rect.h <= view.y + view.h + 0.5), "no row can be clicked below the panel");
        assert!(tag(&b).is_none_or(|r| r.h < g::SIDE_ROW), "the last tag is cut or out of sight: {:?} in {view:?}", tag(&b));
        // Scrolled as far as it goes: the last tag shows, the offset clamped.
        app.side_scroll = 10_000.0;
        let b = short(&mut app);
        assert!(app.side_scroll < 10_000.0 && app.side_scroll > 0.0, "{}", app.side_scroll);
        let last = tag(&b).expect("the last tag in sight");
        assert!(last.y + last.h <= view.y + view.h + 0.5 && last.h == g::SIDE_ROW, "{last:?} in {view:?}");
        // A window tall enough: nothing to scroll, the disk at the foot.
        let b = body(&mut app);
        assert_eq!(app.side_scroll, 0.0);
        assert!(!b.prims.iter().any(|p| matches!(p, Prim::Clip(Some(r)) if *r == panel(&b))));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn pinned_folders_follow_the_standard_ones_with_slots_between_them() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for dir in ["Documents", "Счета", "Архив"] {
            std::fs::create_dir_all(d.join(dir)).unwrap();
        }
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.pin_paths(&[d.join("Счета"), d.join("Архив")], None);
        app.wait_idle();
        std::fs::remove_dir(d.join("Архив")).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        let b = body(&mut app);
        let row = |p: &std::path::Path| b.hits.iter().find(|h| h.action == FileAction::GoPath(p.to_owned())).map(|h| h.rect).unwrap();
        let (docs, bills, gone) = (row(&d.join("Documents")), row(&d.join("Счета")), row(&d.join("Архив")));
        assert!(docs.y < bills.y && bills.y < gone.y, "standard folders first, then the pins in order");
        assert!(texts(&b.prims).contains(&"Документы"), "a standard folder by its Russian name");
        let slots: Vec<(usize, RectF)> = b.hits.iter().filter_map(|h| if let FileAction::PinSlot(at) = h.action { Some((at, h.rect)) } else { None }).collect();
        assert_eq!(slots.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 2], "{slots:?}");
        let mid = |r: RectF| r.y + r.h / 2.0;
        assert!((mid(slots[1].1) - bills.y - g::SIDE_ROW - ROW_GAP).abs() < 0.5, "between the two pins");
        assert!(slots.iter().all(|(_, r)| r.h <= SLOT), "thin: a drop on a row goes into its folder");
        assert!(!app.pins()[1].present, "a pin whose folder is gone is still listed, greyed");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_sidebar_is_a_panel_with_the_disk_at_its_foot() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-sidebar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        body(&mut app);
        app.wait_idle();
        let b = body(&mut app);
        let plate = |tag: &str| b.prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id.starts_with(tag) => Some(*rect),
            _ => None,
        });
        let panel = plate("f-side-").expect("a glass panel of its own");
        assert!(panel.x > 0.0 && panel.w < g::SIDEBAR && panel.h > 600.0, "{panel:?}");
        assert!(texts(&b.prims).iter().any(|t| t.ends_with(" свободно")), "free space");
        assert!(texts(&b.prims).iter().any(|t| t.starts_with("из ") && t.contains("занято")), "of the total");
        let bar = plate("f-side-disk-bar-").expect("the bar");
        assert!(bar.y + bar.h < panel.y + panel.h && bar.x > panel.x, "inside the panel at its foot");
        if let Some(used) = plate("f-side-disk-used-") {
            assert!(used.w <= bar.w && used.x == bar.x);
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
