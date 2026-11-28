// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sheets over the control centre's tiles (the kit's `.sheet`): Wi‑Fi,
//! Bluetooth, Звук, Фокус and Батарея (Питание on the mains). A sheet lies over the tiles, which fade to
//! 35 %; what can be done on it ([`sheet_items`]) is one list for the
//! pointer, the keyboard and the control socket. Звук lists the programs
//! that play under its outputs ([`super::streams`]); its other side, the
//! inputs, is [`ControlSheet::Mic`] ([`super::mic`]).

use super::*;
use super::super::network::{network_action, network_sub, SEARCHING};
use nova_paint::{Glass, Tint};
use super::mic;
use super::streams::{self, Share};
use super::supply::{self, Supply};
use nova_system::{DeviceKind, FocusMode, OutputKind, Part, PowerProfile};

/// Sheet geometry (`.sheet-in`, `.sh-head`, `.row-l`, `.bt-big`).
pub(super) mod sh {
    pub const PAD_X: f32 = 12.0;
    pub const TOP: f32 = 10.0;
    pub const BOTTOM: f32 = 12.0;
    pub const HEAD: f32 = 44.0;
    pub const ROW: f32 = 40.0;
    pub const RADIUS: f32 = 22.0;
    pub const BIG: f32 = 98.0;
    pub const SEG: f32 = 32.0;
    pub const BACK: f32 = 28.0;
    pub const RI: f32 = 26.0;
    pub const BAR: f32 = 12.0;
    pub const BAR_GAP: f32 = 5.0;
    pub const BARS_H: f32 = 56.0;
}

/// The sheets, each opened from its tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlSheet {
    Wifi,
    Bluetooth,
    /// The outputs, under the switch that mutes (the kit's `#volPop`).
    Sound,
    /// Звук's other side: the inputs, the microphones.
    Mic,
    Focus,
    Battery,
}

impl ControlSheet {
    /// The tile it grows from, hidden while it is open.
    pub fn tile(self) -> ControlTile {
        match self {
            ControlSheet::Wifi | ControlSheet::Bluetooth => ControlTile::Network,
            ControlSheet::Sound | ControlSheet::Mic => ControlTile::Sliders,
            ControlSheet::Focus => ControlTile::Focus,
            ControlSheet::Battery => ControlTile::Buttons,
        }
    }
}

/// An open sheet and where the keyboard is on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetView {
    pub kind: ControlSheet,
    /// An index into [`sheet_items`].
    pub ring: Option<usize>,
}

/// One line of a sheet (`.row-l`).
pub(super) struct Row {
    pub icon: Icon,
    pub label: String,
    pub right: String,
    pub lock: bool,
    pub sel: bool,
    pub dim: bool,
    pub action: Action,
}

impl Row {
    pub(super) fn new(icon: Icon, label: impl Into<String>, action: Action) -> Self {
        Row { icon, label: label.into(), right: String::new(), lock: false, sel: false, dim: false, action }
    }
}

/// A Bluetooth device's icon, by its kind.
pub(in crate::chrome) fn device_icon(kind: DeviceKind) -> Icon {
    match kind {
        DeviceKind::Headset => Icon::Headset,
        DeviceKind::Speaker => Icon::Volume,
        DeviceKind::Keyboard => Icon::Keyboard,
        DeviceKind::Mouse => Icon::Mouse,
        DeviceKind::Gamepad => Icon::Gamepad,
        DeviceKind::Watch => Icon::Clock,
        DeviceKind::Fitness => Icon::Pulse,
        DeviceKind::Computer | DeviceKind::Display => Icon::Monitor,
        DeviceKind::Phone | DeviceKind::Tag | DeviceKind::Other => Icon::Bluetooth,
    }
}

/// An output's icon, by what it is plugged into (the kit's `OUTS`).
fn output_icon(kind: OutputKind) -> Icon {
    match kind {
        OutputKind::Hdmi => Icon::Monitor,
        OutputKind::Bluetooth => Icon::Headset,
        OutputKind::Usb | OutputKind::Analog | OutputKind::Other => Icon::Volume,
    }
}

