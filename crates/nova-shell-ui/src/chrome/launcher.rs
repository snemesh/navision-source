// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Программы» window: every installed app as an icon with its name,
//! hidden ones dimmed when the user asked to see them; the menu of an icon,
//! a removal's confirmation and its progress are [`super::app_menu`]'s.
//! The window holds as many rows as the room between the top bar and the
//! dock does; more programs scroll ([`super::scrolled`]).

use super::*;
pub use super::own_apps::{own_face, OwnFace};

pub(super) const CELL_W: f32 = 120.0;
const CELL_H: f32 = 116.0;
pub(super) const ICON: f32 = 64.0;
const PAD: f32 = 28.0;
/// The strip under the grid that shows a removal under way.
const PROGRESS_H: f32 = 44.0;

/// The icons coming in when the window opens, in a wave from its top left
/// corner: each [`Wave::STEP`] after the one before it along the diagonal
/// (row + column), each growing from [`Wave::FROM`] as it fades in over
/// [`Wave::GROW`]. Icons past [`Wave::FAR`] steps come with the last ones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wave {
    /// Seconds since the window first showed its icons.
    pub t: f32,
}

impl Wave {
    const STEP: f32 = 0.022;
    const GROW: f32 = 0.26;
    const FAR: usize = 10;
    const FROM: f32 = 0.82;
    /// Seconds from the first icon to the last one at rest.
    pub const SECS: f32 = Self::STEP * Self::FAR as f32 + Self::GROW;

    /// How big and how opaque the icon in row `row`, column `col` is now.
    pub fn of(self, row: usize, col: usize) -> (f32, f32) {
        let start = (row + col).min(Self::FAR) as f32 * Self::STEP;
        let p = nova_anim::CubicBezier::ENTER.at(((self.t - start) / Self::GROW).clamp(0.0, 1.0));
        (Self::FROM + (1.0 - Self::FROM) * p, p)
    }
}

/// `r` at `k` of its size about its middle.
pub fn scaled(r: RectF, k: f32) -> RectF {
    RectF::new(r.x + r.w * (1.0 - k) / 2.0, r.y + r.h * (1.0 - k) / 2.0, r.w * k, r.h * k)
}

/// What the icon of a cell wears.
#[derive(Debug, Clone, PartialEq)]
pub enum Face {
    /// The program's own icon.
    Picture(Bitmap),
    /// One of NovaOS's own apps: its glyph on its disc.
    Own { icon: Icon, fill: [Color; 2], fg: Color },
    /// Neither: the first letter of its name, upper-cased, on a tile.
    Letter { letter: String, fill: [Color; 2] },
}

/// The icon of one cell, `face` at `icon`, its tile named `id`; laid out
/// for the icon's size as it comes in. Its fade is the caller's.
pub fn cell(input: &ShellInput<'_>, id: &str, face: &Face, icon: RectF, m: &mut dyn Measure) -> Vec<Prim> {
    let mut c = Ctx::new(input);
    let size = icon.w;
    match face {
        Face::Picture(bitmap) => c.prims.push(Prim::Bitmap { rect: icon, bitmap: bitmap.clone(), src: None }),
        // NovaOS's own apps: their round face, as in the dock.
        Face::Own { icon: glyph, fill, fg } => {
            c.raised(id, icon, c.gradient(size / 2.0, *fill), &c.tile_drops());
            let g = 30.0 * size / ICON;
            c.icon(RectF::new(icon.x + (size - g) / 2.0, icon.y + (size - g) / 2.0, g, g), *glyph, *fg);
        }
        // No icon of its own: a colored tile with the first letter.
        Face::Letter { letter, fill } => {
            c.raised(id, icon, c.gradient(16.0, *fill), &c.tile_drops());
            let st = c.ts(28.0, 600, c.on_accent());
            let lw = m.text_width(letter, &st);
            c.text((icon.x + (size - lw) / 2.0, icon.y + (size - 28.0 * 1.3) / 2.0), letter.clone(), st);
        }
    }
    c.prims
}

