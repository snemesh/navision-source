// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The top bar of an output: the System Brain service, network, sound and
//! layout on the left, the music playing in a capsule after it (`music`),
//! the desktops and the active app in the middle, agents, clock and power
//! on the right, the tray's icons in a pill before it (`tray`), pinned
//! windows in one before that (`pins`). The minimal
//! bar (Settings → Стол и Док) keeps the clock and the power button: the
//! left and middle pills shrink to 0.92 and fade, the right one draws in
//! around the clock, the tray and the music go as the left one does. A
//! build from the working folder wears a «dev» badge before them (`dev_badge`),
//! a screen recording a red dot, its time and a stop button (`rec_badge`).

use super::*;

/// How small the pills that go in the minimal bar get as they fade.
const SHRINK: f32 = 0.92;
/// The minimal right pill's padding before the clock (the kit's `.pill`).
const MIN_PAD: f32 = 14.0;

/// Where the bar's pills sit on the output: their top, height and middle line.
pub(super) struct Line {
    pub y: f32,
    pub h: f32,
    pub mid: f32,
}

pub(super) fn line(c: &Ctx) -> Line {
    let y = c.input.zone.y + c.input.theme.shell.top_bar_inset;
    let h = c.shell().top_bar_height;
    Line { y, h, mid: y + h / 2.0 }
}

/// The music's capsule keeps this far from the left pill.
const MUSIC_GAP: f32 = 8.0;

pub(super) fn top_bar(c: &mut Ctx, m: &mut dyn Measure) {
    going(c, m, left_pill);
    let mut center = RectF::default();
    going(c, m, |c, m| {
        center = center_pill(c, m);
        center
    });
    if c.input.music.is_some() {
        going(c, m, |c, m| {
            let x = music_x(c.input, m);
            super::music::pill(c, m, x, center.x - MUSIC_GAP)
        });
    }
    let right = right_pill(c, m);
    let mut tray = RectF::new(right.x, right.y, 0.0, 0.0);
    going(c, m, |c, _| {
        tray = super::tray::tray_pill(c, right.x, center.x + center.w + MUSIC_GAP);
        tray
    });
    let mut pins = tray;
    going(c, m, |c, _| {
        pins = super::pins::pins_pill(c, if tray.w > 0.0 { tray.x } else { right.x });
        pins
    });
    // The «dev» badge stays in the minimal bar: it moves over to the right
    // pill as the tray and the pins go.
    let first = if pins.w > 0.0 { pins } else { tray };
    let edge = if first.w > 0.0 { lerp(first.x, right.x, c.input.bar_away.way.clamp(0.0, 1.0)) } else { right.x };
    let edge = super::dev_badge::badge(c, m, edge);
    super::rec_badge::badge(c, m, edge);
}

/// A pill the minimal bar has not: shrunk and faded as it goes, without
/// clicks once half gone, not drawn at all once gone.
fn going(c: &mut Ctx, m: &mut dyn Measure, pill: impl FnOnce(&mut Ctx, &mut dyn Measure) -> RectF) {
    let away = c.input.bar_away;
    if away.gone() {
        return;
    }
    let (prims, hits) = (c.prims.len(), c.hits.len());
    let r = pill(c, m);
    c.shrink_from(prims, (r.x + r.w / 2.0, r.y + r.h / 2.0), lerp(1.0, SHRINK, away.way.clamp(0.0, 1.0)));
    c.fade_from(prims, away.alpha);
    if !away.live() {
        c.hits.truncate(hits);
    }
}

/// An icon's place in the left pill: 16 px and 14 to the next.
const STEP: f32 = 16.0 + 14.0;

/// The left pill's place: as wide as its icons and the layout's name.
fn left_rect(input: &ShellInput, m: &mut dyn Measure) -> RectF {
    let shell = input.theme.shell;
    let small = TextStyle { size: 12.0, weight: 500, color: Color::TRANSPARENT, mono: false, read: 0, tracking: 0.0, italic: false };
    let layout_w = m.text_width(input.layout, &small);
    RectF::new(input.zone.x + shell.screen_inset, input.zone.y + shell.top_bar_inset, 12.0 + 3.0 * STEP + layout_w + 12.0, shell.top_bar_height)
}

/// Where the music's capsule starts: after the left pill.
pub(super) fn music_x(input: &ShellInput, m: &mut dyn Measure) -> f32 {
    let left = left_rect(input, m);
    left.x + left.w + MUSIC_GAP
}