pub(in crate::chrome) fn focus_label(mode: FocusMode) -> (Icon, &'static str) {
    match mode {
        FocusMode::DoNotDisturb => (Icon::Moon, "Не беспокоить"),
        FocusMode::Work => (Icon::Briefcase, "Работа"),
        FocusMode::Sleep => (Icon::Bed, "Сон"),
        FocusMode::Personal => (Icon::User, "Личное"),
    }
}

/// The tile's line under «Фокус».
pub fn focus_name(mode: Option<FocusMode>) -> &'static str {
    mode.map_or("Выкл.", |m| focus_label(m).1)
}

pub(in crate::chrome) fn profile_label(p: PowerProfile) -> &'static str {
    match p {
        PowerProfile::Saver => "Экономия",
        PowerProfile::Balanced => "Баланс",
        PowerProfile::Performance => "Мощность",
    }
}

/// The switch in the head: Wi‑Fi and Bluetooth have one, when there is something to switch.
fn switch(kind: ControlSheet, view: &ControlView) -> Option<(bool, Action)> {
    match kind {
        ControlSheet::Wifi => view.system.wifi.ready().map(|w| (w.on, Action::System(SystemChange::Wifi(!w.on)))),
        ControlSheet::Bluetooth => view.system.bluetooth.ready().map(|b| (b.on, Action::System(SystemChange::Bluetooth(!b.on)))),
        // On while sound plays (`#muteSw`).
        ControlSheet::Sound => view.system.sound.ready().map(|s| (!s.muted, Action::System(SystemChange::Muted(!s.muted)))),
        _ => None,
    }
}

fn rows(kind: ControlSheet, view: &ControlView) -> Vec<Row> {
    match kind {
        ControlSheet::Wifi => match view.system.wifi.ready() {
            Some(w) if w.on => {
                let mut rows: Vec<Row> = w
                    .networks
                    .iter()
                    .map(|n| {
                        let mut r = Row::new(Icon::Wifi, &n.ssid, network_action(w, n));
                        (r.lock, r.sel) = (n.secure, n.connected);
                        if n.connected || w.joining.as_ref().is_some_and(|j| j.ssid == n.ssid) {
                            r.right = network_sub(w, n);
                        }
                        r
                    })
                    .collect();
                if w.scanning {
                    rows.push(Row { dim: true, ..Row::new(Icon::Wifi, SEARCHING, Action::Noop) });
                }
                // `.row-l.dim`: every network, the saved ones and a hidden one are in Settings → Wi‑Fi.
                rows.push(Row { dim: true, ..Row::new(Icon::Gear, "Настройки Wi‑Fi…", Action::Settings(SettingsAction::OpenAt(crate::chrome::settings_section::WIFI))) });
                rows
            }
            Some(_) => vec![Row { dim: true, ..Row::new(Icon::Wifi, "Wi‑Fi выключен", Action::Noop) }],
            None => vec![Row { dim: true, ..Row::new(Icon::Wifi, "Недоступно", Action::Noop) }],
        },
        ControlSheet::Bluetooth => {
            let mut rows = match view.system.bluetooth.ready() {
                Some(b) if b.on && !b.devices.is_empty() => b
                    .devices
                    .iter()
                    .map(|d| {
                        let mut r = Row::new(device_icon(d.kind), &d.name, Action::System(SystemChange::Device { address: d.address.clone(), connect: !d.connected }));
                        if d.connected {
                            r.right = match d.battery {
                                Some(p) => format!("Подключено · {p}%"),
                                None => "Подключено".into(),
                            };
                        }
                        r
                    })
                    .collect(),
                Some(b) if b.on => vec![Row { dim: true, ..Row::new(Icon::Bluetooth, "Нет сопряжённых устройств", Action::Noop) }],
                Some(_) => vec![Row { dim: true, ..Row::new(Icon::Bluetooth, "Bluetooth выключен", Action::Noop) }],
                None => vec![Row { dim: true, ..Row::new(Icon::Bluetooth, "Недоступно", Action::Noop) }],
            };
            // New devices pair in Settings, as Wi‑Fi networks are joined there.
            if view.system.bluetooth.ready().is_some() {
                rows.push(Row { dim: true, ..Row::new(Icon::Gear, "Настройки Bluetooth…", Action::Settings(SettingsAction::OpenAt(crate::chrome::settings_section::BLUETOOTH))) });
            }
            rows
        }
        ControlSheet::Sound => match view.system.sound.ready() {
            Some(s) if !s.outputs.is_empty() => s
                .outputs
                .iter()
                .map(|o| {
                    let action = if o.current { Action::Noop } else { Action::System(SystemChange::Output(o.id)) };
                    Row { right: o.kind.label().into(), sel: o.current, ..Row::new(output_icon(o.kind), &o.name, action) }
                })
                .collect(),
            Some(_) => vec![Row { dim: true, ..Row::new(Icon::Volume, "Нет устройств вывода", Action::Noop) }],
            None => vec![Row { dim: true, ..Row::new(Icon::Volume, "Недоступно", Action::Noop) }],
        },
        ControlSheet::Mic => mic::rows(view),
        ControlSheet::Focus => FocusMode::ALL
            .into_iter()
            .map(|mode| {
                let (icon, label) = focus_label(mode);
                let on = view.focus == Some(mode);
                Row { sel: on, ..Row::new(icon, label, Action::Focus(if on { None } else { Some(mode) })) }
            })
            .collect(),
        // The devices' batteries, under the computer's own numbers.
        ControlSheet::Battery => supply::devices(view.system)
            .map(|b| {
                let mut r = Row::new(supply::battery_icon(b), &b.name, Action::Noop);
                r.right = format!("{}%", b.percent);
                r
            })
            .collect(),
    }
}