/// What the «Программы» window shows.
#[derive(Clone, Copy)]
pub struct LauncherView<'a> {
    /// Every installed program, hidden ones too, in display order.
    pub apps: &'a [LauncherApp],
    /// Hidden programs are listed too, dimmed.
    pub show_hidden: bool,
    /// The menu of the program at this index of `apps` is open.
    pub menu: Option<usize>,
    /// The removal of the program at this index waits for the user's yes.
    pub confirm: Option<usize>,
    /// A removal under way: the program's name and how far along it is,
    /// in percent, when its package manager tells.
    pub removing: Option<(&'a str, Option<u8>)>,
    /// The icons coming in ([`Wave`]); none: at rest.
    pub wave: Option<Wave>,
}

impl<'a> LauncherView<'a> {
    /// The window with nothing open over its icons.
    pub fn new(apps: &'a [LauncherApp]) -> Self {
        Self { apps, show_hidden: false, menu: None, confirm: None, removing: None, wave: None }
    }
}

/// One program in the "Программы" window.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LauncherApp {
    pub name: String,
    /// Its own icon, decoded off the frame's path; a letter tile without.
    pub icon: Option<Bitmap>,
    /// A rule hides it: listed only with «Показать скрытые», dimmed.
    pub hidden: bool,
    /// The package that installed it (`steam-installer (apt)`): the menu
    /// offers to remove it only then.
    pub package: Option<String>,
    /// Its windows' app id when known: NovaOS's own apps wear their face
    /// ([`own_face`]) instead of a letter.
    pub app_id: String,
}

/// What a click in the «Программы» window does beyond starting a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppsAction {
    CloseMenu,
    /// Hide the program at this index, or show it again.
    Hide(usize),
    Unhide(usize),
    /// List hidden programs too, or not.
    ShowHidden(bool),
    /// Ask to confirm the removal of the program at this index.
    AskRemove(usize),
    ConfirmRemove,
    CancelRemove,
}

/// The «Программы» window on a screen `output` for `shown` programs (and a
/// removal's progress under them): as wide as eight columns hold, as tall as
/// its rows need, between the top bar and the dock; rows that do not fit
/// there scroll. The compositor places
/// the app's window so ([`build_launcher`] draws inside it).
pub fn launcher_rect(theme: &Theme, output: (f32, f32), shown: usize, removing: bool) -> RectF {
    let (ow, oh) = output;
    let progress = if removing { PROGRESS_H } else { 0.0 };
    let top = 72.0;
    let bottom = oh - theme.shell.dock_bottom - theme.shell.dock_height - 16.0;
    let w = (ow - 48.0).clamp(CELL_W + PAD * 2.0, PAD * 2.0 + CELL_W * 8.0).min(ow);
    let cols = (((w - PAD * 2.0) / CELL_W).floor() as usize).max(1);
    let rows_fit = (((bottom - top - 56.0 - PAD - progress) / CELL_H).floor() as usize).max(1);
    let rows = shown.div_ceil(cols).clamp(1, rows_fit);
    let h = 56.0 + rows as f32 * CELL_H + PAD + progress;
    RectF::new(((ow - w) / 2.0).round(), top.max(((top + bottom - h) / 2.0).round()), w.round(), h)
}

/// The programs `view` shows: hidden ones only with «Показать скрытые».
fn shown(view: &LauncherView) -> Vec<usize> {
    (0..view.apps.len()).filter(|&i| view.show_hidden || !view.apps[i].hidden).collect()
}

/// Tests only: the window on the screen, as the panel inside the
/// compositor was, around the body the app draws.
#[cfg(test)]
pub(super) fn apps_panel(c: &mut Ctx, view: &LauncherView, m: &mut dyn Measure) {
    let (ow, oh) = c.input.output;
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode).clone();
    // A click outside the window closes it.
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: Action::CloseApps });
    let win = launcher_rect(theme, (ow, oh), shown(view).len(), view.removing.is_some());
    c.frost_under("apps", win, theme.radius.outer);
    c.shadows("apps-shadow", win, theme.radius.outer, &window_drops(&p, true));
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    c.plate("apps", win, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(theme.radius.outer, fill, fill) });
    launcher_body(c, view, win, ScrollAsk::default(), m);
}