/// Left pill: the System Brain service, network, sound, keyboard layout.
fn left_pill(c: &mut Ctx, m: &mut dyn Measure) -> RectF {
    let Line { y, h: pill_h, mid } = line(c);
    let small = c.ts(12.0, 500, c.text_color());
    let text_y = mid - 12.0 * 1.3 / 2.0;
    let layout_w = m.text_width(c.input.layout, &small);
    let left = left_rect(c.input, m);
    c.glass_pane("bar-left", left, pill_h / 2.0, &c.glass_drops());
    let layout_x = left.x + 12.0 + 3.0 * STEP;
    // The service's icon, the kit's `#wifiBtn` and `#volBtn`: each opens
    // its popover, and is lit (`.act`) while it is open.
    let icons = [(PopKind::Agents, "bar-agentd-hover"), (PopKind::Wifi, "bar-wifi-hover"), (PopKind::Sound, "bar-sound-hover")];
    let open = BarLit::of(c.input).pop;
    let mut hits = Vec::new();
    for (i, (kind, id)) in icons.into_iter().enumerate() {
        let x = left.x + 12.0 + i as f32 * STEP;
        // The first takes the pill's padding too, each the half gap after it.
        let from = if i == 0 { left.x } else { x - 7.0 };
        let hit = Hit { rect: RectF::new(from, y, x + 16.0 + 7.0 - from, pill_h), action: Action::OpenPop(kind) };
        // `.pill button`: 24 high, 6 px beside what it holds.
        if open == Some(kind) || c.hovered(hit.rect, &hit.action) {
            c.hover_plate(id, RectF::new(x - 6.0, mid - 12.0, 16.0 + 12.0, 24.0));
        }
        hits.push(hit);
    }
    let layout = Hit { rect: RectF::new(layout_x - 7.0, y, layout_w + 19.0, pill_h), action: Action::NextLayout };
    if c.hovered(layout.rect, &layout.action) {
        c.hover_plate("bar-layout-hover", RectF::new(layout_x - 6.0, mid - 12.0, layout_w + 12.0, 24.0));
    }
    let slot = |i: usize| RectF::new(left.x + 12.0 + i as f32 * STEP, mid - 8.0, 16.0, 16.0);
    super::agents_pop::bar_icon(c, slot(0));
    c.icon(slot(1), Icon::Wifi, c.text_color());
    c.icon(slot(2), Icon::Volume, c.text_color());
    c.text((layout_x, text_y), c.input.layout, small);
    c.hits.extend(hits);
    c.hits.push(layout);
    left
}

/// The Фокус glyph before the clock, px.
const FOCUS_ICON: f32 = 14.0;

/// The centre pill's search button: as wide as a desktop's plate and 4 px more.
const SEARCH_W: f32 = 28.0;

/// The name of the focused window's app: NovaOS's own name for the apps it
/// knows, else the one the dock shows ([`AppLook`]: its .desktop file, or a
/// Windows program's .exe, as Battle.net under Proton's `steam_app_default`).
fn window_app_name(app_id: &str, looks: &[AppLook]) -> String {
    let known = nova_apps::dock_claims(app_id) || nova_apps::is_own_app(app_id);
    let look = looks.iter().find(|l| l.app_id == app_id && !l.name.is_empty()).filter(|_| !known);
    look.map_or_else(|| app_name(app_id), |l| l.name.clone())
}