/// The rows that show, and on Звук how its programs share them: its
/// outputs give way to the programs ([`streams::share`]), the inputs to the
/// note under them ([`mic::room`]); the chosen one stays.
fn shown<'a>(kind: ControlSheet, view: &ControlView<'a>) -> (Vec<Row>, Option<Share<'a>>) {
    let mut rows = rows(kind, view);
    let (room, share) = match kind {
        ControlSheet::Sound => {
            let share = streams::share(rows.len(), view.system.sound.ready());
            (share.outputs, Some(share))
        }
        ControlSheet::Mic => (mic::room(view), None),
        ControlSheet::Battery => {
            fold(&mut rows, room(big(kind, view)));
            return (rows, None);
        }
        _ => (room(0.0), None),
    };
    // «Настройки Wi‑Fi…» ends its sheet whatever is around: the rest of the list is there.
    let last = usize::from(matches!(rows.last(), Some(Row { action: Action::Settings(_), .. })));
    while rows.len() > room {
        let i = rows[..rows.len() - last].iter().rposition(|r| !r.sel).unwrap_or(rows.len() - 1 - last);
        rows.remove(i);
    }
    (rows, share)
}

/// How many rows fit a sheet as tall as the panel, under its head and `big` more.
fn room(big: f32) -> usize {
    ((cc::H - 2.0 * cc::PAD - sh::TOP - sh::HEAD - big - sh::BOTTOM) / sh::ROW) as usize
}

/// The height of Батарея's numbers and profiles over its rows.
fn big(kind: ControlSheet, view: &ControlView) -> f32 {
    if kind == ControlSheet::Battery { sh::BIG + if profiles(kind, view).is_some() { sh::SEG } else { 0.0 } } else { 0.0 }
}

/// The devices that do not fit `room` rows go into its last one, by name
/// and charge: none is past the sheet's edge, where nobody sees it.
fn fold(rows: &mut Vec<Row>, room: usize) {
    if rows.len() <= room || room == 0 {
        rows.truncate(room);
        return;
    }
    let rest: Vec<String> = rows.drain(room - 1..).map(|r| format!("{} {}", r.label, r.right)).collect();
    rows.push(Row { dim: true, ..Row::new(Icon::Battery(100), rest.join(", "), Action::Noop) });
}

fn profiles(kind: ControlSheet, view: &ControlView) -> Option<PowerProfile> {
    match (kind, &view.system.profile) {
        (ControlSheet::Battery, Part::Ready(p)) => Some(*p),
        _ => None,
    }
}