/// The «Программы» window's body for the app: `view` laid out in a window
/// of `size` from its top left. Its glass and shadow are the compositor's frame.
/// The grid scrolls as `scroll` asks.
pub fn build_launcher(input: &ShellInput<'_>, view: &LauncherView, size: (f32, f32), scroll: ScrollAsk, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    let grid = launcher_body(&mut c, view, RectF::new(0.0, 0.0, size.0, size.1), scroll, m);
    Scene { scrolled: vec![grid], ..c.finish(Parts::default()) }
}

/// Launchpad-like window at `win`: every installed app as an icon with its
/// name, the grid scrolled as `scroll` asks; returns where it stopped.
fn launcher_body(c: &mut Ctx, view: &LauncherView, win: RectF, scroll: ScrollAsk, m: &mut dyn Measure) -> Scrolled {
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode).clone();
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    let shown = shown(view);
    let progress = if view.removing.is_some() { PROGRESS_H } else { 0.0 };
    let cols = (((win.w - PAD * 2.0) / CELL_W).floor() as usize).max(1);
    // Inside, a click on no icon closes an open menu.
    let inside = if view.menu.is_some() { Action::Apps(AppsAction::CloseMenu) } else { Action::Noop };
    c.hits.push(Hit { rect: win, action: inside });
    c.text((win.x + PAD, win.y + 20.0), "Программы", c.ts(15.0, 600, c.text_color()));
    if view.show_hidden {
        let st = c.ts(12.5, 500, c.text2());
        let label = "Скрытые показаны";
        let lw = m.text_width(label, &st);
        c.text((win.x + win.w - PAD - lw, win.y + 22.0), label, st);
    }

    let label = c.ts(12.5, 500, c.text_color());
    let dim = c.ts(12.5, 500, c.text2());
    let grid_w = cols.min(shown.len().max(1)) as f32 * CELL_W;
    let x0 = win.x + (win.w - grid_w) / 2.0;
    let y0 = win.y + 56.0;
    let mut menu_cell = None;
    let mark = c.mark();
    for (slot, &i) in shown.iter().enumerate() {
        let app = &view.apps[i];
        let cell = RectF::new(x0 + (slot % cols) as f32 * CELL_W, y0 + (slot / cols) as f32 * CELL_H, CELL_W, CELL_H);
        let mut icon = RectF::new(cell.x + (CELL_W - ICON) / 2.0, cell.y + 8.0, ICON, ICON);
        let label_y = icon.y + ICON + 10.0;
        if let Some(wave) = view.wave {
            let (k, alpha) = wave.of(slot / cols, slot % cols);
            c.prims.push(Prim::Opacity(alpha));
            icon = scaled(icon, k);
        }
        // The icon's face is laid out for its size as it comes in.
        let size = icon.w;
        let tile = RectF::new(cell.x + 6.0, cell.y + 2.0, CELL_W - 12.0, CELL_H - 4.0);
        if view.menu == Some(i) {
            // The icon the menu is about stands out on a tile.
            menu_cell = Some(cell);
            c.plate(format!("apps-sel-{i}"), tile, c.tile(theme.radius.inner));
        } else if c.hovered(cell, &Action::LaunchApp(i)) {
            // Under the pointer: `--hover`, as a menu's row or a bar's button.
            let lit = c.pal().hover;
            c.plate(format!("apps-hover-{i}"), tile, PlateStyle::fill(theme.radius.inner, lit, lit));
        }
        // A hidden program's icon is faded under the window's glass.
        let veil = app.hidden.then(|| RectF::new(icon.x - 1.0, icon.y - 1.0, size + 2.0, size + 2.0));
        let face = match (&app.icon, own_face(theme, &app.app_id)) {
            (Some(bitmap), _) => Face::Picture(bitmap.clone()),
            (None, Some(own)) => Face::Own { icon: own.icon, fill: own.fill, fg: own.fg },
            (None, None) => Face::Letter {
                letter: app.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default(),
                fill: letter_fill(theme, &app.name),
            },
        };
        let drawn = self::cell(c.input, &format!("apps-{i}"), &face, icon, m);
        c.prims.extend(drawn);
        if let Some(veil) = veil {
            c.plate(format!("apps-veil-{i}"), veil, PlateStyle::fill(14.0, fill.with_alpha(0.62), fill.with_alpha(0.62)));
        }
        let style = if app.hidden { &dim } else { &label };
        let name = m.ellipsize(&app.name, CELL_W - 12.0, style);
        let nw = m.text_width(&name, style);
        c.text((cell.x + (CELL_W - nw) / 2.0, label_y), name, *style);
        c.hits.push(Hit { rect: cell, action: Action::LaunchApp(i) });
    }
    if view.wave.is_some() {
        c.prims.push(Prim::Opacity(1.0));
    }
    // The grid scrolls under the header, down to the removal's strip.
    let grid = RectF::new(win.x, y0, win.w, win.y + win.h - progress - y0);
    let scrolled = c.scrolled(mark, ScrollPart::Page, grid, PAD, scroll);
    let menu_cell = menu_cell.map(|r: RectF| RectF::new(r.x, r.y - scrolled.offset - scroll.over, r.w, r.h));
    if let Some((name, percent)) = view.removing {
        app_menu::progress(c, RectF::new(win.x + PAD, win.y + win.h - PAD / 2.0 - PROGRESS_H, win.w - PAD * 2.0, PROGRESS_H), name, percent, m);
    }
    if let (Some(i), Some(cell)) = (view.menu, menu_cell) {
        app_menu::menu(c, view, i, cell, m);
    }
    if let Some(i) = view.confirm.filter(|&i| i < view.apps.len()) {
        app_menu::confirm(c, &view.apps[i], win, m);
    }
    scrolled
}

