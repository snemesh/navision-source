// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The "Файлы" window body, laid out from the prototype's Finder CSS
//! (`.finder`, `.fside`, `.ftool`, `.figrid`, `.flist`, `.fcols`, `.fdual`,
//! `.fpath`, `#ql`, `#fctx`). The compositor draws the window frame and title
//! bar; this module fills the window's surface and returns what each region
//! does when clicked. Quick Look, the context menu and toasts are panels
//! inside the window.
//!
//! The parts are submodules: the sidebar (`sidebar`), the toolbar and path
//! bar (`bars`), the content views (`views`, `columns`) and the panels over them
//! (`overlay`: Quick Look and toasts, `menu`, `props` for «Свойства»,
//! `confirm` for questions), all of light glass from `look`; `field` draws the search and rename fields, `text` fits
//! text to widths, `rows` finds the rows on screen, `thumb` draws a file's thumbnail in
//! place of its icon and `entry` says what an entry is. This module holds what
//! they share: what regions do, the prototype geometry and the drawing
//! context with its CSS recipes.

mod bars;
mod columns;
mod clash;
mod confirm;
mod entry;
mod field;
mod fit;
mod list_cols;
mod look;
mod menu;
mod menu_tags;
mod office;
mod open_with;
mod overlay;
mod picker;
mod places;
mod props;
mod props_tags;
mod rows;
#[cfg(test)]
mod scale;
mod search_tags;
mod sidebar;
mod tag_dots;
mod text;
mod thumb;
mod views;

use crate::field::FieldViews;
use nova_app::{slide::Plates, Measure, Prim, Strip};
use nova_anim::RectF;
use nova_files::{Entry, FilesApp, Focus, MenuItem, Place, SortBy, View};
use nova_paint::{Glass, Icon, Ids, PlateStyle, Press, TextStyle, Thin};
use nova_theme::{Color, Mode, Palette, Theme};
use std::path::PathBuf;

use bars::{footer, toolbar};
use entry::{band_label, file_type, folder_icon};
use clash::clash_sheet;
use confirm::confirm_sheet;
use menu::context_menu;
pub(crate) use menu::{label as menu_label, view_label};
use overlay::{quick_look, toast};
use props::props_panel;
use sidebar::sidebar;
use columns::columns_view;
use views::{dual_view, icons_view, list_view};

pub use entry::{kind_name, modified, when};
pub use picker::PickAction;
pub use places::Places;