/// What can be done on a sheet, in the keyboard's order: Звук's sides,
/// its switch, its rows, its programs, its power profiles.
pub fn sheet_items(kind: ControlSheet, view: &ControlView) -> Vec<Action> {
    let mut items: Vec<Action> = mic::side_item(kind, view).into_iter().collect();
    items.extend(switch(kind, view).map(|(_, a)| a));
    let (rows, share) = shown(kind, view);
    items.extend(rows.into_iter().map(|r| r.action).filter(|a| *a != Action::Noop));
    items.extend(share.iter().flat_map(Share::items));
    if profiles(kind, view).is_some() {
        items.extend(PowerProfile::ALL.map(|p| Action::System(SystemChange::Profile(p))));
    }
    items
}

/// Where the sheet lies: over the tiles from the panel's padding, as tall
/// as it needs up to the panel's.
pub fn sheet_rect(panel: RectF, kind: ControlSheet, view: &ControlView) -> RectF {
    let (rows, share) = shown(kind, view);
    let n = rows.len() as f32;
    let big = big(kind, view);
    let programs = share.map_or(0.0, |s| s.height()) + if kind == ControlSheet::Mic { mic::note_height(view) } else { 0.0 };
    let h = (sh::TOP + sh::HEAD + big + n * sh::ROW + programs + sh::BOTTOM).min(cc::H - 2.0 * cc::PAD);
    RectF::new(panel.x + cc::PAD, panel.y + cc::PAD, cc::W - 2.0 * cc::PAD, h)
}

/// The sheet `v` over the panel at `l`. Returns the rect of each item of
/// [`sheet_items`], for the keyboard ring.
/// How a sheet is drawn now: which, where the keyboard is on it, where it
/// is in its motion, and the panel's opacity.
pub(super) struct SheetDraw {
    pub kind: ControlSheet,
    pub ring: Option<usize>,
    pub pose: Option<SheetPose>,
    pub base: f32,
}