/// Center pill: workspaces (and the game session's gamepad after them while
/// it runs), separator, active window, separator, the search button that
/// opens the command bar.
fn center_pill(c: &mut Ctx, m: &mut dyn Measure) -> RectF {
    let Line { y, h: pill_h, mid } = line(c);
    let z = c.input.zone;
    let active = c.input.windows.iter().rev().find(|w| w.focused);
    let title_style = c.ts(13.0, 500, c.text_color());
    let title = active
        .map(|w| {
            let name = window_app_name(&w.app_id, c.input.looks);
            if !name.is_empty() { name } else if w.title.is_empty() { w.app_id.clone() } else { w.title.clone() }
        })
        .unwrap_or_else(|| "Рабочий стол".into());
    let title = m.ellipsize(&title, 320.0, &title_style);
    let title_w = m.text_width(&title, &title_style);
    let n = c.input.workspaces;
    let game = c.input.game.shown;
    let slots = n + usize::from(game);
    let desk_style = c.ts(11.0, 600, c.text2());
    let owned: Vec<Option<(Icon, String)>> = (0..n).map(|i| own_desk_label(c, i)).collect();
    let width = |name: &str, m: &mut dyn Measure| OWN_PAD + 12.0 + 5.0 + m.text_width(name, &desk_style) + OWN_PAD;
    let widths: Vec<f32> = owned.iter().map(|l| l.as_ref().map_or(24.0, |(_, name)| width(name, m))).collect();
    let desks_w = widths.iter().sum::<f32>() + f32::from(u8::from(game)) * 24.0 + (slots.saturating_sub(1)) as f32 * 3.0;
    let center_w = 6.0 + desks_w + 10.0 + 1.0 + 10.0 + 18.0 + 7.0 + title_w + 7.0 + 12.0 + 6.0 + 1.0 + 6.0 + SEARCH_W + 6.0;
    let center = RectF::new(z.x + (z.w - center_w) / 2.0, y, center_w, pill_h);
    c.glass_pane("bar-center", center, pill_h / 2.0, &c.glass_drops());
    let mut x = center.x + 6.0;
    for (i, (label, w)) in owned.iter().zip(widths).enumerate() {
        let r = RectF::new(x, mid - 11.0, w, 22.0);
        let on = i == c.input.active_workspace;
        if on {
            let [top, bottom] = c.accent();
            c.raised(format!("desk-{i}"), r, PlateStyle::fill(11.0, top, bottom), &c.glow(c.input.theme.glow.pill, bottom));
        } else if c.hovered(r, &Action::SwitchWorkspace(i)) {
            c.hover_plate(format!("desk-{i}-hover"), r);
        }
        let ink = if on { c.on_accent() } else { c.text2() };
        let style = c.ts(11.0, 600, ink);
        let text_y = mid - 11.0 * 1.3 / 2.0;
        match label {
            // A desktop a window has of its own wears the app's glyph and name.
            Some((icon, name)) => {
                c.icon(RectF::new(r.x + OWN_PAD, mid - 6.0, 12.0, 12.0), *icon, ink);
                c.text((r.x + OWN_PAD + 12.0 + 5.0, text_y), name.clone(), style);
                // Screen readers and agents call it so too, not by its number.
                c.names.push((r, name.clone()));
            }
            None => {
                let number = (i + 1).to_string();
                let lw = m.text_width(&number, &style);
                c.text((r.x + (r.w - lw) / 2.0, text_y), number, style);
            }
        }
        c.hits.push(Hit { rect: r, action: Action::SwitchWorkspace(i) });
        x += r.w + 3.0;
    }
    if game {
        // One more desktop, as it were: the console Steam runs on.
        let r = RectF::new(x, mid - 11.0, 24.0, 22.0);
        if c.hovered(r, &Action::ShowGame) {
            c.hover_plate("desk-game-hover", r);
        }
        c.icon(RectF::new(r.x + 4.0, mid - 8.0, 16.0, 16.0), Icon::Gamepad, c.text2());
        c.hits.push(Hit { rect: r, action: Action::ShowGame });
        x += 24.0 + 3.0;
    }
    x += 10.0 - 3.0;
    c.plate("bar-sep", RectF::new(x, mid - 8.0, 1.0, 16.0), PlateStyle::fill(0.5, c.pal().line, c.pal().line));
    x += 1.0 + 10.0;
    // The search button at the pill's end opens the command bar, lit while it is open.
    let search = RectF::new(center.x + center.w - 6.0 - SEARCH_W, mid - 12.0, SEARCH_W, 24.0);
    let sep2 = search.x - 6.0 - 1.0;
    c.plate("bar-sep-search", RectF::new(sep2, mid - 8.0, 1.0, 16.0), PlateStyle::fill(0.5, c.pal().line, c.pal().line));
    let find = Hit { rect: RectF::new(sep2 + 1.0, y, center.x + center.w - sep2 - 1.0, pill_h), action: Action::ToggleCommandBar };
    if BarLit::of(c.input).command || c.hovered(find.rect, &find.action) {
        c.hover_plate("bar-search-hover", search);
    }
    c.icon(RectF::new(search.x + (SEARCH_W - 14.0) / 2.0, mid - 7.0, 14.0, 14.0), Icon::Search, c.text_color());
    c.hits.push(find);
    // The app's name opens the window menu (`#appMenuBtn`), lit while it is open.
    let open = BarLit::of(c.input).window_menu;
    let button = Hit { rect: RectF::new(x - 6.0, y, sep2 - (x - 6.0), pill_h), action: Action::OpenWindowMenu };
    if open || c.hovered(button.rect, &button.action) {
        c.hover_plate("bar-app-hover", RectF::new(x - 4.0, mid - 12.0, sep2 - 2.0 - (x - 4.0), 24.0));
    }
    c.hits.push(button);
    // `.appdot`: 18 px rounded square in the active app's colors (prototype APPS).
    let appdot = RectF::new(x, mid - 9.0, 18.0, 18.0);
    face(c, active).draw(c, "bar-appdot", appdot, 6.0, 11.0);
    x += 18.0 + 7.0;
    c.text((x, mid - 13.0 * 1.3 / 2.0), title, title_style);
    x += title_w + 7.0;
    c.icon(RectF::new(x, mid - 6.0, 12.0, 12.0), if open { Icon::ChevronUp } else { Icon::ChevronDown }, c.text2());
    center
}

/// Padding of a desktop's button that wears a name, at each side.
const OWN_PAD: f32 = 9.0;

/// The glyph and name desktop `i` wears when a window has it of its own
/// ([`ShellInput::own_desks`]); `None`: its number.
fn own_desk_label(c: &Ctx, i: usize) -> Option<(Icon, String)> {
    let (_, app_id) = c.input.own_desks.iter().find(|(k, _)| *k == i)?;
    Some((face_of(c, Some(app_id)).icon, window_app_name(app_id, c.input.looks)))
}

