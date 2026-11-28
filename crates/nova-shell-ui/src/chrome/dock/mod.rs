// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dock: the apps NovaOS offers, the running apps it has no icon of its
//! own for, Nova and «Программы». Programs that are not NovaOS's own wear
//! their real icon ([`AppLook`]), a glyph until NovaOS has found it; the
//! terminal is NovaOS's own and keeps its round glyph. A dot tells where an app has windows, a
//! starting app hops, a hovered icon lifts with its name over it — or,
//! with «Увеличение» (Settings → Стол и Док), the icons near the pointer
//! grow and the dock spreads ([`magnify`]). Hidden it slides down by its
//! height and 32 px more, fading as it goes.

mod magnify;

pub use magnify::{peak as magnify_peak, Lens, DEFAULT_SIZE as MAGNIFY_SIZE};

use super::*;
use magnify::Piece;

pub(super) struct DockApp {
    pub(super) name: &'static str,
    pub(super) icon: Icon,
    pub(super) colors: AppColors,
    /// The dock draws the glyph in the mode's secondary text color, like
    /// «Программы» next to it.
    pub(super) muted: bool,
    /// A program of its own (Chrome, Claude): it wears the icon its
    /// .desktop file gives, when NovaOS has found it ([`nova_apps::dock_looks`]).
    pub(super) real: bool,
    pub(super) action: Action,
    /// The windows it claims; none for an entry without an app yet.
    pub(super) entry: Option<DockEntry>,
}

pub(super) fn dock_apps(theme: &Theme) -> Vec<DockApp> {
    let a = &theme.apps;
    let app = |name, icon, colors: &AppColors, action, entry| DockApp { name, icon, colors: colors.clone(), muted: false, real: false, action, entry };
    let real = |app: DockApp| DockApp { real: true, ..app };
    vec![
        app("Файлы", Icon::Folder, &a.files, Action::OpenFiles, Some(DockEntry::Files)),
        real(app("Браузер", Icon::Globe, &a.browser, Action::Launch("browser"), Some(DockEntry::Browser))),
        app("Терминал", Icon::Terminal, &a.terminal, Action::Launch("terminal"), Some(DockEntry::Terminal)),
        real(app("Claude", Icon::Agent, &a.claude, Action::Launch("claude"), Some(DockEntry::Claude))),
        app("Редактор", Icon::Code, &a.editor, Action::OpenEditor, Some(DockEntry::Editor)),
        app("Мониторинг", Icon::Pulse, &a.monitor, Action::OpenMonitor, Some(DockEntry::Monitor)),
        DockApp { muted: true, ..app("Настройки", Icon::Gear, &a.settings, Action::Settings(SettingsAction::Open), Some(DockEntry::Settings)) },
    ]
}

/// The real icon `app` wears, if it wears one and NovaOS has found it:
/// that of `running` (the app id of one of its windows) first, else of the
/// first of its app ids with one (Chrome before Firefox).
pub(super) fn picture(looks: &[AppLook], app: &DockApp, running: Option<&str>) -> Option<Bitmap> {
    if !app.real {
        return None;
    }
    let icon = |id: &str| looks.iter().find(|l| l.app_id == id).and_then(|l| l.icon.clone());
    let entry = app.entry?;
    running.filter(|id| entry.claims(id)).map(base_app_id).and_then(icon).or_else(|| entry.app_ids().iter().find_map(|id| icon(id)))
}

/// The dock icon that stands for the windows of `app_id`, by what a click
/// on it does: one of the dock's own apps, or the icon of a running app
/// after the separator. `None` for a window without an app id.
pub fn dock_action(app_id: &str) -> Option<Action> {
    Some(match DockEntry::of(app_id) {
        _ if app_id.is_empty() => return None,
        Some(DockEntry::Files) => Action::OpenFiles,
        Some(DockEntry::Browser) => Action::Launch("browser"),
        Some(DockEntry::Terminal) => Action::Launch("terminal"),
        Some(DockEntry::Claude) => Action::Launch("claude"),
        Some(DockEntry::Editor) => Action::OpenEditor,
        Some(DockEntry::Monitor) => Action::OpenMonitor,
        Some(DockEntry::Settings) => Action::Settings(SettingsAction::Open),
        Some(DockEntry::Brain) => Action::OpenBrain,
        Some(DockEntry::Programs) => Action::OpenApps,
        None => Action::FocusApp(app_id.into()),
    })
}

/// Where an app has windows: on the desktop shown (a bright dot), only on
/// other desktops (a pale one), or nowhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    Here,
    Elsewhere,
    No,
}

/// How a dock icon looks.
#[allow(clippy::large_enum_variant)] // nearly every face is a picture: a box would only add an allocation per icon per frame
enum Face {
    /// A round plate with a line glyph.
    Glyph { style: PlateStyle, icon: Icon, fg: Color },
    /// The app's own icon.
    Picture(Bitmap),
    /// An app without an icon NovaOS can read: its first letter on a disc.
    Letter { fill: [Color; 2], letter: String },
}

/// One icon of the dock.
struct Item {
    /// Id of its plates.
    key: String,
    /// What its tooltip says.
    label: String,
    face: Face,
    action: Action,
    /// Where its app has windows (the dot under the icon).
    open: Open,
    /// How high it hops while its app starts.
    lift: f32,
}

#[allow(clippy::large_enum_variant)] // a frame's dozen slots are nearly all icons: boxing them would only allocate
enum Slot {
    Icon(Item),
    Separator,
}