pub(super) fn sheet(c: &mut Ctx, l: &Layout, view: &ControlView, d: SheetDraw, m: &mut dyn Measure) -> Vec<(RectF, f32)> {
    let v = SheetView { kind: d.kind, ring: d.ring };
    let r = d.pose.map_or_else(|| sheet_rect(l.panel, v.kind, view), |p| p.rect);
    let radius = d.pose.map_or(sh::RADIUS, |p| p.radius);
    let ground = d.pose.map_or(1.0, |p| p.ground);
    // Rows show as far as the growing sheet reaches them.
    let rows_alpha = d.base * d.pose.map_or(1.0, |p| p.rows);
    let hits_from = c.hits.len();
    let p = c.pal().clone();
    let accent = c.accent();
    // `0 18px 40px -16px rgba(20,20,70,.35), inset 0 1px 0 var(--rim), 0 0 0 .5px var(--edge-in)`.
    let drops = [(0.0, 0.0, 0.5, p.edge_in), (18.0, 40.0, -16.0, Color::rgba(20.0 / 255.0, 20.0 / 255.0, 70.0 / 255.0, 0.35))];
    // `.sheet-bg` covers the sheet's own inset rim: no light line on top.
    c.prims.push(Prim::Opacity(d.base * ground));
    c.raised("cc-sheet", r, PlateStyle::fill(radius, p.sheet, p.sheet), &drops);
    c.hits.push(Hit { rect: r, action: Action::Noop });
    let mut items: Vec<(RectF, f32)> = Vec::new();
    let (x, w) = (r.x + sh::PAD_X, r.w - 2.0 * sh::PAD_X);
    // `.sh-head`: back, the title, and the switch at the right; 6 px under it.
    let hy = r.y + sh::TOP;
    let mid = hy + (sh::HEAD - 6.0) / 2.0;
    c.prims.push(Prim::Opacity(rows_alpha * motion::coverage(RectF::new(x, hy, w, sh::HEAD), r)));
    let back = RectF::new(x + 2.0, mid - sh::BACK / 2.0, sh::BACK, sh::BACK);
    let back_glass = Glass::button(sh::BACK, Tint::Clear, &c.ground(false));
    let back_glass = if c.hovered(back, &Action::CloseSheet) { back_glass.hovered() } else { back_glass };
    c.lay("cc-sheet-back", back, &back_glass);
    c.icon(RectF::new(back.x + 6.0, back.y + 6.0, 16.0, 16.0), Icon::ChevLeft, c.text2());
    c.hits.push(Hit { rect: back, action: Action::CloseSheet });
    let title = match v.kind {
        ControlSheet::Wifi => "Wi‑Fi",
        ControlSheet::Bluetooth => "Bluetooth",
        ControlSheet::Sound | ControlSheet::Mic => "Звук",
        ControlSheet::Focus => "Фокус",
        ControlSheet::Battery => supply::title(view.system),
    };
    let ts = c.ts(17.0, 650, c.text_color());
    c.text((back.x + sh::BACK + 10.0, mid - 17.0 * 1.3 / 2.0), title, ts);
    items.extend(mic::sides(c, (x, mid, w), v.kind, view, m));
    if let Some((on, action)) = switch(v.kind, view) {
        let (sx, sy) = (x + w - 2.0 - SWITCH_W, mid - SWITCH_H / 2.0);
        c.toggle("cc-sheet-switch", sx, sy, on, accent);
        let rect = RectF::new(sx, sy, SWITCH_W, SWITCH_H);
        c.hits.push(Hit { rect, action });
        c.names.push((rect, title.to_string()));
        c.checks.push((rect, on));
        items.push((rect, SWITCH_H / 2.0));
    }
    let mut y = hy + sh::HEAD;
    if v.kind == ControlSheet::Battery {
        let segs = battery_big(c, x, y, w, view, d.pose, rows_alpha * motion::coverage(RectF::new(x, y, w, sh::BIG + sh::SEG), r), m);
        y += sh::BIG + if segs.is_empty() { 0.0 } else { sh::SEG };
        let row_items = rows_at(c, x, y, w, shown(v.kind, view).0, (rows_alpha, r), m);
        items.extend(row_items);
        items.extend(segs);
    } else {
        let (rows, share) = shown(v.kind, view);
        let below = y + rows.len() as f32 * sh::ROW;
        items.extend(rows_at(c, x, y, w, rows, (rows_alpha, r), m));
        if let Some(share) = share {
            items.extend(streams::draw(c, (x, below, w), &share, view.sliding, (rows_alpha, r), m));
        }
        if v.kind == ControlSheet::Mic {
            mic::note(c, (x, below, w), view, (rows_alpha, r), m);
        }
    }
    c.prims.push(Prim::Opacity(d.base));
    // Going back into its tile, it takes no clicks.
    if d.pose.is_some_and(|p| p.leaving) {
        c.hits.truncate(hits_from);
        items.clear();
    }
    items
}