/// How an app looks in the bar and the window menu: its own icon, or a
/// glyph on a plate of its colors.
pub(super) struct Face {
    plate: PlateStyle,
    icon: Icon,
    fg: Color,
    picture: Option<Bitmap>,
}

/// The face of `w`'s app; of the desktop when there is no window.
pub(super) fn face(c: &Ctx, w: Option<&WinInfo>) -> Face {
    face_of(c, w.map(|w| w.app_id.as_str()))
}

/// The face windows of `app_id` wear; the desktop's for `None`.
pub(super) fn face_of(c: &Ctx, app_id: Option<&str>) -> Face {
    let app = app_id.and_then(|id| dock_apps(c.input.theme).into_iter().find(|a| a.entry.is_some_and(|e| e.claims(id))));
    let term = &c.input.theme.terminal;
    let (plate, icon, fg) = match &app {
        Some(a) if a.name == "Терминал" => (PlateStyle::fill(6.0, term.app_dot, term.app_dot), a.icon, a.colors.fg),
        Some(a) => (PlateStyle::fill(6.0, a.colors.fill[0], a.colors.fill[1]), a.icon, a.colors.fg),
        None if app_id.is_some_and(is_terminal) => (PlateStyle::fill(6.0, term.app_dot, term.app_dot), Icon::Terminal, term.prompt),
        // The Помощник window wears the dock's Nova button colors.
        None if app_id.is_some_and(|id| DockEntry::Brain.claims(id)) => (PlateStyle::fill(6.0, c.violet()[0], c.violet()[1]), Icon::Spark, c.on_accent()),
        // NovaOS's own apps without a dock place wear their glyph («Разметка»).
        None => match app_id.and_then(|id| own_face(c.input.theme, id)) {
            Some(own) => (PlateStyle::fill(6.0, own.fill[0], own.fill[1]), own.icon, own.fg),
            None => (PlateStyle::fill(6.0, c.pal().track, c.pal().track), Icon::Grid, c.text2()),
        },
    };
    // Another app wears its own icon, as the dock shows it.
    let picture = match (&app, app_id) {
        (Some(a), Some(id)) => picture(c.input.looks, a, Some(id)),
        (None, Some(id)) => c.input.looks.iter().find(|l| l.app_id == id).and_then(|l| l.icon.clone()),
        _ => None,
    };
    Face { plate, icon, fg, picture }
}

impl Face {
    /// It has a glyph of its own, not the desktop's grid: the app is known.
    pub(super) fn known(&self) -> bool {
        self.picture.is_some() || self.icon != Icon::Grid
    }

    /// As a disc at `r` with a glyph `glyph` px across, light along its top
    /// edge (the kit's `.crow .app`).
    pub(super) fn disc(self, c: &mut Ctx, id: &str, r: RectF, glyph: f32) {
        let plate = PlateStyle { rim: Color::WHITE.with_alpha(0.3), ..self.plate };
        Face { plate, ..self }.draw(c, id, r, r.w / 2.0, glyph);
    }
}

impl Face {
    /// At `r`, rounded by `radius`, with a glyph `glyph` px across.
    pub(super) fn draw(self, c: &mut Ctx, id: &str, r: RectF, radius: f32, glyph: f32) {
        match self.picture {
            Some(bitmap) => c.prims.push(Prim::Bitmap { rect: r, bitmap, src: None }),
            None => {
                c.plate(id, r, PlateStyle { radius, ..self.plate });
                let g = glyph;
                c.icon(RectF::new(r.x + (r.w - g) / 2.0, r.y + (r.h - g) / 2.0, g, g), self.icon, self.fg);
            }
        }
    }
}