/// What a region of the Files window does.
#[derive(Debug, Clone, PartialEq)]
pub enum FileAction {
    GoPath(PathBuf),
    GoPlace(Place),
    /// A tag of the sidebar: a click shows its page, a right click its
    /// menu, files dropped on it get it.
    Tag(String),
    /// A tag the search offers for what is typed: the search narrows to it.
    SearchTag(String),
    /// A tag's chip in the search field: a click takes it away.
    DropSearchTag(String),
    /// A tag's ✕ in «Свойства»: it comes off what they are about.
    PropsUntag(String),
    /// Between rows of «Избранное»: a folder dropped here is pinned before
    /// pin `at` (only drops land here; clicks pass through).
    PinSlot(usize),
    MakeXdgDirs,
    Back,
    Forward,
    SetView(View),
    /// A text field: a press there puts the caret or selects in it.
    Field(Focus),
    /// The search field's ✕: the search ends.
    ClearSearch,
    AskFolder,
    /// An item of pane `pane` (click, double click, drag source; folders are
    /// also drop targets): its row when drawn and its path, which is what
    /// counts when the listing changed before the click arrived.
    Item { pane: usize, index: usize, path: PathBuf },
    /// Empty space of a pane: clears the selection, drop target for its
    /// folder; a band dragged from it selects the items it meets.
    Background { pane: usize },
    /// A list row past its name: a click selects the item, a band may be
    /// dragged from it, as from the empty space.
    Blank { pane: usize, index: usize, path: PathBuf },
    Up { pane: usize },
    Crumb { pane: usize, path: PathBuf },
    /// Columns view row: the folder the column shows and the item name.
    Column { dir: PathBuf, name: String },
    Menu(MenuItem),
    /// The toolbar's «⋯» (Finder's action menu): the selection's
    /// commands, or the folder's.
    ActionMenu,
    /// The toolbar's «»»: a menu of what did not fit it.
    Overflow(nova_files::Tucked),
    /// The toolbar's sort button: the orders and hidden files.
    SortMenu,
    /// A heading of the sidebar: folds its section away or opens it.
    Section(usize),
    /// A heading of «Свойства»: folds its section away or opens it.
    PropsSection(usize),
    /// A list column head: order by it.
    SortBy(SortBy),
    /// The path bar outside its crumbs: type an address.
    GoTo,
    /// A permission box of «Свойства».
    Perm(u32),
    PropsExec,
    PropsRecursive(bool),
    /// «Открывать в программе»: the pop-up of programs opens or closes.
    Programs,
    /// A program of that list opens the file from now on.
    Program(usize),
    /// «Для всех файлов этого типа»: every such file opens with the file's program.
    ProgramForAll,
    CloseProps,
    /// The answer to the question on screen.
    Answer(bool),
    /// The answer to a job's question about a taken name; None ticks «Для всех».
    Clash(Option<nova_files::ops::Choice>),
    CloseQuickLook,
    /// The picker's controls (picking for another app).
    Pick(PickAction),
    /// Swallows clicks (overlay panels).
    Nothing,
    /// The sidebar under its rows: the wheel there scrolls it.
    Sidebar,
    /// «Свойства» under their sections: the wheel there scrolls them.
    PropsBody,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileHit {
    pub rect: RectF,
    pub action: FileAction,
    /// In the icon grid the caption can be wider than the thumbnail.
    label: Option<RectF>,
}

impl FileHit {
    pub fn contains(&self, pos: (f32, f32)) -> bool {
        self.rect.contains(pos) || self.label.is_some_and(|r| r.contains(pos))
    }
}

/// How much higher the title strip is than the toolbar in it, when the
/// window takes it ([`nova_app::Config::strip`]): the toolbar row with
/// [`g::INSET`] above and under it, as without the strip.
const STRIP_PAD: f32 = 2.0 * g::INSET;
/// The title strip's height, logical px.
pub const STRIP: u32 = (g::TOOL_H + STRIP_PAD) as u32;

/// The window's grid (logical px, steps of 4): everything lines up on a
/// few edges — the sidebar panel 8 px inside the window, the toolbar, the
/// views and the footer between one left and one right edge of the main
/// area, the footer's foot level with the panel's.
mod g {
    /// The sidebar panel's distance from the window's edges, and the gap
    /// between it and the main area's edge.
    pub const INSET: f32 = 8.0;
    /// The sidebar's column: the panel and the insets on both its sides.
    pub const SIDEBAR: f32 = 212.0;
    /// The main area's margin at the window's right edge (and at its left
    /// when there is no sidebar).
    pub const GUTTER: f32 = 12.0;
    pub const SIDE_ROW: f32 = 28.0;
    pub const TOOL_H: f32 = 36.0;
    /// The toolbar row with 8 px above and under it: where the views start.
    pub const TOOL_BLOCK: f32 = TOOL_H + 2.0 * INSET;
    /// The footer under the views (the path and the status in one row)
    /// and the inset under it.
    pub const FOOT: f32 = 32.0;
    pub const FOOT_BLOCK: f32 = FOOT + INSET;
    pub const CELL_MIN: f32 = 112.0;
    pub const CELL_GAP: f32 = 4.0;
    pub const ICON: f32 = 56.0;
    pub const LIST_ROW: f32 = 30.0;
    pub const COL_W: f32 = 220.0;
    pub const PREVIEW_W: f32 = 260.0;
    pub const ROW36: f32 = 36.0;
}

/// Drawing context with the prototype's CSS recipes.
struct F<'a> {
    out: &'a mut Vec<Prim>,
    hits: &'a mut Vec<FileHit>,
    p: &'a Palette,
    /// The tokens, for what the palette does not hold (glass as the user
    /// set it, Nova's and danger's colours).
    theme: &'a Theme,
    dark: bool,
    /// The user's accent, light end and deep end: selection, carets, the main button.
    accent: [Color; 2],
    /// Names the plates and shadows the same from frame to frame.
    ids: Ids,
    /// Text the input method is composing for the focused field.
    preedit: &'a str,
    /// Where the focused text field (search or rename) was drawn.
    field: Option<RectF>,
    /// The fields as drawn, for the pointer.
    views: &'a mut FieldViews,
    /// Glass buttons held down or springing back.
    pressed: &'a [(FileAction, Press)],
    /// The segments' plates where they are on their way to a new choice.
    plates: &'a mut Plates<&'static str>,
    /// The standard folders and the symbols on their art.
    special: Vec<(PathBuf, Icon)>,
    /// The tags' colours (a tagged folder takes one, dots before names).
    catalog: nova_files::tags::Catalog,
    /// Where the search field was drawn: the tags it offers open under it.
    search_at: Option<RectF>,
    /// The scrolled view being drawn ([`F::clip`]): what is drawn is cut to
    /// it, and so are the hits.
    clip: Option<RectF>,
    /// Where the panes' items lie, for a band dragged over them.
    places: Vec<Places>,
    /// The other parts the window's viewer may scroll.
    scrolled: Vec<Scrolled>,
}