/// The rows from `y`, each 40 high, at `alpha` as far as the sheet `clip`
/// reaches them; the rects of those that do something.
fn rows_at(c: &mut Ctx, x: f32, y: f32, w: f32, rows: Vec<Row>, (alpha, clip): (f32, RectF), m: &mut dyn Measure) -> Vec<(RectF, f32)> {
    let accent = c.accent();
    let ink = c.text_color();
    // `.row-l.dim` in the kit is `--ink-3`, 3.1–3.4 : 1: too faint for a row
    // that does something. The second ink at 400 keeps it quieter at 5.9 : 1.
    let dim_ink = c.text2();
    let mut items = Vec::new();
    for (i, row) in rows.into_iter().enumerate() {
        let r = RectF::new(x, y + i as f32 * sh::ROW, w, sh::ROW);
        c.prims.push(Prim::Opacity(alpha * motion::coverage(r, clip)));
        let tint = |k: f32| accent[1].with_alpha(k);
        if row.sel {
            c.plate(format!("cc-row-{i}-sel"), r, PlateStyle::fill(12.0, tint(0.12), tint(0.12)));
        } else if row.action != Action::Noop && c.hovered(r, &row.action) {
            c.plate(format!("cc-row-{i}-hover"), r, PlateStyle::fill(12.0, tint(0.06), tint(0.06)));
        }
        let cy = r.y + r.h / 2.0;
        // `.ri`: a 26 px disc of the accent at 12 %, the icon in the accent.
        let ri = RectF::new(r.x + 10.0, cy - sh::RI / 2.0, sh::RI, sh::RI);
        c.plate(format!("cc-row-{i}-ri"), ri, PlateStyle::fill(sh::RI / 2.0, tint(0.12), tint(0.12)));
        let icon_c = if c.dark() { accent[0] } else { accent[1] };
        c.icon(RectF::new(ri.x + 5.5, ri.y + 5.5, 15.0, 15.0), row.icon, icon_c);
        let mut rx = r.x + r.w - 10.0;
        if row.sel {
            rx -= 15.0;
            c.icon(RectF::new(rx, cy - 7.5, 15.0, 15.0), Icon::Check, icon_c);
            rx -= 6.0;
        }
        if !row.right.is_empty() {
            let st = c.ts(12.0, 400, c.text2());
            let tw = m.text_width(&row.right, &st);
            rx -= tw;
            c.text((rx, cy - 12.0 * 1.3 / 2.0), row.right.clone(), st);
            rx -= 6.0;
        }
        if row.lock {
            rx -= 13.0;
            c.icon(RectF::new(rx, cy - 6.5, 13.0, 13.0), Icon::Lock, c.text2());
            rx -= 6.0;
        }
        let tx = ri.x + sh::RI + 10.0;
        let st = if row.dim { c.ts(14.0, 400, dim_ink) } else { c.ts(14.0, 500, ink) };
        c.text((tx, cy - 14.0 * 1.3 / 2.0), m.ellipsize(&row.label, rx - tx - 8.0, &st), st);
        if row.action != Action::Noop {
            c.hits.push(Hit { rect: r, action: row.action });
            items.push((r, 12.0));
        }
    }
    items
}