/// Right pill: agents, separator, clock and date, separator, power button.
/// Drawing in to the minimal bar, the agents and the date fade where they
/// are and the pill narrows to the clock and the power button: the clock
/// moves to the pill's new left edge, the power button stays.
fn right_pill(c: &mut Ctx, m: &mut dyn Measure) -> RectF {
    let Line { y, h: pill_h, mid } = line(c);
    let z = c.input.zone;
    let inset = c.input.theme.shell.screen_inset;
    let power_btn = c.shell().power_button;
    let away = c.input.bar_away;
    let way = away.way.clamp(0.0, 1.0);
    let small = c.ts(12.0, 500, c.text_color());
    let text_y = mid - 12.0 * 1.3 / 2.0;
    let date_style = c.ts(12.0, 400, c.text2());
    let clock_w = m.text_width(c.input.clock, &small);
    let date_w = m.text_width(c.input.date, &date_style);
    let count = c.input.agents.count.to_string();
    let count_style = c.ts(12.0, 600, c.text_color());
    let count_w = m.text_width(&count, &count_style);
    // From the pill's left edge to the clock, and from the clock to the power button.
    let before = lerp(6.0 + 20.0 + 7.0 + count_w + 12.0 + 1.0 + 12.0, MIN_PAD, way);
    let date_part = lerp(7.0 + date_w, 0.0, way);
    // Фокус on: its glyph before the clock, in the clock's place to click.
    let focus = c.input.focus.map(super::control::focus_icon);
    let focus_w = if focus.is_some() { FOCUS_ICON + 6.0 } else { 0.0 };
    let right_w = before + focus_w + clock_w + date_part + 12.0 + 1.0 + 6.0 + power_btn + 5.0;
    let right = RectF::new(z.x + z.w - inset - right_w, y, right_w, pill_h);
    c.glass_pane("bar-right", right, pill_h / 2.0, &c.glass_drops());
    // Lit while it is open; the light goes as soon as it closes.
    if BarLit::of(c.input).control {
        // `.pill.lit`: the pill the control centre grew from, ringed 1.5 px in the accent at 55 %.
        let lit = RectF::new(right.x - 1.5, right.y - 1.5, right.w + 3.0, right.h + 3.0);
        let ring = c.accent()[1].with_alpha(0.55);
        c.plate("bar-right-lit", lit, PlateStyle { ring, ring_w: 1.5, ..PlateStyle::fill(lit.h / 2.0, Color::TRANSPARENT, Color::TRANSPARENT) });
    }
    if !away.gone() {
        let from = c.prims.len();
        let mut x = right.x + 6.0;
        let agents_hit = Hit { rect: RectF::new(right.x, y, 6.0 + 20.0 + 7.0 + count_w + 9.0, pill_h), action: Action::OpenBrain };
        let hovered = c.hovered(agents_hit.rect, &agents_hit.action);
        agents(c, x, mid, count, count_w, count_style, hovered);
        if away.live() {
            c.hits.push(agents_hit);
        }
        x += 20.0 + 7.0 + count_w + 12.0;
        c.plate("bar-sep2", RectF::new(x, mid - 8.0, 1.0, 16.0), PlateStyle::fill(0.5, c.pal().line, c.pal().line));
        c.fade_from(from, away.alpha);
    }
    let x = right.x + before + focus_w;
    // The clock and the date open the control centre (Super+C).
    let clock_hit = Hit { rect: RectF::new(x - focus_w - 11.0, y, focus_w + clock_w + date_part + 22.0, pill_h), action: Action::ToggleControl };
    if c.hovered(clock_hit.rect, &clock_hit.action) {
        c.hover_plate("bar-clock-hover", RectF::new(x - focus_w - 6.0, mid - 12.0, focus_w + clock_w + date_part + 12.0, 24.0));
    }
    c.hits.push(clock_hit);
    if let Some(icon) = focus {
        // As the bar's other glyphs (Wi‑Fi, sound): in the text's colour.
        c.icon(RectF::new(x - focus_w, mid - FOCUS_ICON / 2.0, FOCUS_ICON, FOCUS_ICON), icon, c.text_color());
    }
    c.text((x, text_y), c.input.clock, small);
    if !away.gone() {
        let from = c.prims.len();
        c.text((x + clock_w + 7.0, text_y), c.input.date, date_style);
        c.fade_from(from, away.alpha);
    }
    let power = RectF::new(right.x + right.w - 5.0 - power_btn, mid - power_btn / 2.0, power_btn, power_btn);
    c.plate("bar-sep3", RectF::new(power.x - 6.0 - 1.0, mid - 8.0, 1.0, 16.0), PlateStyle::fill(0.5, c.pal().line, c.pal().line));
    let power_hit = Hit { rect: RectF::new(power.x - 7.0, y, right.x + right.w - power.x + 7.0, pill_h), action: Action::OpenPower };
    if BarLit::of(c.input).power {
        c.glass_round("bar-power", power, false, false, nova_paint::Press::REST);
    } else if c.hovered(power_hit.rect, &power_hit.action) {
        c.hover_plate("bar-power-hover", power);
    }
    c.icon(RectF::new(power.x + 5.0, power.y + 5.0, 14.0, 14.0), Icon::Power, c.text_color());
    c.hits.push(power_hit);
    right
}