/// A part the window's viewer may scroll itself besides the panes' items
/// ([`Places`]): the sidebar, «Свойства», the current column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The current folder's column of «Колонки», under pane 0's scroll.
    Column,
    Sidebar,
    Props,
}

/// A scrolled part as last laid out: the body's prims it was drawn as
/// (between its view's clip and its end), seen through `view`, scrolling
/// `max` at most — what the window tells its viewer (`Hint::Scroll`).
#[derive(Debug, Clone, Copy)]
pub struct Scrolled {
    pub part: Part,
    pub prims: (u32, u32),
    pub view: RectF,
    pub max: f32,
}

// What every app's context draws with: the names, plates, text and icons.
nova_paint::draw_kit!(F<'_>: core, text);

impl F<'_> {
    /// The part `part` was drawn as the prims from `from` on, up to now.
    fn scrolled(&mut self, part: Part, from: usize, view: RectF, max: f32) {
        self.scrolled.push(Scrolled { part, prims: (from as u32, self.out.len() as u32), view, max });
    }
    fn hit(&mut self, rect: RectF, action: FileAction) {
        let rect = match self.clip {
            Some(view) => match nova_app::within(rect, view) {
                Some(rect) => rect,
                None => return,
            },
            None => rect,
        };
        self.hits.push(FileHit { rect, action, label: None });
    }

    /// Keep one accessible item with two separate pointer targets. If the icon
    /// has scrolled out of view its visible caption becomes the primary target.
    fn icon_hit(&mut self, art: RectF, label: RectF, action: FileAction) {
        let visible = |r| self.clip.map_or(Some(r), |view| nova_app::within(r, view));
        let label = visible(label);
        if let Some(rect) = visible(art) {
            self.hits.push(FileHit { rect, label, action });
        } else if let Some(rect) = label {
            self.hits.push(FileHit { rect, label: None, action });
        }
    }
    /// What comes next is a scrolled view's, cut to `view` (rows halfway
    /// out of it, a list pulled past its edge); `None`: the view ends.
    fn clip(&mut self, view: Option<RectF>) {
        self.clip = view;
        self.out.push(Prim::Clip(view));
    }
    fn text1(&self) -> Color {
        self.p.text
    }
    fn text2(&self) -> Color {
        self.p.text_secondary
    }
    /// How the glass button doing `action` is pressed.
    fn press(&self, action: &FileAction) -> Press {
        self.pressed.iter().find(|(a, _)| a == action).map_or(Press::REST, |(_, p)| *p)
    }
    /// Liquid Glass at `rect`: a button, a chosen segment.
    fn liquid(&mut self, tag: &str, rect: RectF, glass: &Glass) {
        let id = self.id(tag);
        self.out.extend(glass.prims(&id, rect));
    }
    /// Thin glass at `rect`: a segment groove.
    fn thin(&mut self, tag: &str, rect: RectF, thin: &Thin) {
        let id = self.id(tag);
        self.out.extend(thin.prims(&id, rect));
    }
    /// The folders' colour: the light end of the user's accent, so every
    /// folder is one hue, as in Finder, and it is NovaOS's.
    fn folder_color(&self) -> u32 {
        let [r, g, b, _] = self.accent[0].to_rgba8();
        u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
    }

    /// Item art: folder or document page, in an `size` × `size` box.
    /// Hidden items are faded, as in Finder; a standard folder carries its
    /// symbol pressed into its front when there is room for it.
    fn art(&mut self, e: &Entry, x: f32, y: f32, size: f32) {
        let fade = if e.hidden { Color::WHITE.with_alpha(0.5) } else { Color::WHITE };
        if e.is_dir() {
            // A tagged folder in its tag's colour, as Finder's in macOS 26.
            let color = self.catalog.tint(&e.tags).unwrap_or_else(|| self.folder_color());
            self.icon(RectF::new(x, y, size, size), Icon::FolderArt(color), fade);
            let symbol = self.special.iter().find(|(p, _)| *p == e.path).map(|&(_, i)| i);
            if let Some(symbol) = symbol.filter(|_| size >= 32.0) {
                // The front of the 64 × 52 folder spans y 14.5..48 of its box.
                let s = (size * 0.34).round();
                let cy = y + size * 0.59;
                let ink = self.accent[1].mix(Color::rgba(0.0, 0.0, 0.0, 1.0), if self.dark { 0.25 } else { 0.1 }).with_alpha(0.55 * fade.a);
                self.icon(RectF::new(x + (size - s) / 2.0, cy - s / 2.0, s, s), symbol, ink);
            }
            return;
        }
        let (band, _) = file_type(e);
        // A 52-high page in a 56 box, like `.fi svg{width:56px;height:52px}`.
        let s = size * 52.0 / 56.0;
        let fx = x + (size - s) / 2.0;
        let fy = y + (size - s) / 2.0;
        self.icon(RectF::new(fx, fy, s, s), Icon::FileArt(band), fade);
        if s >= 40.0 {
            let k = s / 60.0;
            let label = band_label(e);
            // Four letters a size smaller, inside the band's rounded ends.
            let size = if label.chars().count() > 3 { 7.5 } else { 8.5 } * k;
            let st = TextStyle { size, weight: 700, color: Color::WHITE.with_alpha(fade.a), mono: false, read: 0, tracking: 0.02, italic: false };
            // Page is 52 wide in its 60-high box: centered; the band's
            // middle is at x 25.5, y 44.25.
            let page_x = fx + (s - 52.0 * k) / 2.0;
            let w = label.chars().count() as f32 * st.size * 0.64;
            self.text((page_x + 25.5 * k - w / 2.0, fy + 44.25 * k - st.size * 0.65), label, st);
        }
    }
}