/// What a dock too wide for the zone keeps clear at each side of it.
const EDGE: f32 = 8.0;
/// The least a dock too wide is drawn at, of its own size: smaller, its
/// icons could not be told apart or hit.
const SMALLEST: f32 = 0.4;

/// Lay the dock out and draw it; where the pointer magnifies it comes
/// back ([`Scene::dock`]): the dock and the grown icons over it, down to
/// the bottom of the zone. None while it is on its way out.
pub(super) fn dock(c: &mut Ctx, m: &mut dyn Measure) -> Option<RectF> {
    let z = c.input.zone;
    let sh = c.shell();
    let slots = slots(c);
    let icons = slots.iter().filter(|s| matches!(s, Slot::Icon(_))).count() as f32;
    let seps = slots.len() as f32 - icons;
    let wide = |k: f32| k * (sh.dock_pad * 2.0 + icons * sh.dock_icon + (slots.len() - 1) as f32 * sh.dock_gap) + seps;
    // A dock wider than the zone is drawn smaller, icons and gaps alike,
    // to fit it with [`EDGE`] at each side (#1036): centred at its own
    // size, its end icons were off the screen and out of reach.
    let room = z.w - 2.0 * EDGE;
    let k = if wide(1.0) > room { ((room - seps) / (wide(1.0) - seps)).clamp(SMALLEST, 1.0) } else { 1.0 };
    let (icon_size, gap, pad) = (sh.dock_icon * k, sh.dock_gap * k, sh.dock_pad * k);
    let width = wide(k);
    let h = c.input.theme.shell.dock_height;
    let away = c.input.dock_away;
    let down = (away.way * (h + AWAY_BELOW)).round();
    let y = z.y + z.h - c.input.theme.shell.dock_bottom - h + down;
    // Padding, the slots with gaps between them, padding: slot `i` is piece `1 + 2 i`.
    let mut row = vec![Piece { len: pad, grows: false }];
    for (i, slot) in slots.iter().enumerate() {
        if i > 0 {
            row.push(Piece { len: gap, grows: false });
        }
        let grows = matches!(slot, Slot::Icon(_));
        row.push(Piece { len: if grows { icon_size } else { 1.0 }, grows });
    }
    row.push(Piece { len: pad, grows: false });
    let lens = c.input.dock_lens;
    let mut laid = magnify::lay(&row, z.x + (z.w - width) / 2.0, lens, magnify::REACH * (icon_size + gap));
    // A grown dock that fits the zone stays in it, moving in and letting the
    // pointer's icon slip under it a little (centred, it grows about as
    // much each way, so this hardly ever moves it); one wider than the zone
    // is as off its ends as at rest.
    let (left, right) = (laid[0].x, laid.last().map_or(0.0, |p| p.x + p.len));
    let shift = if right - left <= z.w { (z.x - left).max(0.0) + (z.x + z.w - right).min(0.0) } else { 0.0 };
    laid.iter_mut().for_each(|p| p.x += shift);
    let (left, right) = (left + shift, right + shift);
    let rect = RectF::new(left, y, right - left, h);
    let (prims, hits) = (c.prims.len(), c.hits.len());
    c.glass_pane("dock", rect, sh.dock_radius, &c.glass_drops());
    // Icons stand on the line they stand on at rest and grow up from it.
    let base = rect.y + (h + icon_size) / 2.0;
    let mut top = rect.y;
    let mut seps = 0;
    for (slot, place) in slots.into_iter().zip(laid.iter().skip(1).step_by(2)) {
        match slot {
            Slot::Icon(item) => {
                // Grown by the bell, in the middle of its stretch of the row.
                let size = icon_size * place.scale;
                let r = RectF::new(place.x + (place.len - size) / 2.0, base - size, size, size);
                top = top.min(r.y);
                dock_icon(c, m, r, icon_size, rect, lens.enabled(), item);
            }
            Slot::Separator => {
                seps += 1;
                let id = if seps == 1 { "dock-sep".to_string() } else { format!("dock-sep{seps}") };
                c.plate(id, RectF::new(place.x + (place.len - 1.0) / 2.0, rect.y + (h - 36.0) / 2.0, 1.0, 36.0), PlateStyle::fill(0.5, c.pal().line, c.pal().line));
            }
        }
    }
    c.fade_from(prims, away.alpha);
    // On its way out it takes no clicks: the windows under it do.
    if !away.live() {
        c.hits.truncate(hits);
        return None;
    }
    Some(RectF::new(rect.x, top, rect.w, (z.y + z.h).max(rect.y + rect.h) - top))
}