/// `.bt-big` and the profiles: the battery's charge or the mains' watts
/// ([`fn@supply`]), the profiles under them. Returns the profiles' rects.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn battery_big(c: &mut Ctx, x: f32, y: f32, w: f32, view: &ControlView, pose: Option<SheetPose>, alpha: f32, m: &mut dyn Measure) -> Vec<(RectF, f32)> {
    match supply::supply(view.system) {
        Some(Supply::Battery(b)) => supply::charge_figures(c, x, y, w, b, pose, alpha, m),
        Some(Supply::Mains(watts)) => supply::mains_figures(c, x, y, w, watts, view.system, alpha, m),
        None => return Vec::new(),
    }
    let Some(now) = profiles(ControlSheet::Battery, view) else { return Vec::new() };
    let items: Vec<(&str, bool)> = PowerProfile::ALL.iter().map(|p| (profile_label(*p), *p == now)).collect();
    let input = c.input;
    let hovered = |r: RectF, i: usize| input.hover.is_some_and(|h| h.rect == r && h.action == Action::System(SystemChange::Profile(PowerProfile::ALL[i])));
    let sy = y + sh::BIG + sh::SEG / 2.0;
    let enter = pose.map_or(Entrance::REST, |p| p.profiles);
    c.prims.push(Prim::Opacity(alpha * enter.alpha));
    let from = c.prims.len();
    let rects = c.segments("cc-profile", x, sy, w, &items, Tint::Clear, false, &hovered, m);
    shift(&mut c.prims[from..], enter.dy);
    rects
        .into_iter()
        .zip(PowerProfile::ALL)
        .map(|(r, p)| {
            c.hits.push(Hit { rect: r, action: Action::System(SystemChange::Profile(p)) });
            (r, r.h / 2.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::{laptop, view};
    use super::*;
    use nova_system::{AudioOutput, Device, Network, OutputKind, Sound, SystemState, Wifi};

    #[test]
    fn the_sheets_offer_what_can_be_done() {
        let system = laptop();
        let v = view(&system);
        let wifi = sheet_items(ControlSheet::Wifi, &v);
        assert_eq!(wifi[0], Action::System(SystemChange::Wifi(false)), "the switch first");
        assert!(wifi.contains(&Action::JoinNetwork("Дом‑5G".into())));
        assert!(!wifi.contains(&Action::JoinNetwork("Nova Studio".into())), "the connected network is not joined again");
        assert_eq!(wifi.last(), Some(&Action::Settings(SettingsAction::OpenAt(crate::chrome::settings_section::WIFI))), "«Настройки Wi‑Fi…» last");
        let bt = sheet_items(ControlSheet::Bluetooth, &v);
        assert!(bt.contains(&Action::System(SystemChange::Device { address: "01".into(), connect: false })));
        assert_eq!(bt.last(), Some(&Action::Settings(SettingsAction::OpenAt(crate::chrome::settings_section::BLUETOOTH))), "pairing new ones is in Settings");
        let focus = sheet_items(ControlSheet::Focus, &v);
        assert_eq!(focus.len(), 4);
        assert_eq!(focus[1], Action::Focus(Some(FocusMode::Work)));
        let on = ControlView { focus: Some(FocusMode::Work), ..v };
        assert_eq!(sheet_items(ControlSheet::Focus, &on)[1], Action::Focus(None), "the chosen mode switches off");
        let battery = sheet_items(ControlSheet::Battery, &v);
        assert_eq!(battery, PowerProfile::ALL.map(|p| Action::System(SystemChange::Profile(p))).to_vec());
    }

    #[test]
    fn a_sheet_is_as_tall_as_its_rows() {
        let system = laptop();
        let v = view(&system);
        let panel = RectF::new(0.0, 0.0, cc::W, cc::H);
        let wifi = sheet_rect(panel, ControlSheet::Wifi, &v);
        assert_eq!((wifi.x, wifi.y, wifi.w, wifi.h), (14.0, 14.0, 492.0, 10.0 + 44.0 + 4.0 * 40.0 + 12.0));
        assert_eq!(sheet_rect(panel, ControlSheet::Battery, &v).h, 10.0 + 44.0 + 98.0 + 32.0 + 12.0, "the kit's battery sheet");
        let many = SystemState {
            wifi: Part::Ready(Wifi { on: true, networks: (0..20).map(|i| Network { ssid: format!("n{i}"), ..Default::default() }).collect(), ..Default::default() }),
            ..laptop()
        };
        let tall = sheet_rect(panel, ControlSheet::Wifi, &view(&many)).h;
        assert_eq!(tall, 10.0 + 44.0 + 5.0 * 40.0 + 12.0, "as tall as the rows that fit");
        assert!(tall <= cc::H - 28.0, "never past the panel");
    }

    #[test]
    fn the_sheet_lies_over_dimmed_tiles_and_takes_their_clicks() {
        let t = theme();
        let mut system = laptop();
        if let Part::Ready(b) = &mut system.bluetooth {
            b.devices.push(Device { address: "09".into(), name: "Колонка".into(), ..Default::default() });
        }
        let v = ControlView { sheet: Some(SheetView { kind: ControlSheet::Bluetooth, ring: Some(1) }), ..view(&system) };
        let s = build(&ShellInput { control: Some(v), ..input(&t, &[]) }, &mut Mono);
        let sheet = plate(&s, "cc-sheet").expect("the sheet");
        assert!(plate(&s, "cc-tile-Network").is_none(), "its tile is hidden");
        let panel = plate(&s, "cc").unwrap();
        let below = sheet.y + sheet.h + 10.0;
        assert_eq!(s.hit_test(panel.x + 40.0, below.min(panel.y + panel.h - 5.0)), Some(&Action::CloseSheet), "the dimmed tiles close it");
        assert_eq!(s.hit_test(sheet.x + 16.0, sheet.y + 10.0 + 19.0), Some(&Action::CloseSheet), "the back button");
        let texts = texts(&s);
        for want in ["Bluetooth", "Наушники Sails", "Подключено · 80%", "Колонка"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        assert!(plate(&s, "cc-ring").is_some(), "the keyboard is on the sheet");
    }

    #[test]
    fn the_sound_sheet_mutes_and_sends_sound_elsewhere() {
        let t = theme();
        let mut system = laptop();
        if let Part::Ready(sound) = &mut system.sound {
            sound.outputs = vec![
                AudioOutput { id: 47, name: "HyperX QuadCast".into(), kind: OutputKind::Usb, current: true },
                AudioOutput { id: 61, name: "U28E590".into(), kind: OutputKind::Hdmi, current: false },
            ];
        }
        let v = view(&system);
        assert_eq!(
            sheet_items(ControlSheet::Sound, &v),
            [Action::OpenSheet(ControlSheet::Mic), Action::System(SystemChange::Muted(true)), Action::System(SystemChange::Output(61))],
            "the inputs' side, the switch that mutes; the current output does nothing"
        );
        let s = build(&ShellInput { control: Some(ControlView { sheet: Some(SheetView { kind: ControlSheet::Sound, ring: None }), ..v }), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&s, "cc-tile-Sliders").is_none(), "it grows from the sliders");
        let texts = texts(&s);
        for want in ["Звук", "HyperX QuadCast", "USB", "U28E590", "HDMI"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        let none = SystemState { sound: Part::Ready(Sound::default()), ..laptop() };
        let rows: Vec<_> = rows(ControlSheet::Sound, &view(&none)).into_iter().map(|r| r.label).collect();
        assert_eq!(rows, ["Нет устройств вывода"]);
    }

    /// With more networks around than rows (a flat in a block) the sheet still ends with «Настройки Wi‑Fi…», and
    /// the keyboard walks only the rows that are drawn (#2667).
    #[test]
    fn a_sheet_with_more_networks_than_rows_keeps_its_last_row_and_its_items() {
        let t = theme();
        let networks = (0..7).map(|i| Network { ssid: format!("n{i}"), signal: 70, connected: i == 0, ..Default::default() }).collect();
        let system = SystemState { wifi: Part::Ready(Wifi { on: true, network: Some("n0".into()), networks, scanning: true, ..Default::default() }), ..laptop() };
        let v = ControlView { sheet: Some(SheetView { kind: ControlSheet::Wifi, ring: None }), ..view(&system) };
        let items = sheet_items(ControlSheet::Wifi, &v);
        let s = build(&ShellInput { control: Some(v), ..input(&t, &[]) }, &mut Mono);
        let missing: Vec<&Action> = items.iter().filter(|a| !s.hits.iter().any(|h| &h.action == *a)).collect();
        assert!(missing.is_empty(), "items the keyboard walks but the sheet does not draw: {missing:?}");
        let said = texts(&s);
        assert!(said.contains(&"n0") && said.contains(&"Настройки Wi‑Fi…"), "the joined network and the way to the rest: {said:?}");
        let sheet = plate(&s, "cc-sheet").expect("the sheet");
        let more = Action::Settings(SettingsAction::OpenAt(crate::chrome::settings_section::WIFI));
        let last = s.hits.iter().find(|h| h.action == more).map(|h| h.rect).expect("its row");
        assert!(last.y + last.h <= sheet.y + sheet.h, "«Настройки Wi‑Fi…» {last:?} is on the sheet {sheet:?}");
    }

    /// A third device's battery is not a row past the sheet's edge, faded to nothing: the devices that do not
    /// fit share the last row (#2668).
    #[test]
    fn every_device_battery_is_told_on_the_sheet() {
        use nova_system::{Battery, BatteryKind};
        let t = theme();
        let mut system = laptop();
        let Part::Ready(list) = &mut system.batteries else { panic!("the laptop has batteries") };
        for (name, kind) in [("Мышь", BatteryKind::Mouse), ("Пульт", BatteryKind::Keyboard), ("Уши", BatteryKind::Headset)] {
            list.push(Battery { name: name.into(), kind, percent: 50, system: false, ..Default::default() });
        }
        let v = ControlView { sheet: Some(SheetView { kind: ControlSheet::Battery, ring: None }), ..view(&system) };
        let s = build(&ShellInput { control: Some(v), ..input(&t, &[]) }, &mut Mono);
        let sheet = plate(&s, "cc-sheet").expect("the sheet");
        let rows: Vec<RectF> = (0..9).map_while(|i| plate(&s, &format!("cc-row-{i}-ri"))).collect();
        assert!(!rows.is_empty() && rows.iter().all(|r| r.y + r.h <= sheet.y + sheet.h), "every row {rows:?} is on the sheet {sheet:?}");
        let said = texts(&s).join(" | ");
        for name in ["Мышь", "Пульт", "Уши"] {
            assert!(said.contains(name), "{name} is told: {said}");
        }
    }
}