/// `kbd` chip (status bar size).
/// A keycap: thin glass, the same as the shell's keys.
fn kbd(f: &mut F, r: RectF) {
    let key = Thin::keycap(r.h, &f.ground());
    f.thin("kbd", r, &key);
}

fn center(f: &mut F, r: RectF, y: f32, text: &str, st: TextStyle, m: &mut dyn Measure) {
    let w = m.text_width(text, &st);
    f.line(r.x + (r.w - w) / 2.0, y, 18.0, text.to_owned(), st);
}

/// The standard folders with the symbols their art carries: the user's
/// folders by their XDG kind, and projects.
fn special_folders(app: &FilesApp) -> Vec<(PathBuf, Icon)> {
    let mut out: Vec<(PathBuf, Icon)> = app.xdg_dirs().into_iter().map(|(_, tag, path)| (path, folder_icon(tag))).collect();
    out.extend(app.projects_dir().map(|p| (p, Icon::Code)));
    out
}

/// A laid out window body.
pub struct Body {
    pub prims: Vec<Prim>,
    /// What regions do when clicked, bottom to top.
    pub hits: Vec<FileHit>,
    /// The focused text field (search or rename), for the input method.
    pub field: Option<RectF>,
    /// Where the panes' items lie (not in the columns view).
    pub places: Vec<Places>,
    /// The other parts the window's viewer may scroll.
    pub scrolled: Vec<Scrolled>,
}