/// NovaOS's apps, a separator, the running apps the dock has no icon of its
/// own for and another separator, Nova and «Программы».
fn slots(c: &Ctx) -> Vec<Slot> {
    let input = c.input;
    let icon_size = c.shell().dock_icon;
    let open = |entry: Option<DockEntry>| {
        let here = |a: &str| entry.is_some_and(|e| e.claims(a));
        if input.windows.iter().any(|w| here(&w.app_id)) || input.minimized.iter().any(|(_, a)| here(a)) {
            Open::Here
        } else if input.elsewhere.iter().any(|(_, a)| here(a)) {
            Open::Elsewhere
        } else {
            Open::No
        }
    };
    let mut slots = Vec::new();
    for app in dock_apps(input.theme) {
        let start = started(input, app.entry);
        // White apps sit on `--glass-strong`, which is dark in the dark theme.
        let style = if app.colors.fill[0] == Color::WHITE && c.dark() { c.glass_strong(icon_size / 2.0) } else { c.gradient(icon_size / 2.0, app.colors.fill) };
        let fg = if app.muted { c.text2() } else { app.colors.fg };
        let mut running = input.windows.iter().map(|w| w.app_id.as_str()).chain(input.minimized.iter().chain(input.elsewhere).map(|&(_, a)| a));
        let face = match picture(input.looks, &app, running.find(|a| app.entry.is_some_and(|e| e.claims(a)))) {
            Some(bitmap) => Face::Picture(bitmap),
            None => Face::Glyph { style, icon: app.icon, fg },
        };
        slots.push(Slot::Icon(Item {
            key: app.name.into(),
            label: app.name.into(),
            face,
            action: app.action,
            open: if start.is_some() { Open::Here } else { open(app.entry) },
            lift: start.map_or(0.0, bounce),
        }));
    }
    slots.push(Slot::Separator);
    let extras = extras(input);
    if !extras.is_empty() {
        for (app_id, open) in extras {
            let look = input.looks.iter().find(|l| l.app_id == app_id);
            let label = look.map_or_else(|| app_name(app_id), |l| l.name.clone());
            let face = match (own_face(input.theme, app_id), look.and_then(|l| l.icon.clone())) {
                (Some(own), _) => Face::Glyph { style: c.gradient(icon_size / 2.0, own.fill), icon: own.icon, fg: own.fg },
                (None, Some(bitmap)) => Face::Picture(bitmap),
                (None, None) => Face::Letter { fill: letter_fill(input.theme, &label), letter: label.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default() },
            };
            slots.push(Slot::Icon(Item { key: format!("app:{app_id}"), label, face, action: Action::FocusApp(app_id.into()), open, lift: 0.0 }));
        }
        slots.push(Slot::Separator);
    }
    // Nova: the System Brain chat, then every installed app.
    slots.push(Slot::Icon(Item {
        key: "nova".into(),
        label: "Помощник".into(),
        face: Face::Glyph { style: c.gradient(icon_size / 2.0, c.violet()), icon: Icon::Spark, fg: c.on_accent() },
        action: Action::OpenBrain,
        open: started(input, Some(DockEntry::Brain)).map_or_else(|| open(Some(DockEntry::Brain)), |_| Open::Here),
        lift: started(input, Some(DockEntry::Brain)).map_or(0.0, bounce),
    }));
    let chip = if c.dark() { c.glass_strong(icon_size / 2.0) } else { c.chip(icon_size / 2.0) };
    slots.push(Slot::Icon(Item {
        key: "apps".into(),
        label: "Программы".into(),
        face: Face::Glyph { style: chip, icon: Icon::Grid, fg: c.text2() },
        action: Action::OpenApps,
        open: started(input, Some(DockEntry::Programs)).map_or_else(|| open(Some(DockEntry::Programs)), |_| Open::Here),
        lift: started(input, Some(DockEntry::Programs)).map_or(0.0, bounce),
    }));
    slots
}

/// Seconds since the click that started `entry`'s app, while it has no window.
fn started(input: &ShellInput, entry: Option<DockEntry>) -> Option<f32> {
    input.starting.iter().find(|(s, _)| Some(*s) == entry).map(|&(_, t)| t)
}

/// Running apps the dock has no icon of its own for, in the order their
/// first windows opened, and where their windows are.
fn extras<'a>(input: &'a ShellInput) -> Vec<(&'a str, Open)> {
    let here = input.windows.iter().map(|w| (w.id, w.app_id.as_str(), true));
    let hidden = input.minimized.iter().map(|&(id, app_id)| (id, app_id, true));
    let there = input.elsewhere.iter().map(|&(id, app_id)| (id, app_id, false));
    let mut windows: Vec<_> = here.chain(hidden).chain(there).filter(|(_, a, _)| !a.is_empty() && !nova_apps::dock_claims(a)).collect();
    windows.sort_by_key(|(id, ..)| *id);
    let mut apps: Vec<(&str, Open)> = Vec::new();
    for (_, app_id, here) in windows {
        match apps.iter_mut().find(|(a, _)| *a == app_id) {
            Some((_, open)) if here => *open = Open::Here,
            Some(_) => {}
            None => apps.push((app_id, if here { Open::Here } else { Open::Elsewhere })),
        }
    }
    apps
}