/// The gradient under the first letter of an app without an icon of its
/// own: one of the app colors, the same for the same name.
pub fn letter_fill(theme: &Theme, name: &str) -> [Color; 2] {
    let a = &theme.apps;
    let tiles = [a.files.fill, a.editor.fill, a.monitor.fill, a.claude.fill, theme.accent.focus_on];
    tiles[name.bytes().map(usize::from).sum::<usize>() % tiles.len()]
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    #[test]
    fn every_program_is_there_and_those_past_the_window_scroll_into_sight() {
        let t = theme();
        let apps: Vec<LauncherApp> = (0..60).map(|i| LauncherApp { name: format!("App {i}"), ..Default::default() }).collect();
        let view = LauncherView::new(&apps);
        let screen = (1920.0, 1080.0);
        let win = launcher_rect(&t, screen, apps.len(), false);
        let inp = input(&t, &[]);
        let size = (win.w, win.h);
        let top = build_launcher(&inp, &view, size, ScrollAsk::default(), &mut Mono);
        let grid = *top.scroll(ScrollPart::Page).unwrap();
        assert!(grid.max > 0.0, "60 programs do not fit 1080 px: {grid:?}");
        let last = Action::LaunchApp(59);
        assert!(top.hits.iter().filter(|h| h.action == last).all(|h| h.rect.h < CELL_H), "the last one is below the window's edge at first");
        assert!(top.prims.contains(&Prim::Clip(Some(grid.view))), "the grid is cut at its view");
        let end = build_launcher(&inp, &view, size, ScrollAsk { offset: f32::MAX, over: 0.0 }, &mut Mono);
        let grid = *end.scroll(ScrollPart::Page).unwrap();
        assert_eq!(grid.offset, grid.max, "scrolled to the end and no further");
        let cell = end.hits.iter().find(|h| h.action == last).expect("the last program scrolled into sight").rect;
        assert!(cell.y + cell.h <= grid.view.y + grid.view.h, "{cell:?} inside {:?}", grid.view);
        assert_eq!(end.hit_test(cell.x + cell.w / 2.0, cell.y + cell.h / 2.0), Some(&last));
    }

    #[test]
    fn the_program_under_the_pointer_is_lit() {
        let t = theme();
        let apps: Vec<LauncherApp> = (0..5).map(|i| LauncherApp { name: format!("App {i}"), ..Default::default() }).collect();
        let view = LauncherView::new(&apps);
        let size = (900.0, 600.0);
        let plain = build_launcher(&input(&t, &[]), &view, size, ScrollAsk::default(), &mut Mono);
        let lit = |s: &Scene| s.prims.iter().filter_map(|p| match p { Prim::Plate { id, .. } if id.starts_with("apps-hover-") => Some(id.clone()), _ => None }).collect::<Vec<_>>();
        assert!(lit(&plain).is_empty(), "nothing lit without the pointer");
        let hit = plain.hits.iter().find(|h| h.action == Action::LaunchApp(2)).expect("App 2").clone();
        assert!(highlights(&hit.action), "moving onto a program draws a frame");
        let hovered = build_launcher(&ShellInput { hover: Some(&hit), ..input(&t, &[]) }, &view, size, ScrollAsk::default(), &mut Mono);
        assert_eq!(lit(&hovered), ["apps-hover-2"]);
    }

    #[test]
    fn the_icons_come_in_a_wave_from_the_top_left() {
        let t = theme();
        let apps: Vec<LauncherApp> = (0..12).map(|i| LauncherApp { name: format!("App {i}"), ..Default::default() }).collect();
        let win = launcher_rect(&t, (1920.0, 1080.0), apps.len(), false);
        let inp = input(&t, &[]);
        let at = |secs: f32| {
            let view = LauncherView { wave: Some(Wave { t: secs }), ..LauncherView::new(&apps) };
            build_launcher(&inp, &view, (win.w, win.h), ScrollAsk::default(), &mut Mono)
        };
        let rest = build_launcher(&inp, &LauncherView::new(&apps), (win.w, win.h), ScrollAsk::default(), &mut Mono);
        let w = |s: &Scene, i: usize| plate(s, &format!("apps-{i}")).unwrap().w;
        let early = at(Wave::STEP * 2.0);
        assert!(w(&early, 0) > w(&early, 1) && w(&early, 1) < ICON, "the first one is further along than the next");
        assert!(w(&early, 0) >= ICON * Wave::FROM, "{}", w(&early, 0));
        assert!(early.prims.contains(&Prim::Opacity(0.0)), "those further on are not there yet");
        let done = at(Wave::SECS);
        assert!((0..apps.len()).all(|i| w(&done, i) == w(&rest, i)), "then all are at rest");
        assert_eq!(done.hits, rest.hits, "and pressed where they rest all along");
    }

    /// T21: a program with an icon file, one of NovaOS's own (Разметка) and
    /// one with neither, in this order, in one row.
    fn three() -> Vec<LauncherApp> {
        vec![
            LauncherApp { name: "Krita".into(), icon: Some(Bitmap::new(2, 2, vec![7; 16])), ..Default::default() },
            LauncherApp { name: "Разметка".into(), app_id: "nova-shot".into(), ..Default::default() },
            LauncherApp { name: "steam".into(), ..Default::default() },
        ]
    }

    /// The faces of [`three`], as the layout finds them.
    fn faces(t: &Theme, apps: &[LauncherApp]) -> Vec<Face> {
        let own = own_face(t, "nova-shot").expect("Разметка has a face of its own");
        vec![
            Face::Picture(apps[0].icon.clone().unwrap()),
            Face::Own { icon: own.icon, fill: own.fill, fg: own.fg },
            Face::Letter { letter: "S".into(), fill: letter_fill(t, "steam") },
        ]
    }

    /// The icon of the cell at `slot` of [`three`] at rest, in a window of
    /// `win` laid out from its top left: the grid is centered, a row of three.
    fn icon_at(win: RectF, slot: usize) -> RectF {
        let x0 = (win.w - 3.0 * CELL_W) / 2.0;
        RectF::new(x0 + slot as f32 * CELL_W + (CELL_W - ICON) / 2.0, 56.0 + 8.0, ICON, ICON)
    }

    fn holds(all: &[Prim], part: &[Prim]) -> bool {
        !part.is_empty() && all.windows(part.len()).any(|w| w == part)
    }

    #[test]
    fn launcher_cell_of_a_picture_is_the_picture_at_the_icon() {
        let t = theme();
        let inp = input(&t, &[]);
        let apps = three();
        let icon = RectF::new(40.0, 64.0, 64.0, 64.0);
        let face = Face::Picture(apps[0].icon.clone().unwrap());
        let got = cell(&inp, "apps-0", &face, icon, &mut Mono);
        assert_eq!(got, vec![Prim::Bitmap { rect: icon, bitmap: apps[0].icon.clone().unwrap(), src: None }]);
    }

    #[test]
    fn launcher_cell_of_an_own_app_is_its_glyph_on_its_disc() {
        let t = theme();
        let inp = input(&t, &[]);
        let own = own_face(&t, "nova-shot").unwrap();
        let face = Face::Own { icon: own.icon, fill: own.fill, fg: own.fg };
        let pal = t.palette(Mode::Light);
        for size in [ICON, ICON * Wave::FROM] {
            let icon = RectF::new(40.0, 64.0, size, size);
            let got = cell(&inp, "apps-1", &face, icon, &mut Mono);
            let style = PlateStyle { rim: t.chrome.button_rim, ..PlateStyle::fill(size / 2.0, own.fill[0], own.fill[1]) };
            let drops = [(1.0, 0.0, 0.0, pal.edge), (12.0, 26.0, -16.0, pal.shadow)];
            let g = 30.0 * size / ICON;
            let mut want = nova_paint::recipe::shadows("apps-1", icon, size / 2.0, &drops);
            want.push(Prim::Plate { id: "apps-1".into(), rect: icon, style });
            want.push(Prim::Icon { rect: RectF::new(icon.x + (size - g) / 2.0, icon.y + (size - g) / 2.0, g, g), icon: own.icon, color: own.fg });
            assert_eq!(got, want, "a disc as round as the icon, the glyph 30/64 of it in the middle, at {size}");
        }
    }

    #[test]
    fn launcher_cell_of_a_letter_is_the_letter_on_a_tile() {
        let t = theme();
        let inp = input(&t, &[]);
        let fill = letter_fill(&t, "steam");
        let face = Face::Letter { letter: "S".into(), fill };
        let pal = t.palette(Mode::Light);
        for size in [ICON, ICON * Wave::FROM] {
            let icon = RectF::new(40.0, 64.0, size, size);
            let got = cell(&inp, "apps-2", &face, icon, &mut Mono);
            let style = PlateStyle { rim: t.chrome.button_rim, ..PlateStyle::fill(16.0, fill[0], fill[1]) };
            let drops = [(1.0, 0.0, 0.0, pal.edge), (12.0, 26.0, -16.0, pal.shadow)];
            let st = TextStyle { size: 28.0, weight: 600, color: t.accent.on_accent, mono: false, read: 0, tracking: 0.0, italic: false };
            let lw = Mono.text_width("S", &st);
            let mut want = nova_paint::recipe::shadows("apps-2", icon, 16.0, &drops);
            want.push(Prim::Plate { id: "apps-2".into(), rect: icon, style });
            want.push(Prim::Text { pos: (icon.x + (size - lw) / 2.0, icon.y + (size - 28.0 * 1.3) / 2.0), text: "S".into(), style: st });
            assert_eq!(got, want, "a tile with the letter in its middle, the letter not scaled, at {size}");
        }
    }

    #[test]
    fn launcher_lays_each_cell_out_as_cell_draws_it_at_rest() {
        let t = theme();
        let apps = three();
        let win = launcher_rect(&t, (1920.0, 1080.0), apps.len(), false);
        for mode in [Mode::Light, Mode::Dark] {
            let inp = ShellInput { mode, ..input(&t, &[]) };
            let s = build_launcher(&inp, &LauncherView::new(&apps), (win.w, win.h), ScrollAsk::default(), &mut Mono);
            for (slot, face) in faces(&t, &apps).iter().enumerate() {
                let got = cell(&inp, &format!("apps-{slot}"), face, icon_at(RectF::new(0.0, 0.0, win.w, win.h), slot), &mut Mono);
                assert!(holds(&s.prims, &got), "{mode:?}: the layout draws cell {slot} as cell() does: {got:?}");
            }
        }
    }

    #[test]
    fn launcher_lays_each_cell_out_as_cell_draws_it_mid_wave() {
        let t = theme();
        let inp = input(&t, &[]);
        let apps = three();
        let win = launcher_rect(&t, (1920.0, 1080.0), apps.len(), false);
        let wave = Wave { t: Wave::STEP * 3.0 };
        let view = LauncherView { wave: Some(wave), ..LauncherView::new(&apps) };
        let s = build_launcher(&inp, &view, (win.w, win.h), ScrollAsk::default(), &mut Mono);
        for (slot, face) in faces(&t, &apps).iter().enumerate() {
            let (k, alpha) = wave.of(0, slot);
            assert!(k < 1.0 && alpha > 0.0, "cell {slot} is on its way in: {k} {alpha}");
            let icon = scaled(icon_at(RectF::new(0.0, 0.0, win.w, win.h), slot), k);
            let got = cell(&inp, &format!("apps-{slot}"), face, icon, &mut Mono);
            assert!(!got.is_empty(), "cell {slot} draws something mid-wave");
            let mut faded = vec![Prim::Opacity(alpha)];
            faded.extend(got.iter().cloned());
            assert!(holds(&s.prims, &faded), "the layout fades cell {slot} in and draws it as cell() does at {k}: {got:?}");
        }
    }

    #[test]
    fn a_few_programs_fit_and_nothing_scrolls() {
        let t = theme();
        let apps: Vec<LauncherApp> = (0..5).map(|i| LauncherApp { name: format!("App {i}"), ..Default::default() }).collect();
        let win = launcher_rect(&t, (1920.0, 1080.0), apps.len(), false);
        let s = build_launcher(&input(&t, &[]), &LauncherView::new(&apps), (win.w, win.h), ScrollAsk { offset: 50.0, over: 0.0 }, &mut Mono);
        assert_eq!(s.scroll(ScrollPart::Page).map(|g| (g.offset, g.max)), Some((0.0, 0.0)));
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Clip(_))));
    }

    /// In a window of one row the menu has room neither under its icon nor over it: it opens beside the icon,
    /// not on it (#2678), whichever column the icon is in.
    #[test]
    fn the_menu_of_a_one_row_window_leaves_its_icon_in_sight() {
        let t = theme();
        let apps: Vec<LauncherApp> = (0..5).map(|i| LauncherApp { name: format!("App {i}"), package: Some("x (apt)".into()), ..Default::default() }).collect();
        let win = launcher_rect(&t, (1920.0, 1080.0), apps.len(), false);
        let size = (win.w, win.h);
        let inp = ShellInput::bare(size, RectF::new(0.0, 0.0, size.0, size.1), &t, Mode::Light, false);
        for i in 0..apps.len() {
            let view = LauncherView { menu: Some(i), ..LauncherView::new(&apps) };
            let s = build_launcher(&inp, &view, size, ScrollAsk::default(), &mut Mono);
            let (menu, icon) = (plate(&s, "apps-menu").expect("the menu"), plate(&s, &format!("apps-{i}")).expect("the icon"));
            let apart = menu.x >= icon.x + icon.w || menu.x + menu.w <= icon.x || menu.y >= icon.y + icon.h || menu.y + menu.h <= icon.y;
            assert!(apart, "the menu {menu:?} covers its icon {icon:?} in a window {size:?}");
            assert!(menu.x >= 0.0 && menu.x + menu.w <= size.0, "and stays in the window: {menu:?}");
        }
    }
}