/// Lay out the window body, `size` logical px: under the compositor's
/// title bar, or under its title strip when the window took it (`strip`),
/// the toolbar being the title bar then, as Finder's is. `views` get the
/// fields as drawn; `preedit` is what the input method is composing for
/// the focused field; `pressed`, the glass buttons held down or springing
/// back; `plates`, where the segments' plates are on their way to a new
/// choice, and they hear which choices were drawn.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
pub fn files_body(app: &mut FilesApp, views: &mut FieldViews, size: (f32, f32), strip: Option<Strip>, theme: &Theme, mode: Mode, preedit: &str, pressed: &[(FileAction, Press)], plates: &mut Plates<&'static str>, m: &mut dyn Measure) -> Body {
    let mut out = Vec::new();
    let mut hits = Vec::new();
    let p = theme.palette(mode);
    let window = RectF::new(0.0, 0.0, size.0, size.1);
    // Picking for another app the window has no frame of the compositor's:
    // it draws its own ground, and the footer holds the picker's buttons.
    let picking = app.picker.is_some();
    let body = if picking { RectF::new(0.0, picker::TOP, size.0, size.1 - picker::TOP - picker::FOOTER) } else { window };
    if picking {
        // Opaque: the app's window under the dialog must not show through.
        let ground = p.solid_window.with_alpha(1.0);
        out.push(Prim::Plate { id: "f-pick-ground".into(), rect: window, style: PlateStyle::fill(0.0, ground, ground) });
    }
    let special = special_folders(app);
    let mut f = F { out: &mut out, hits: &mut hits, p, theme, dark: mode == Mode::Dark, accent: theme.accent.chosen, ids: Ids::new("f"), preedit, field: None, views, pressed, plates, special, catalog: app.tag_catalog().clone(), search_at: None, clip: None, places: Vec::new(), scrolled: Vec::new() };
    // Container queries on the window width.
    let side = body.w > 620.0;
    // The main area between its two edges: after the sidebar's column (or
    // the gutter) and the gutter at the right.
    let main_x = body.x + if side { g::SIDEBAR } else { g::GUTTER };
    let main = RectF::new(main_x, body.y, body.x + body.w - g::GUTTER - main_x, body.h);
    // Under the title strip the sidebar runs the window's full height and
    // the toolbar is the strip, its right end left to the window's controls.
    let strip = strip.filter(|_| !picking);
    let (bar, top) = match strip {
        Some(s) => (RectF::new(main.x, main.y + (s.height - g::TOOL_H) / 2.0, main.w - s.controls, g::TOOL_H), s.height),
        None => (RectF::new(main.x, main.y + g::INSET, main.w, g::TOOL_H), g::TOOL_BLOCK),
    };
    if side {
        sidebar(&mut f, app, RectF::new(body.x, body.y, g::SIDEBAR, body.h), m);
    }
    // The window's controls take their room from the toolbar's.
    toolbar(&mut f, app, bar, m);
    let content = RectF::new(main.x, main.y + top, main.w, main.h - top - g::FOOT_BLOCK);
    // What opens over the content stays clear of the strip.
    let under_strip = strip.map_or(0.0, |s| s.height);
    let below = RectF::new(body.x, body.y + under_strip, body.w, body.h - under_strip);
    match app.view {
        View::Icons => icons_view(&mut f, app, content, m),
        View::List => list_view(&mut f, app, content, m),
        View::Columns => columns_view(&mut f, app, content, m),
        View::Dual => dual_view(&mut f, app, content, m),
    }
    footer(&mut f, app, RectF::new(main.x, main.y + main.h - g::FOOT_BLOCK, main.w, g::FOOT), m);
    if let Some(s) = f.search_at.filter(|_| app.focus() == Some(Focus::Search)) {
        search_tags::suggestions(&mut f, app, s, m);
    }
    if app.quicklook && !app.look_apart {
        quick_look(&mut f, app, below, m);
    }
    if app.props().is_some() {
        props_panel(&mut f, app, below, m);
    }
    if app.menu.is_some() {
        context_menu(&mut f, app, body, m);
    }
    if picking {
        picker::footer(&mut f, app, RectF::new(window.x, window.y + window.h - picker::FOOTER, window.w, picker::FOOTER), m);
    }
    confirm_sheet(&mut f, app, window, m);
    clash_sheet(&mut f, app, window, m);
    if let Some(t) = app.current_toast().map(str::to_owned) {
        toast(&mut f, &t, body, m);
    }
    let field = f.field;
    let places = std::mem::take(&mut f.places);
    let scrolled = std::mem::take(&mut f.scrolled);
    Body { prims: out, hits, field, places, scrolled }
}