/// An icon at `r` of the dock at `dock`, `base` px at rest. It hops while
/// its app starts; under the pointer, without magnification (`lens` off),
/// it grows with its name over it. Its dot and the place that takes the
/// click do not hop.
fn dock_icon(c: &mut Ctx, m: &mut dyn Measure, r: RectF, base: f32, dock: RectF, lens: bool, item: Item) {
    // Grown, the icon moves under the pointer between frames: the hit lit
    // is this icon's if it is its action ([`lit_by_action`]), or, for
    // Settings, which has another place in the top bar, its action in the dock.
    let hovered = c.input.hover.is_some_and(|h| h.action == item.action && (lit_by_action(&h.action) || h.rect.y + h.rect.h > dock.y));
    // `.app:hover`: translateY(-6px) scale(1.12), in whole pixels to stay sharp.
    let lift = hovered && !lens;
    let size = if lift { (r.w * 1.12).round() } else { r.w };
    let rise = if lift { 6.0 } else { 0.0 };
    let up = RectF::new(r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0 - rise - item.lift, size, size);
    let key = &item.key;
    // `.app`: 0 8px 18px -8px ws2, inset top highlight, inset 0 0 0 .5px hair-soft.
    let drops = if key == "nova" { c.glow(c.input.theme.glow.icon, c.violet()[1]) } else { [(8.0, 18.0, -8.0, c.pal().shadow)] };
    let rim = |c: &Ctx, style: PlateStyle| PlateStyle { radius: size / 2.0, rim: c.input.theme.chrome.dock_icon_rim, edge_in: Color::TRANSPARENT, ring: c.pal().hair_soft, ..style };
    // Glyphs and letters in whole pixels: a glyph is rasterized per size,
    // so a growing icon goes through a few sizes, each kept once drawn.
    match item.face {
        Face::Glyph { style, icon, fg } => {
            c.raised(format!("dock-{key}"), up, rim(c, style), &drops);
            let glyph = (22.0 * size / base).round();
            c.icon(RectF::new(up.x + (size - glyph) / 2.0, up.y + (size - glyph) / 2.0, glyph, glyph), icon, fg);
        }
        Face::Picture(bitmap) => c.prims.push(Prim::Bitmap { rect: up, bitmap, src: None }),
        Face::Letter { fill, letter } => {
            c.raised(format!("dock-{key}"), up, rim(c, c.gradient(size / 2.0, fill)), &drops);
            let st = c.ts((20.0 * size / base).round(), 600, c.on_accent());
            let lw = m.text_width(&letter, &st);
            c.text((up.x + (size - lw) / 2.0, up.y + (size - st.size * 1.3) / 2.0), letter, st);
        }
    }
    let dot = match item.open {
        Open::Here => Some(c.text2()),
        // `.dots i`: the desktops not shown, at opacity .4.
        Open::Elsewhere => Some(c.text2().with_alpha(c.text2().a * 0.4)),
        Open::No => None,
    };
    if let Some(dot) = dot {
        c.plate(format!("dock-{key}-dot"), RectF::new(r.x + r.w / 2.0 - 2.0, dock.y + dock.h - 9.0, 4.0, 4.0), PlateStyle::fill(2.0, dot, dot));
    }
    // A toast over the dock says more than a name.
    if hovered && c.input.toast.is_none() {
        tooltip(c, m, &item.label, r.x + r.w / 2.0, up.y - 8.0);
    }
    c.names.push((r, item.label));
    c.hits.push(Hit { rect: r, action: item.action });
}

/// `.app .tip`: the name of a hovered dock icon, centered on `cx`, its
/// bottom edge at `bottom`.
fn tooltip(c: &mut Ctx, m: &mut dyn Measure, label: &str, cx: f32, bottom: f32) {
    let style = c.ts(11.0, 500, c.text_color());
    let w = m.text_width(label, &style) + 18.0;
    let h = 22.0;
    let tip = RectF::new((cx - w / 2.0).round(), bottom - h, w.round(), h);
    let plate = if c.dark() { c.glass_strong(8.0) } else { c.chip(8.0) };
    c.raised("dock-tip", tip, plate, &c.chip_drops());
    c.text((tip.x + 9.0, tip.y + (h - 11.0 * 1.3) / 2.0), label, style);
}

/// Below its own height, how far down the dock slides to be out of sight
/// (the kit's «Док и верхняя панель»).
pub(super) const AWAY_BELOW: f32 = 32.0;

/// A starting app's dock icon hops this high, once per this many seconds.
pub(super) const BOUNCE: (f32, f32) = (16.0, 0.7);