/// The agent indicator at `x` (prototype `#agentInd`): Nova's icon and how
/// many sessions there are. While an agent works or waits for an answer it
/// sits on a chip, and a ring runs around the icon.
fn agents(c: &mut Ctx, x: f32, mid: f32, count: String, count_w: f32, style: TextStyle, hovered: bool) {
    let view = c.input.agents;
    let violet = c.violet();
    // `padding: 0 9px 0 3px; height: 26px` around the icon and the count.
    let capsule = RectF::new(x - 3.0, mid - 13.0, 3.0 + 20.0 + 7.0 + count_w + 9.0, 26.0);
    if view.busy {
        c.raised("bar-agents-busy", capsule, c.chip(13.0), &c.chip_drops());
    } else if hovered {
        c.hover_plate("bar-agents-hover", capsule);
    }
    c.raised("bar-agent", RectF::new(x, mid - 10.0, 20.0, 20.0), c.gradient(10.0, violet), &c.glow(c.input.theme.glow.pill, violet[1]));
    c.icon(RectF::new(x + 4.0, mid - 6.0, 12.0, 12.0), Icon::Spark, c.on_accent());
    if view.busy {
        // `.ico::after`: a 1.5 px ring 3 px out, its top quarter bright; on
        // the violet chip of the dark theme the bright quarter takes the
        // light end of the violet, or it would not show.
        let ring = RectF::new(x - 3.0, mid - 13.0, 26.0, 26.0);
        let agent = c.input.theme.accent.agent_from;
        let arc = if c.dark() { violet[0] } else { agent };
        c.icon(ring, Icon::Ring, agent.with_alpha(0.25));
        c.icon(ring, Icon::Arc(view.spin % 360), arc);
    }
    c.text((x + 20.0 + 7.0, mid - 12.0 * 1.3 / 2.0), count, style);
    if view.lent > 0 {
        // The user's desktop is lent to a task (`nova_agent::user_desk`): a warning dot on the icon's corner while it lasts.
        let dot = RectF::new(x + 13.0, mid - 11.0, 9.0, 9.0);
        let ring = c.pal().window;
        c.plate("bar-agents-lent", dot, PlateStyle { ring, ring_w: 1.5, ..PlateStyle::fill(4.5, c.input.theme.accent.warning, c.input.theme.accent.warning) });
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    #[test]
    fn the_focused_app_is_named_as_the_dock_names_it() {
        let look = |app_id: &str, name: &str| AppLook { app_id: app_id.into(), name: name.into(), icon: None };
        let looks = [look("steam_app_default", "Battle.net"), look("nova-files", "Files"), look("nova-view", "Preview"), look("empty", "")];
        assert_eq!(window_app_name("steam_app_default", &looks), "Battle.net", "a Windows program by its .exe");
        assert_eq!(window_app_name("nova-files", &looks), "Файлы", "NovaOS's own name wins");
        assert_eq!(window_app_name("nova-view", &looks), "Просмотр", "not its .desktop file's Name[en] (#2135)");
        assert_eq!(window_app_name("empty", &looks), "empty", "no name in the look");
        assert_eq!(window_app_name("gimp", &looks), "gimp", "no look yet");
    }

    #[test]
    fn a_desktop_of_its_own_wears_its_apps_name_and_switches_like_the_others() {
        let t = theme();
        let own = [(3, "nova-monitor")];
        let s = build(&ShellInput { workspaces: 4, active_workspace: 3, own_desks: &own, ..input(&t, &[]) }, &mut Mono);
        assert!(texts(&s).contains(&"Мониторинг") && !texts(&s).contains(&"4"), "named, not numbered");
        assert!(texts(&s).contains(&"3"));
        let three = s.hits.iter().find(|h| h.action == Action::SwitchWorkspace(2)).unwrap().rect;
        let lit = plate(&s, "desk-3").expect("lit: it is shown");
        assert!(lit.w > 60.0 && lit.x >= three.x + three.w, "wider, after the numbered ones: {lit:?}");
        assert!(s.hits.iter().any(|h| h.action == Action::SwitchWorkspace(3) && h.rect == lit));
        let said = |i| super::super::access::describe(&s, s.hits.iter().find(|h| h.action == Action::SwitchWorkspace(i)).unwrap().rect, &Action::SwitchWorkspace(i));
        assert_eq!(said(3).map(|(_, l)| l).as_deref(), Some("Мониторинг"), "named so for screen readers too");
        assert_eq!(said(0).map(|(_, l)| l).as_deref(), Some("Рабочий стол 1"));
    }

    #[test]
    fn the_agent_indicator_counts_sessions_and_spins_while_one_works() {
        let t = theme();
        let calm = build(&ShellInput { agents: AgentsView { count: 2, ..Default::default() }, ..input(&t, &[]) }, &mut Mono);
        assert!(texts(&calm).contains(&"2"));
        assert!(plate(&calm, "bar-agents-busy").is_none());
        assert!(!calm.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Arc(_), .. })), "no ring while all is quiet");
        let icon = plate(&calm, "bar-agent").unwrap();
        assert_eq!(calm.hit_test(icon.x + 10.0, icon.y + 10.0), Some(&Action::OpenBrain), "the sessions are in Помощник");
        let hit = calm.hits.iter().find(|h| h.action == Action::OpenBrain && h.rect.y < 100.0).unwrap().clone();
        let lit = build(&ShellInput { hover: Some(&hit), agents: AgentsView { count: 2, ..Default::default() }, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&lit, "bar-agents-hover").is_some(), "it lights up as the other bar buttons do");
        assert!(plate(&calm, "bar-agents-lent").is_none(), "no mark while the user's desktop is the user's own");
        let lent = build(&ShellInput { agents: AgentsView { count: 2, lent: 1, ..Default::default() }, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&lent, "bar-agents-lent").is_some(), "a mark while a task holds the user's desktop");
        assert!(plate(&lit, "dock-tip").is_none(), "and lifts no dock icon of the same action");

        let busy = build(&ShellInput { agents: AgentsView { count: 1, busy: true, spin: 96, ..Default::default() }, ..input(&t, &[]) }, &mut Mono);
        let chip = plate(&busy, "bar-agents-busy").expect("a chip under the indicator");
        assert!(chip.x < icon.x && chip.x + chip.w > icon.x + icon.w);
        assert!(busy.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Arc(96), rect, .. } if rect.w > icon.w)), "the ring around the icon");
        assert_eq!(plate(&busy, "bar-right"), plate(&calm, "bar-right"), "the pill keeps its size");
    }

    #[test]
    fn the_left_pill_opens_the_service_wifi_and_sound_in_turn() {
        let t = theme();
        let s = build(&input(&t, &[]), &mut Mono);
        let left = plate(&s, "bar-left").unwrap();
        let mut pops: Vec<(Action, RectF)> = s.hits.iter().filter(|h| matches!(h.action, Action::OpenPop(_) | Action::NextLayout)).map(|h| (h.action.clone(), h.rect)).collect();
        pops.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        let order: Vec<&Action> = pops.iter().map(|(a, _)| a).collect();
        assert_eq!(order, [&Action::OpenPop(PopKind::Agents), &Action::OpenPop(PopKind::Wifi), &Action::OpenPop(PopKind::Sound), &Action::NextLayout]);
        assert_eq!(pops[0].1.x, left.x, "the first takes the pill's edge");
        for pair in pops.windows(2) {
            assert_eq!(pair[0].1.x + pair[0].1.w, pair[1].1.x, "no gap between them: {pair:?}");
        }
        let icons: Vec<(Icon, f32)> = s.prims.iter().filter_map(|p| match p { Prim::Icon { icon: i @ (Icon::Spark | Icon::Wifi | Icon::Volume), rect, .. } if rect.y < 60.0 && rect.x < 200.0 => Some((*i, rect.x)), _ => None }).collect();
        assert_eq!(icons, [(Icon::Spark, left.x + 12.0), (Icon::Wifi, left.x + 42.0), (Icon::Volume, left.x + 72.0)]);
        let hit = s.hits.iter().find(|h| h.action == Action::OpenPop(PopKind::Agents)).unwrap().clone();
        let lit = build(&ShellInput { hover: Some(&hit), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&lit, "bar-agentd-hover").is_some() && plate(&lit, "bar-wifi-hover").is_none());
    }

    #[test]
    fn focus_on_wears_its_glyph_before_the_clock() {
        let t = theme();
        let glyph = |s: &Scene| s.prims.iter().find_map(|p| match p { Prim::Icon { icon: i @ (Icon::Moon | Icon::Bed), rect, .. } if rect.y < 60.0 => Some((*i, *rect)), _ => None });
        let clock_x = |s: &Scene| s.prims.iter().find_map(|p| match p { Prim::Text { pos, text, .. } if text == "02:05" => Some(pos.0), _ => None }).unwrap();
        let off = build(&input(&t, &[]), &mut Mono);
        assert_eq!(glyph(&off), None, "off: nothing new in the bar");
        let on = build(&ShellInput { focus: Some(FocusMode::DoNotDisturb), ..input(&t, &[]) }, &mut Mono);
        let (icon, r) = glyph(&on).expect("the moon");
        assert_eq!(icon, Icon::Moon);
        assert_eq!(r.x + FOCUS_ICON + 6.0, clock_x(&on), "right before the clock");
        assert_eq!(plate(&on, "bar-right").unwrap().w, plate(&off, "bar-right").unwrap().w + FOCUS_ICON + 6.0, "the pill makes room");
        assert_eq!(on.hit_test(r.x + 7.0, r.y + 7.0), Some(&Action::ToggleControl), "a click opens the control centre, as the clock's");
        let sleep = build(&ShellInput { focus: Some(FocusMode::Sleep), ..input(&t, &[]) }, &mut Mono);
        assert_eq!(glyph(&sleep).map(|g| g.0), Some(Icon::Bed), "each mode its own glyph");
    }

    #[test]
    fn the_minimal_bar_keeps_the_clock_and_the_power_button() {
        let t = theme();
        let bar_hits = |s: &Scene| -> Vec<Action> { s.hits.iter().filter(|h| h.rect.y < 60.0 && !matches!(h.action, Action::Layers(_))).map(|h| h.action.clone()).collect() };
        let full = build(&input(&t, &[]), &mut Mono);
        let min = build(&ShellInput { bar_away: Away::GONE, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&min, "bar-left").is_none() && plate(&min, "bar-center").is_none(), "the left and middle pills are gone");
        assert_eq!(bar_hits(&min), [Action::OpenPower, Action::ToggleControl], "only the power button and the clock take clicks");
        assert!(texts(&min).contains(&"02:05") && !texts(&min).contains(&"сб, 24 окт."), "the clock stays, the date goes");
        assert!(plate(&min, "bar-agent").is_none() && plate(&min, "bar-sep2").is_none());
        let (wide, narrow) = (plate(&full, "bar-right").unwrap(), plate(&min, "bar-right").unwrap());
        assert!(narrow.w < wide.w - 60.0 && narrow.x + narrow.w == wide.x + wide.w, "it draws in to its right end");
        let clock = min.prims.iter().find_map(|p| match p { Prim::Text { pos, text, .. } if text == "02:05" => Some(pos.0), _ => None }).unwrap();
        assert_eq!(clock, narrow.x + MIN_PAD);
        assert_eq!(plate(&min, "bar-sep3").map(|r| r.x + r.w - (narrow.x + narrow.w)), plate(&full, "bar-sep3").map(|r| r.x + r.w - (wide.x + wide.w)), "the power button stays put");

        let half = build(&ShellInput { bar_away: Away { way: 0.5, alpha: 0.3 }, ..input(&t, &[]) }, &mut Mono);
        let (home, going) = (plate(&full, "bar-left").unwrap(), plate(&half, "bar-left").unwrap());
        assert!((going.w - home.w * lerp(1.0, SHRINK, 0.5)).abs() < 1e-3, "half way it is shrinking: {} of {}", going.w, home.w);
        assert!((going.x + going.w / 2.0 - (home.x + home.w / 2.0)).abs() < 1e-3, "about its centre");
        assert!(half.prims.contains(&Prim::Opacity(0.3)), "and fading");
        assert!(!bar_hits(&half).contains(&Action::NextLayout), "it takes no clicks on its way");
        assert!(bar_hits(&build(&ShellInput { bar_away: Away { way: 0.4, alpha: 0.6 }, ..input(&t, &[]) }, &mut Mono)).contains(&Action::NextLayout), "nor once more than half back");
    }

    #[test]
    fn a_running_game_session_is_one_more_place_after_the_desktops() {
        let t = theme();
        let off = build(&input(&t, &[]), &mut Mono);
        assert!(!off.hits.iter().any(|h| h.action == Action::ShowGame), "off: no gamepad");
        let game = GameView { installed: true, on: true, shown: true };
        let on = build(&ShellInput { game, ..input(&t, &[]) }, &mut Mono);
        let pad = on.hits.iter().find(|h| h.action == Action::ShowGame).expect("the gamepad").rect;
        let last = on.hits.iter().filter(|h| h.action == Action::SwitchWorkspace(2)).map(|h| h.rect).next().unwrap();
        assert_eq!((pad.x, pad.w, pad.y), (last.x + 27.0, 24.0, last.y), "a desktop's place after the last one");
        let (a, b) = (plate(&off, "bar-center").unwrap(), plate(&on, "bar-center").unwrap());
        assert_eq!(b.w, a.w + 27.0, "the pill makes room for it");
        assert!(on.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Gamepad, .. })));
        let starting = build(&ShellInput { game: GameView { shown: false, ..game }, ..input(&t, &[]) }, &mut Mono);
        assert!(!starting.hits.iter().any(|h| h.action == Action::ShowGame), "starting: nothing to go to yet");
    }

    #[test]
    fn an_app_of_its_own_wears_its_icon_in_the_middle_pill() {
        let t = theme();
        let tg = WinInfo { app_id: "org.telegram.desktop._1f".into(), title: "Telegram".into(), ..win(1, true) };
        let unknown = build(&input(&t, std::slice::from_ref(&tg)), &mut Mono);
        assert!(plate(&unknown, "bar-appdot").is_some(), "without a look: the grey square");
        let icon = Bitmap::new(1, 1, vec![255; 4]);
        let looks = [AppLook { app_id: tg.app_id.clone(), name: "Telegram".into(), icon: Some(icon.clone()) }];
        let s = build(&ShellInput { looks: &looks, ..input(&t, std::slice::from_ref(&tg)) }, &mut Mono);
        assert!(plate(&s, "bar-appdot").is_none());
        let pictures: Vec<RectF> = s.prims.iter().filter_map(|p| match p { Prim::Bitmap { rect, bitmap, .. } if *bitmap == icon => Some(*rect), _ => None }).collect();
        assert!(pictures.iter().any(|r| r.w == 18.0), "its icon in the pill: {pictures:?}");
        assert!(texts(&s).contains(&"Telegram"));
    }
}