/// The body of Quick Look's own window (`nova-files --look`), showing `e`.
pub fn look_body(app: &mut FilesApp, e: &nova_files::Entry, size: (f32, f32), theme: &Theme, mode: Mode, m: &mut dyn Measure) -> Vec<Prim> {
    let (mut out, mut hits) = (Vec::new(), Vec::new());
    let mut views = FieldViews::default();
    let mut plates = Plates::default();
    let mut f = F { out: &mut out, hits: &mut hits, p: theme.palette(mode), theme, dark: mode == Mode::Dark, accent: theme.accent.chosen, ids: Ids::new("f"), preedit: "", field: None, views: &mut views, pressed: &[], plates: &mut plates, special: special_folders(app), catalog: app.tag_catalog().clone(), search_at: None, clip: None, places: Vec::new(), scrolled: Vec::new() };
    overlay::look_alone(&mut f, app, e, RectF::new(0.0, 0.0, size.0, size.1), m);
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::text::filename_lines;
    use super::*;

    pub(crate) struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    pub(super) fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    fn home() -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("projects/NovaOS")).unwrap();
        std::fs::write(d.join("setup-samba-server.sh"), "#!/bin/sh").unwrap();
        d
    }

    #[test]
    fn every_view_lays_out_and_is_clickable() {
        let h = home();
        let mut app = FilesApp::new(&h);
        app.wait_idle();
        let t = theme();
        for v in View::ALL {
            app.set_view(v);
            let Body { prims, hits, .. } = files_body(&mut app, &mut FieldViews::default(), (1200.0, 700.0), None, &t, Mode::Light, "", &[], &mut Plates::default(), &mut Mono);
            assert!(!prims.is_empty());
            assert!(hits.iter().any(|h| h.action == FileAction::SetView(View::Dual)));
            assert!(hits.iter().any(|h| matches!(h.action, FileAction::Item { .. } | FileAction::Column { .. })), "{v:?} shows items");
        }
        app.set_view(View::Icons);
        app.click(0, 0, nova_files::Mods::default());
        app.open_menu(0, 0, (300.0, 300.0));
        let Body { hits, .. } = files_body(&mut app, &mut FieldViews::default(), (1200.0, 700.0), None, &t, Mode::Dark, "", &[], &mut Plates::default(), &mut Mono);
        assert!(hits.iter().any(|h| h.action == FileAction::Menu(MenuItem::Trash)));
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn the_window_lines_up_on_its_grid() {
        let d = many("grid", 3);
        std::fs::create_dir(d.join("folder")).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        body(&mut app);
        app.wait_idle();
        let b = body(&mut app);
        let (w, h) = (1200.0, 700.0);
        // The sidebar panel 8 px inside the window on every side.
        let panel = b.prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id.starts_with("f-side-") => Some(*rect),
            _ => None,
        });
        let panel = panel.expect("the sidebar panel");
        assert_eq!((panel.x, panel.y, panel.x + panel.w, panel.y + panel.h), (g::INSET, g::INSET, g::SIDEBAR - g::INSET, h - g::INSET));
        // The toolbar's controls: one height, one line, the search at the right edge.
        let hit = |a: FileAction| b.hits.iter().find(|h| h.action == a).map(|h| h.rect).unwrap();
        let controls = [hit(FileAction::Field(Focus::Search)), hit(FileAction::SortMenu), hit(FileAction::ActionMenu), hit(FileAction::AskFolder)];
        assert!(controls.iter().all(|r| r.h == controls[0].h && r.y == controls[0].y), "{controls:?}");
        assert_eq!(controls[0].x + controls[0].w, w - g::GUTTER);
        // The footer: one row between the main area's edges, its foot level with the panel's.
        let foot = hit(FileAction::GoTo);
        assert_eq!((foot.x, foot.y + foot.h), (g::SIDEBAR, h - g::INSET));
        // Every folder is the accent's colour.
        let [r, gg, bb, _] = theme().accent.chosen[0].to_rgba8();
        let accent = u32::from(r) << 16 | u32::from(gg) << 8 | u32::from(bb);
        let folders: Vec<u32> = b.prims.iter().filter_map(|p| if let Prim::Icon { icon: Icon::FolderArt(c), .. } = p { Some(*c) } else { None }).collect();
        assert!(!folders.is_empty() && folders.iter().all(|&c| c == accent), "{folders:x?}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn every_standard_folder_has_its_symbol() {
        for (_, tag) in nova_files::XDG {
            assert_ne!(folder_icon(tag), Icon::Folder, "{tag}");
        }
    }

    /// The body of `app`'s window 1200 × 700, light.
    pub(super) fn body(app: &mut FilesApp) -> Body {
        body_at(app, (1200.0, 700.0))
    }

    /// The window's body at `size`.
    pub(super) fn body_at(app: &mut FilesApp, size: (f32, f32)) -> Body {
        files_body(app, &mut FieldViews::default(), size, None, &theme(), Mode::Light, "", &[], &mut Plates::default(), &mut Mono)
    }

    /// The texts drawn.
    pub(super) fn texts(prims: &[Prim]) -> Vec<&str> {
        prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect()
    }

    /// A folder of `n` empty files `f000.txt`, `f001.txt`…
    pub(crate) fn many(name: &str, n: usize) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..n {
            std::fs::write(d.join(format!("f{i:03}.txt")), "").unwrap();
        }
        d
    }

    /// The item `name` of the first pane can be clicked inside the body.
    fn reachable(hits: &[FileHit], body: RectF, app: &FilesApp, name: &str) -> bool {
        hits.iter().any(|h| {
            let inside = h.rect.y >= body.y && h.rect.y + h.rect.h <= body.y + body.h;
            inside
                && match &h.action {
                    FileAction::Item { pane: 0, index, .. } => app.panes[0].items().nth(*index).is_some_and(|e| e.name == name),
                    FileAction::Column { name: n, .. } => n == name,
                    _ => false,
                }
        })
    }

    #[test]
    fn the_keyboard_cursor_stays_in_view_in_every_view() {
        let d = many("reveal", 120);
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        let t = theme();
        let size = (1200.0, 500.0);
        let body = RectF::new(0.0, 0.0, size.0, size.1);
        for v in View::ALL {
            app.set_view(v);
            app.active = 0;
            app.scroll = [0.0; 2];
            app.click(0, 0, nova_files::Mods::default());
            files_body(&mut app, &mut FieldViews::default(), size, None, &t, Mode::Light, "", &[], &mut Plates::default(), &mut Mono);
            for _ in 0..119 {
                app.key(nova_files::Key::Down, nova_files::Mods::default());
            }
            let Body { hits, .. } = files_body(&mut app, &mut FieldViews::default(), size, None, &t, Mode::Light, "", &[], &mut Plates::default(), &mut Mono);
            assert_eq!(app.pane().cursor_entry().unwrap().name, "f119.txt");
            assert!(reachable(&hits, body, &app, "f119.txt"), "{v:?}: the cursor scrolled into view");
            assert!(!reachable(&hits, body, &app, "f000.txt"), "{v:?}: the folder does not fit");
        }
        // Columns: the wheel scrolls the current folder's column.
        app.set_view(View::Columns);
        app.scroll[0] = 0.0;
        let Body { hits, .. } = files_body(&mut app, &mut FieldViews::default(), size, None, &t, Mode::Light, "", &[], &mut Plates::default(), &mut Mono);
        assert!(reachable(&hits, body, &app, "f000.txt") && !reachable(&hits, body, &app, "f119.txt"));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A long folder scrolled to its end, then «Вперёд» into another long
    /// one: that folder shows from its first item, as opening it does.
    #[test]
    fn forward_shows_the_folder_ahead_from_its_top() {
        let d = many("forward-top", 120);
        let ahead = d.join("ahead");
        std::fs::create_dir(&ahead).unwrap();
        for i in 0..120 {
            std::fs::write(ahead.join(format!("g{i:03}.txt")), "").unwrap();
        }
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.set_view(View::List);
        let t = theme();
        let size = (1200.0, 500.0);
        let body = RectF::new(0.0, 0.0, size.0, size.1);
        let draw = |app: &mut FilesApp| {
            files_body(app, &mut FieldViews::default(), size, None, &t, Mode::Light, "", &[], &mut Plates::default(), &mut Mono).hits
        };
        app.go(&ahead);
        app.wait_idle();
        app.back();
        app.wait_idle();
        // Drawn once: the folder come from is revealed; then the wheel takes the list to its end.
        draw(&mut app);
        app.scroll[0] = 1_000_000.0;
        draw(&mut app);
        assert!(app.scroll[0] > 0.0 && !reachable(&draw(&mut app), body, &app, "ahead"), "scrolled away from the top");
        app.forward();
        app.wait_idle();
        let hits = draw(&mut app);
        assert_eq!(app.pane().cwd, ahead);
        assert!(reachable(&hits, body, &app, "g000.txt"), "the folder ahead starts at its top, scroll {}", app.scroll[0]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn labels_break_like_the_prototype() {
        let st = TextStyle { size: 12.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let long = filename_lines("Снимок экрана — рабочий стол — 03.png", 84.0, &st, &mut Mono);
        assert!(long[1].ends_with("03.png") && Mono.text_width(&long[1], &st) <= 84.0);
        let l = filename_lines("openlinkhub-setup", 80.0, &st, &mut Mono);
        assert_eq!(l, ["openlinkhub-", "setup"]);
        // At a word's edge, and never between a name and its extension.
        assert_eq!(filename_lines("nova-diagnostics", 80.0, &st, &mut Mono), ["nova-", "diagnostics"]);
        assert_eq!(filename_lines("screenshot-2026.png", 100.0, &st, &mut Mono), ["screenshot-", "2026.png"]);
        assert_eq!(filename_lines("IMG_0001320.JPG", 90.0, &st, &mut Mono), ["IMG_0001320", ".JPG"], "never inside the extension");
        assert_eq!(filename_lines("Отчёт за октябрь.pdf", 100.0, &st, &mut Mono), ["Отчёт за", "октябрь.pdf"]);
        assert_eq!(band_label(&Entry { name: ".bashrc".into(), path: ".bashrc".into(), kind: nova_files::Kind::File, size: 1, created: None, modified: None, hidden: true, symlink: false, executable: false, tags: vec![] }), "CONF");
    }
}