/// How high a starting app's dock icon is `t` seconds after the click: hop
/// after hop, like a ball, as in macOS. Whole pixels keep the icon sharp.
pub(super) fn bounce(t: f32) -> f32 {
    let (height, period) = BOUNCE;
    (height * (std::f32::consts::PI * t / period).sin().abs()).round()
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    #[test]
    fn dock_is_centered_and_terminal_launches_foot() {
        let t = theme();
        let s = build(&input(&t, &[]), &mut Mono);
        let d = plate(&s, "dock").expect("dock plate");
        assert!((d.x + d.w / 2.0 - 960.0).abs() < 0.5);
        assert_eq!(s.hits.iter().filter(|h| h.action == Action::Launch("terminal")).count(), 1);
        assert_eq!(s.hits.iter().filter(|h| h.action == Action::Launch("browser")).count(), 1);
    }

    fn glyph_in(s: &Scene, at: RectF) -> Option<Icon> {
        s.prims.iter().find_map(|p| match p {
            Prim::Icon { rect, icon, .. } if rect.x >= at.x && rect.x < at.x + at.w && rect.y >= at.y && rect.y < at.y + at.h => Some(*icon),
            _ => None,
        })
    }

    fn dot_alpha(s: &Scene, key: &str) -> Option<f32> {
        s.prims.iter().find_map(|p| match p {
            Prim::Plate { id, style, .. } if *id == format!("dock-{key}-dot") => Some(style.top.a),
            _ => None,
        })
    }

    #[test]
    fn a_hidden_dock_slides_below_the_screen_fading_and_takes_no_clicks() {
        let t = theme();
        let home = build(&input(&t, &[]), &mut Mono);
        let rest = plate(&home, "dock").unwrap();
        assert!(!home.prims.iter().any(|p| matches!(p, Prim::Opacity(_))), "at home it is drawn as it is");
        let back = Away { way: 0.25, alpha: 0.4 };
        let s = build(&ShellInput { dock_away: back, ..input(&t, &[]) }, &mut Mono);
        let d = plate(&s, "dock").unwrap();
        assert_eq!(d.y - rest.y, ((t.shell.dock_height + AWAY_BELOW) / 4.0).round(), "a quarter of the way down");
        let fade = s.prims.iter().position(|p| *p == Prim::Opacity(0.4)).expect("a faded span");
        let at = s.prims.iter().position(|p| matches!(p, Prim::Plate { id, .. } if id == "dock")).unwrap();
        let end = s.prims.iter().rposition(|p| *p == Prim::Opacity(1.0)).unwrap();
        assert!(fade < at && at < end, "the dock is inside it");
        assert!(s.hits.iter().any(|h| h.action == Action::OpenApps), "most of the way back it takes clicks");
        let out = build(&ShellInput { dock_away: Away { way: 0.8, alpha: 0.1 }, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&out, "dock").is_some() && !out.hits.iter().any(|h| h.action == Action::OpenApps), "on its way out, no clicks");
        let gone = build(&ShellInput { dock_away: Away::GONE, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&gone, "dock").is_none(), "gone: not drawn at all");
        assert!(rest.y + t.shell.dock_height + AWAY_BELOW > 1080.0, "all the way down, its top is below the screen");
    }

    #[test]
    fn claude_desktop_window_lights_its_dock_dot_and_top_bar_icon() {
        let t = theme();
        let claude = WinInfo { app_id: "com.anthropic.Claude".into(), title: "Claude".into(), ..win(1, true) };
        let s = build(&input(&t, std::slice::from_ref(&claude)), &mut Mono);
        assert!(plate(&s, "dock-Claude-dot").is_some(), "running dot under Claude");
        let dot = plate(&s, "bar-appdot").expect("app dot in the top bar");
        assert_eq!(glyph_in(&s, dot), Some(Icon::Agent), "Claude's glyph, not the unknown app's grid");
        assert_eq!(glyph_in(&s, plate(&s, "dock-Claude").unwrap()), Some(Icon::Agent));
        assert_eq!(glyph_in(&s, plate(&s, "dock-nova").unwrap()), Some(Icon::Spark), "Nova keeps the spark");
    }

    #[test]
    fn programs_wear_their_real_icons_and_novaos_apps_their_glyphs() {
        let t = theme();
        let icons: Vec<Bitmap> = (0..4).map(|v| Bitmap::new(2, 2, vec![v; 16])).collect();
        let bitmap = |i: usize| icons[i].clone();
        let looks = [
            AppLook { app_id: "google-chrome".into(), name: "Google Chrome".into(), icon: Some(bitmap(1)) },
            AppLook { app_id: "firefox".into(), name: "Firefox".into(), icon: Some(bitmap(2)) },
            AppLook { app_id: "foot".into(), name: "Терминал".into(), icon: Some(bitmap(3)) },
            AppLook { app_id: "com.anthropic.Claude".into(), name: "Claude".into(), icon: None },
        ];
        let pictures = |s: &Scene| s.prims.iter().filter_map(|p| if let Prim::Bitmap { bitmap, .. } = p { Some(bitmap.clone()) } else { None }).collect::<Vec<_>>();
        let s = build(&ShellInput { looks: &looks, ..input(&t, &[]) }, &mut Mono);
        assert_eq!(pictures(&s), [bitmap(1)], "Chrome before Firefox");
        assert!(plate(&s, "dock-Браузер").is_none(), "no glyph plate under a real icon");
        assert_eq!(glyph_in(&s, plate(&s, "dock-Терминал").unwrap()), Some(Icon::Terminal), "the terminal keeps its glyph, not foot's square");
        assert_eq!(glyph_in(&s, plate(&s, "dock-Claude").expect("no icon found: its glyph")), Some(Icon::Agent));
        assert_eq!(glyph_in(&s, plate(&s, "dock-Файлы").unwrap()), Some(Icon::Folder), "NovaOS's own keep their faces");
        assert!(s.hits.iter().any(|h| h.action == Action::Launch("browser")), "a picture still launches");

        let fox = WinInfo { app_id: "firefox".into(), title: "Firefox".into(), ..win(2, true) };
        let s = build(&ShellInput { looks: &looks, ..input(&t, std::slice::from_ref(&fox)) }, &mut Mono);
        assert_eq!(pictures(&s), [bitmap(2), bitmap(2)], "the browser running wins, in the top bar (drawn first) too");
        assert!(plate(&s, "bar-appdot").is_none());
    }

    #[test]
    fn markup_running_wears_its_glyph_not_a_letter() {
        let t = theme();
        let ws = [WinInfo { app_id: "nova-shot".into(), title: "Снимок".into(), ..win(4, true) }];
        let s = build(&input(&t, &ws), &mut Mono);
        let r = plate(&s, "dock-app:nova-shot").expect("a running icon");
        assert_eq!(glyph_in(&s, r), Some(Icon::Markup));
        assert!(!texts(&s).contains(&"Р"), "no letter");
    }

    #[test]
    fn a_window_on_another_desktop_gets_a_pale_dot() {
        let t = theme();
        let elsewhere = [(WindowId(7), "google-chrome")];
        let s = build(&ShellInput { elsewhere: &elsewhere, ..input(&t, &[win(1, true)]) }, &mut Mono);
        let (here, there) = (dot_alpha(&s, "Терминал").expect("terminal here"), dot_alpha(&s, "Браузер").expect("browser elsewhere"));
        assert!(there < here * 0.5, "pale {there} vs bright {here}");
        assert_eq!(dot_alpha(&s, "Claude"), None, "no window anywhere: no dot");
    }

    #[test]
    fn a_minimized_window_keeps_a_bright_dot_and_its_icon() {
        let t = theme();
        let minimized = [(WindowId(7), "google-chrome"), (WindowId(8), "org.telegram.desktop")];
        let s = build(&ShellInput { minimized: &minimized, ..input(&t, &[win(1, true)]) }, &mut Mono);
        let (term, browser) = (dot_alpha(&s, "Терминал").unwrap(), dot_alpha(&s, "Браузер").expect("browser minimized"));
        assert_eq!(browser, term, "as bright as a window on screen");
        assert!(dot_alpha(&s, "app:org.telegram.desktop").is_some(), "a running app keeps its icon while minimized");
    }

    #[test]
    fn every_window_finds_the_icon_that_stands_for_it() {
        let t = theme();
        let ws = [WinInfo { app_id: "org.telegram.desktop".into(), ..win(4, true) }];
        let s = build(&input(&t, &ws), &mut Mono);
        let d = plate(&s, "dock").unwrap();
        let in_dock = |r: RectF| r.x >= d.x && r.x + r.w <= d.x + d.w && r.y >= d.y && r.y + r.h <= d.y + d.h;
        for app_id in ["foot", "nova-term-7", "google-chrome", "com.anthropic.Claude", "nova-files", "nova-brain", "org.telegram.desktop"] {
            let action = dock_action(app_id).unwrap();
            assert_eq!(s.hits.iter().filter(|h| h.action == action && in_dock(h.rect)).count(), 1, "{app_id}: {action:?}");
        }
        assert_eq!(dock_action(""), None);
    }

    #[test]
    fn starting_app_hops_with_its_dot_and_keeps_its_click_place() {
        let t = theme();
        let still = build(&input(&t, &[]), &mut Mono);
        assert!(plate(&still, "dock-Claude-dot").is_none());
        let rest = plate(&still, "dock-Claude").unwrap();
        // A quarter period after the click: half way up a hop.
        let starting = [(DockEntry::Claude, BOUNCE.1 / 4.0)];
        let s = build(&ShellInput { starting: &starting, ..input(&t, &[]) }, &mut Mono);
        let up = plate(&s, "dock-Claude").unwrap();
        assert!(up.y < rest.y - BOUNCE.0 / 2.0, "the icon is up: {} vs {}", up.y, rest.y);
        assert_eq!(up.y.fract(), 0.0, "whole pixels");
        assert!(plate(&s, "dock-Claude-dot").is_some(), "the dot shows at once");
        let hit = s.hits.iter().find(|h| h.action == Action::Launch("claude")).unwrap();
        assert_eq!(hit.rect, rest, "the click place does not move");
        assert_eq!(plate(&s, "dock-Терминал"), plate(&still, "dock-Терминал"), "other icons stay");
        assert_eq!(bounce(0.0), 0.0);
        assert_eq!(bounce(BOUNCE.1), 0.0, "each hop lands");
    }

    #[test]
    fn novaos_own_apps_hop_too_from_the_click_on() {
        let t = theme();
        let still = build(&input(&t, &[]), &mut Mono);
        for (entry, key) in [(DockEntry::Files, "dock-Файлы"), (DockEntry::Brain, "dock-nova"), (DockEntry::Programs, "dock-apps"), (DockEntry::Editor, "dock-Редактор"), (DockEntry::Monitor, "dock-Мониторинг")] {
            let starting = [(entry, BOUNCE.1 / 4.0)];
            let s = build(&ShellInput { starting: &starting, ..input(&t, &[]) }, &mut Mono);
            let (up, rest) = (plate(&s, key).unwrap(), plate(&still, key).unwrap());
            assert!(up.y < rest.y - BOUNCE.0 / 2.0, "{key} is up: {} vs {}", up.y, rest.y);
            assert!(plate(&s, &format!("{key}-dot")).is_some(), "{key}: the dot shows at once");
        }
    }

    #[test]
    fn running_apps_of_their_own_come_after_a_separator() {
        let t = theme();
        let tg = "org.telegram.desktop._d21aaf162271f749c45c72beab4e2b7c";
        let ws = [WinInfo { app_id: tg.into(), title: "Telegram".into(), ..win(5, true) }, win(1, false)];
        let elsewhere = [(WindowId(3), "org.gnome.Nautilus"), (WindowId(8), tg)];
        let icon = Bitmap::new(2, 2, vec![255; 16]);
        let looks = [AppLook { app_id: tg.into(), name: "Telegram".into(), icon: Some(icon.clone()) }];
        let s = build(&ShellInput { elsewhere: &elsewhere, looks: &looks, ..input(&t, &ws) }, &mut Mono);
        let focus = |app_id: &str| s.hits.iter().find(|h| h.action == Action::FocusApp(app_id.into())).map(|h| h.rect);
        let (nautilus, telegram) = (focus("org.gnome.Nautilus").expect("Nautilus"), focus(tg).expect("Telegram"));
        assert!(nautilus.x < telegram.x, "in the order their windows opened");
        let sep2 = plate(&s, "dock-sep2").expect("a second separator");
        let nova = plate(&s, "dock-nova").unwrap();
        assert!(plate(&s, "dock-sep").unwrap().x < nautilus.x && telegram.x < sep2.x && sep2.x < nova.x);
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Bitmap { bitmap, .. } if *bitmap == icon)), "Telegram wears its own icon");
        assert!(plate(&s, "dock-app:org.gnome.Nautilus").is_some(), "without one, a letter on a disc");
        assert!(texts(&s).contains(&"N"));
        assert!(dot_alpha(&s, "app:org.gnome.Nautilus").unwrap() < dot_alpha(&s, &format!("app:{tg}")).unwrap(), "Nautilus is on another desktop only");
        let bare = build(&input(&t, &[win(1, true)]), &mut Mono);
        assert!(plate(&bare, "dock-sep2").is_none(), "no apps of their own: one separator");

        let hit = Hit { rect: telegram, action: Action::FocusApp(tg.into()) };
        let lit = build(&ShellInput { hover: Some(&hit), elsewhere: &elsewhere, looks: &looks, ..input(&t, &ws) }, &mut Mono);
        assert!(plate(&lit, "dock-tip").is_some() && texts(&lit).contains(&"Telegram"), "its name from the .desktop file");
        let toast = build(&ShellInput { hover: Some(&hit), toast: Some(("…", 1.0)), elsewhere: &elsewhere, looks: &looks, ..input(&t, &ws) }, &mut Mono);
        assert!(plate(&toast, "dock-tip").is_none(), "a toast over the dock says more than a name");
    }

    #[test]
    fn magnified_icons_grow_where_they_take_clicks_and_the_dock_spreads() {
        let t = theme();
        let rest = build(&input(&t, &[]), &mut Mono);
        let (d0, term0) = (plate(&rest, "dock").unwrap(), plate(&rest, "dock-Терминал").unwrap());
        assert!(rest.dock.is_some_and(|z| z.y == d0.y && z.x == d0.x && z.y + z.h == 1080.0), "at rest: the dock down to the bottom");
        let at = term0.x + term0.w / 2.0;
        let lens = Lens { at, amount: 1.0, peak: 2.0 };
        let term_hit = rest.hits.iter().find(|h| h.action == Action::Launch("terminal")).unwrap().clone();
        let s = build(&ShellInput { dock_lens: lens, hover: Some(&term_hit), pointer: (at, term0.y + 4.0), ..input(&t, &[]) }, &mut Mono);
        let (d, term) = (plate(&s, "dock").unwrap(), plate(&s, "dock-Терминал").unwrap());
        assert!((term.w - 2.0 * term0.w).abs() < 1e-3, "twice its size: {}", term.w);
        assert!((term.x + term.w / 2.0 - at).abs() < 1e-3, "still under the pointer");
        assert_eq!(term.y + term.h, term0.y + term0.h, "it grows up from where it stands");
        assert!(d.w > d0.w && d.h == d0.h, "the dock spreads, its height stays");
        let hit = s.hits.iter().find(|h| h.action == Action::Launch("terminal")).unwrap();
        assert_eq!(hit.rect, term, "the click is taken where it is drawn, without a lift under the pointer");
        for h in s.hits.iter().filter(|h| h.rect.y + h.rect.h > d.y && h.rect.y < 1000.0 && dock_action_of(&h.action)) {
            assert!(h.rect.x >= d.x && h.rect.x + h.rect.w <= d.x + d.w, "{:?} inside the dock", h.action);
        }
        let tip = plate(&s, "dock-tip").expect("its name though the hit moved");
        assert!(tip.y + tip.h <= term.y - 8.0 + 0.5, "over the grown icon");
        let zone = s.dock.unwrap();
        assert!(zone.y <= term.y && zone.x == d.x && zone.w == d.w, "the zone takes the grown icons in");
        let dot = plate(&s, "dock-Терминал-dot");
        assert!(dot.is_none() || dot.is_some_and(|r| (r.x + 2.0 - at).abs() < 1e-3), "a dot follows its icon");
        let files = (plate(&rest, "dock-Файлы").unwrap(), plate(&s, "dock-Файлы").unwrap());
        assert!(files.1.x < files.0.x, "left of the pointer the icons move left");
        let away = build(&ShellInput { dock_lens: lens, dock_away: Away { way: 0.8, alpha: 0.1 }, ..input(&t, &[]) }, &mut Mono);
        assert!(away.dock.is_none(), "on its way out nothing magnifies");
    }

    fn dock_action_of(a: &Action) -> bool {
        matches!(a, Action::Launch(_) | Action::OpenFiles | Action::OpenEditor | Action::OpenMonitor | Action::OpenBrain | Action::OpenApps | Action::Unavailable(_) | Action::FocusApp(_))
    }

    #[test]
    fn with_magnification_on_a_hovered_icon_does_not_lift_but_without_it_does() {
        let t = theme();
        let rest = build(&input(&t, &[]), &mut Mono);
        let hit = rest.hits.iter().find(|h| h.action == Action::OpenFiles).unwrap().clone();
        let files = plate(&rest, "dock-Файлы").unwrap();
        // On, the pointer just come: nothing has grown yet, and nothing lifts.
        let lens = Lens { at: files.x + files.w / 2.0, amount: 0.0, peak: 1.5 };
        let on = build(&ShellInput { dock_lens: lens, hover: Some(&hit), ..input(&t, &[]) }, &mut Mono);
        assert_eq!(plate(&on, "dock-Файлы"), Some(files));
        assert!(plate(&on, "dock-tip").is_some());
        let off = build(&ShellInput { hover: Some(&hit), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&off, "dock-Файлы").unwrap().w > files.w, "off: the kit's hover lift");
    }

    #[test]
    fn a_dock_nearly_as_wide_as_the_screen_grows_without_leaving_it() {
        let t = theme();
        // Many apps of their own running: the dock all but fills a narrow screen.
        let ids: Vec<String> = (0..11).map(|i| format!("app.n{i}")).collect();
        let ws: Vec<WinInfo> = ids.iter().enumerate().map(|(i, a)| WinInfo { app_id: a.clone(), ..win(i as u64 + 1, i == 0) }).collect();
        let narrow = || ShellInput { output: (1300.0, 900.0), zone: RectF::new(0.0, 0.0, 1300.0, 900.0), ..input(&t, &ws) };
        let d0 = plate(&build(&narrow(), &mut Mono), "dock").unwrap();
        assert!(d0.x > 0.0 && d0.x < 80.0, "nearly as wide: {d0:?}");
        for k in 0..=40 {
            let at = d0.x + d0.w * k as f32 / 40.0;
            let s = build(&ShellInput { dock_lens: Lens { at, amount: 1.0, peak: 2.0 }, ..narrow() }, &mut Mono);
            let d = plate(&s, "dock").unwrap();
            assert!(d.x >= -1e-3 && d.x + d.w <= 1300.0 + 1e-3 && d.w > d0.w, "at {at}: {d:?}");
        }
    }

    /// #1036: more apps than a screen's width of icons.
    #[test]
    fn a_dock_wider_than_the_screen_is_drawn_smaller_to_fit_it() {
        let t = theme();
        let ids: Vec<String> = (0..30).map(|i| format!("app.n{i}")).collect();
        let ws: Vec<WinInfo> = ids.iter().enumerate().map(|(i, a)| WinInfo { app_id: a.clone(), ..win(i as u64 + 1, i == 0) }).collect();
        let s = build(&ShellInput { output: (1300.0, 900.0), zone: RectF::new(0.0, 0.0, 1300.0, 900.0), ..input(&t, &ws) }, &mut Mono);
        let d = plate(&s, "dock").unwrap();
        assert!(d.x >= EDGE - 1e-3 && d.x + d.w <= 1300.0 - EDGE + 1e-3, "inside the screen: {d:?}");
        let hits: Vec<RectF> = s.hits.iter().filter(|h| dock_action_of(&h.action) && h.rect.y > d.y - 60.0).map(|h| h.rect).collect();
        assert!(hits.len() >= 30, "every app takes clicks: {}", hits.len());
        assert!(hits.iter().all(|r| r.x >= 0.0 && r.x + r.w <= 1300.0 && r.w < t.shell.dock_icon), "each on the screen, smaller: {hits:?}");
        // One that fits is as it was.
        let rest = build(&input(&t, &ws[..3]), &mut Mono);
        assert_eq!(plate(&rest, "dock-Claude").unwrap().w, t.shell.dock_icon);
    }

    #[test]
    fn a_starting_app_hops_from_where_it_has_grown() {
        let t = theme();
        let rest = plate(&build(&input(&t, &[]), &mut Mono), "dock-Claude").unwrap();
        let lens = Lens { at: rest.x + rest.w / 2.0, amount: 1.0, peak: 2.0 };
        let grown = build(&ShellInput { dock_lens: lens, ..input(&t, &[]) }, &mut Mono);
        let g = plate(&grown, "dock-Claude").unwrap();
        let starting = [(DockEntry::Claude, BOUNCE.1 / 2.0)];
        let s = build(&ShellInput { dock_lens: lens, starting: &starting, ..input(&t, &[]) }, &mut Mono);
        let up = plate(&s, "dock-Claude").unwrap();
        assert_eq!((up.w, up.x), (g.w, g.x), "grown as without the hop");
        assert_eq!(g.y - up.y, BOUNCE.0, "and up by the whole hop at its top");
        let hit = s.hits.iter().find(|h| h.action == Action::Launch("claude")).unwrap();
        assert_eq!(hit.rect, g, "the click is taken where it has grown, not where it hops");
    }

    #[test]
    fn the_dock_alone_is_the_dock_of_the_whole_scene() {
        let t = theme();
        let ws = [WinInfo { app_id: "org.example.Tool".into(), ..win(1, true) }, win(2, false)];
        let rest = build(&input(&t, &ws), &mut Mono);
        let term = plate(&rest, "dock-Терминал").unwrap();
        let hit = rest.hits.iter().find(|h| h.action == Action::Launch("terminal")).unwrap().clone();
        let lens = Lens { at: term.x + 10.0, amount: 0.6, peak: 1.8 };
        let starting = [(DockEntry::Claude, 0.2)];
        let cases = [
            input(&t, &ws),
            ShellInput { dock_lens: lens, hover: Some(&hit), starting: &starting, ..input(&t, &ws) },
            ShellInput { dock_away: Away { way: 0.3, alpha: 0.5 }, hover: Some(&hit), ..input(&t, &ws) },
            ShellInput { dock_away: Away { way: 0.8, alpha: 0.1 }, ..input(&t, &ws) },
        ];
        for case in &cases {
            let whole = build(case, &mut Mono);
            let alone = build_dock(case, &mut Mono);
            let span = whole.parts.dock.clone().expect("the dock is drawn");
            assert_eq!(whole.prims[span], alone.prims[..], "the same prims, in the same order");
            assert_eq!(whole.dock, alone.dock);
            let dock_hits: Vec<_> = whole.hits.iter().filter(|h| alone.hits.contains(h)).collect();
            assert_eq!(dock_hits.len(), alone.hits.len(), "its clicks are the scene's");
        }
        let gone = ShellInput { dock_away: Away::GONE, ..input(&t, &ws) };
        assert_eq!(build(&gone, &mut Mono).parts.dock, None);
        assert!(build_dock(&gone, &mut Mono).prims.is_empty());
        let spans = &rest.parts.windows;
        assert_eq!(spans.iter().map(|(id, _)| id.0).collect::<Vec<_>>(), [1, 2], "each window, bottom first");
        assert!(spans.iter().all(|(id, r)| rest.prims[r.clone()].contains(&Prim::Content { window: *id })), "with its content");
        assert!(spans[0].1.end <= spans[1].1.start && spans[1].1.end <= rest.parts.dock.clone().unwrap().start);
    }
}
