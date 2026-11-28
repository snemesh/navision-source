// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The popovers under the top bar's left pill (the kit's `.pop`: `#wifiPop`
//! and `#volPop`): a head with the part's disc, its name and state and the
//! switch, the volume in a capsule, and a group of rows to choose from.
//! What can be done on one ([`pop_items`]) is one list for the pointer and
//! the keyboard. Звук's lists its outputs and, under them, its inputs
//! ([`super::pop_input`]). The System Brain service's popover is drawn in
//! [`super::agents_pop`] on the same glass, the music's in [`super::music`].

use super::control::focus_ring;
use super::network::{bars, network_action, network_sub, signal, SEARCHING};
use super::*;
use nova_paint::{slider, Slider};
use nova_system::{OutputKind, SystemState};

/// Geometry of `.pop`, `.phead`, `.slp`, `.pgroup` and `.prow`.
pub(super) mod pp {
    pub const W: f32 = 320.0;
    pub const PAD: f32 = 10.0;
    pub const GAP: f32 = 8.0;
    pub const HEAD: f32 = 48.0;
    pub const PIC: f32 = 40.0;
    pub const SLP: f32 = 44.0;
    pub const GROUP_PAD: f32 = 5.0;
    pub const GROUP_R: f32 = 20.0;
    /// `.group`: 11 px text with 6 px over it and 4 under.
    pub const LABEL: f32 = 24.0;
    pub const ROW: f32 = 48.0;
    pub const ROW_GAP: f32 = 2.0;
    pub const ROW_R: f32 = 15.0;
    pub const RPIC: f32 = 32.0;
    /// Rows the group shows at most; more would leave the screen on a laptop.
    pub const ROWS: usize = 8;
}

/// Which popover: the System Brain service, the top bar's Wi‑Fi, its
/// speaker, or the music playing ([`ShellInput::music`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PopKind {
    Agents,
    Wifi,
    Sound,
    Music,
}

/// An open popover.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopView<'a> {
    pub kind: PopKind,
    pub system: &'a SystemState,
    /// What the System Brain service's popover shows.
    pub agents: AgentsPop<'a>,
    /// What the music's shows; without it the music's popover is not drawn.
    pub music: Option<MusicView<'a>>,
    /// An index into [`pop_items`], once an arrow was pressed.
    pub ring: Option<usize>,
    /// The pointer holds the volume: its value shows over the knob.
    pub sliding: bool,
}

/// What the keyboard walks on a popover, in its order.
#[derive(Debug, Clone, PartialEq)]
pub enum PopItem {
    /// Enter does it.
    Act(Action),
    /// The volume: ← and → move it.
    Volume,
}

/// One `.prow`.
pub(super) struct Row {
    pub icon: Icon,
    pub title: String,
    pub sub: String,
    pub cur: bool,
    pub lock: bool,
    /// Signal bars lit, of four.
    pub signal: Option<u8>,
    pub action: Action,
}

impl Row {
    pub(super) fn new(icon: Icon, title: impl Into<String>, sub: impl Into<String>, action: Action) -> Self {
        Row { icon, title: title.into(), sub: sub.into(), cur: false, lock: false, signal: None, action }
    }
}

/// The head: the disc's icon and whether it is lit, the name, the line
/// under it, and the switch when there is something to switch.
fn head(kind: PopKind, s: &SystemState) -> (Icon, bool, &'static str, String, Option<(bool, Action)>) {
    match kind {
        PopKind::Agents | PopKind::Music => (Icon::Spark, false, "Помощник", String::new(), None),
        PopKind::Wifi => match s.wifi.ready() {
            Some(w) => {
                let sub = match (&w.network, w.on) {
                    (_, false) => "Выключен".to_string(),
                    (Some(n), true) => format!("Подключено · {n}"),
                    (None, true) => "Не подключено".to_string(),
                };
                (Icon::Wifi, w.on, "Wi‑Fi", sub, Some((w.on, Action::System(SystemChange::Wifi(!w.on)))))
            }
            None => (Icon::Wifi, false, "Wi‑Fi", "Недоступно".into(), None),
        },
        PopKind::Sound => match s.sound.ready() {
            Some(v) => {
                let sub = match (v.muted, v.output.is_empty()) {
                    (true, _) => "Без звука".to_string(),
                    (false, true) => format!("{}%", v.volume),
                    (false, false) => format!("{}% · {}", v.volume, v.output),
                };
                let icon = if v.muted { Icon::VolumeOff } else { Icon::Volume };
                (icon, !v.muted, "Звук", sub, Some((!v.muted, Action::System(SystemChange::Muted(!v.muted)))))
            }
            None => (Icon::Volume, false, "Звук", "Недоступно".into(), None),
        },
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

/// The group's label, its rows, and the link under it.
fn rows(kind: PopKind, s: &SystemState) -> (Option<&'static str>, Vec<Row>, Option<Row>) {
    match kind {
        PopKind::Agents | PopKind::Music => (None, Vec::new(), None),
        PopKind::Sound => {
            let rows = match s.sound.ready() {
                Some(v) if !v.outputs.is_empty() => v
                    .outputs
                    .iter()
                    .map(|o| {
                        let action = if o.current { Action::Noop } else { Action::System(SystemChange::Output(o.id)) };
                        Row { cur: o.current, ..Row::new(output_icon(o.kind), &o.name, o.kind.label(), action) }
                    })
                    .collect(),
                Some(_) => vec![Row::new(Icon::Volume, "Нет устройств вывода", "", Action::Noop)],
                None => Vec::new(),
            };
            (Some("Выход"), rows, None)
        }
        PopKind::Wifi => match s.wifi.ready() {
            Some(w) if w.on => {
                let mut rows: Vec<Row> = w
                    .networks
                    .iter()
                    .map(|n| {
                        let signal = Some(bars(n.signal));
                        Row { cur: n.connected, lock: n.secure, signal, ..Row::new(Icon::Wifi, &n.ssid, network_sub(w, n), network_action(w, n)) }
                    })
                    .collect();
                if w.scanning {
                    rows.push(Row::new(Icon::Wifi, SEARCHING, "", Action::Noop));
                }
                // Every network, the saved ones and a hidden one are in Settings → Wi‑Fi.
                (None, rows, Some(Row::new(Icon::Gear, "Настройки Wi‑Fi…", "", Action::Settings(SettingsAction::OpenAt(crate::chrome::settings_section::WIFI)))))
            }
            Some(_) => (None, vec![Row::new(Icon::Wifi, "Wi‑Fi выключен", "Включите, чтобы увидеть сети", Action::Noop)], None),
            None => (None, Vec::new(), None),
        },
    }
}

/// What can be done on the popover, in the keyboard's order: its switch,
/// the volume, its rows, the link.
pub fn pop_items(v: &PopView) -> Vec<PopItem> {
    let (kind, s) = (v.kind, v.system);
    if kind == PopKind::Agents {
        return super::agents_pop::items(&v.agents).into_iter().map(PopItem::Act).collect();
    }
    if kind == PopKind::Music {
        return v.music.map(|m| super::music::items(&m)).unwrap_or_default().into_iter().map(PopItem::Act).collect();
    }
    let mut items: Vec<PopItem> = head(kind, s).4.map(|(_, a)| PopItem::Act(a)).into_iter().collect();
    if kind == PopKind::Sound && s.sound.ready().is_some() {
        items.push(PopItem::Volume);
    }
    let (_, rows, link) = rows(kind, s);
    let (outputs, inputs) = pop_input::split(rows.len(), kind, s);
    let inputs = pop_input::rows(kind, s).into_iter().take(inputs);
    items.extend(rows.into_iter().take(outputs).chain(inputs).chain(link).map(|r| r.action).filter(|a| *a != Action::Noop).map(PopItem::Act));
    items
}

pub(super) fn group_h(label: bool, n: usize) -> f32 {
    2.0 * pp::GROUP_PAD + if label { pp::LABEL } else { 0.0 } + n as f32 * pp::ROW + n.saturating_sub(1) as f32 * pp::ROW_GAP
}

/// Where the popover lies: under the left pill (the music's under its
/// capsule), as tall as it needs.
pub fn pop_rect(input: &ShellInput, v: &PopView, m: &mut dyn Measure) -> RectF {
    let (kind, s) = (v.kind, v.system);
    let (zone, shell) = (input.zone, &input.theme.shell);
    let inset = shell.screen_inset;
    let w = pp::W.min(zone.w - 2.0 * inset);
    let at = |h| RectF::new(zone.x + inset, zone.y + shell.top_bar_inset + shell.top_bar_height + 8.0, w, h);
    if kind == PopKind::Agents {
        return at(super::agents_pop::height(&v.agents, w - 2.0 * pp::PAD, m));
    }
    if let (PopKind::Music, Some(music)) = (kind, v.music) {
        let x = super::top_bar::music_x(input, m).min(zone.x + zone.w - inset - w).max(zone.x + inset);
        return RectF { x, ..at(super::music::height(&music)) };
    }
    let (label, rows, link) = rows(kind, s);
    let mut h = 2.0 * pp::PAD + pp::HEAD;
    if kind == PopKind::Sound && s.sound.ready().is_some() {
        h += pp::GAP + pp::SLP;
    }
    let (outputs, inputs) = pop_input::split(rows.len(), kind, s);
    if !rows.is_empty() {
        h += pp::GAP + group_h(label.is_some(), outputs);
    }
    if inputs > 0 {
        h += pp::GAP + group_h(true, inputs) + pop_input::note_height(s, w - 2.0 * pp::PAD, m);
    }
    if link.is_some() {
        h += pp::GAP + pp::ROW;
    }
    at(h)
}

/// `.pic`: a disc of the accent (`on`) or the strong chip.
pub(super) fn pic(c: &mut Ctx, id: String, r: RectF, icon: Icon, on: bool, icon_size: f32) {
    let fg = if on {
        let accent = c.accent();
        c.raised(id, r, c.gradient(r.h / 2.0, accent), &c.glow(c.input.theme.glow.button, accent[1]));
        c.on_accent()
    } else {
        c.raised(id, r, c.chip(r.h / 2.0), &c.tile_drops());
        c.text_color()
    };
    let k = (r.w - icon_size) / 2.0;
    c.icon(RectF::new(r.x + k, r.y + k, icon_size, icon_size), icon, fg);
}

/// One `.prow` at `r`; its rect goes to `items` when it does something.
pub(super) fn row(c: &mut Ctx, id: &str, r: RectF, row: Row, items: &mut Vec<(RectF, f32)>, m: &mut dyn Measure) {
    if row.action != Action::Noop && c.hovered(r, &row.action) {
        c.raised(format!("{id}-hover"), r, c.chip(pp::ROW_R), &c.tile_drops());
    }
    let cy = r.y + r.h / 2.0;
    pic(c, format!("{id}-pic"), RectF::new(r.x + 8.0, cy - pp::RPIC / 2.0, pp::RPIC, pp::RPIC), row.icon, row.cur, 15.0);
    let ink2 = c.text2();
    let mut rx = r.x + r.w - 8.0;
    if row.cur {
        rx -= 14.0;
        c.icon(RectF::new(rx, cy - 7.0, 14.0, 14.0), Icon::Check, ink2);
        rx -= 8.0;
    }
    if let Some(lit) = row.signal {
        rx = signal(c, id, rx, cy, lit) - 8.0;
    }
    if row.lock {
        rx -= 14.0;
        c.icon(RectF::new(rx, cy - 7.0, 14.0, 14.0), Icon::Lock, ink2);
        rx -= 8.0;
    }
    let tx = r.x + 8.0 + pp::RPIC + 12.0;
    let max = rx - tx;
    let b = c.ts(14.0, 500, c.text_color());
    if row.sub.is_empty() {
        c.text((tx, cy - 14.0 * 1.3 / 2.0), m.ellipsize(&row.title, max, &b), b);
    } else {
        // `.mtt`: 19 px of title over 16 of the line under it.
        let top = cy - (19.0 + 16.0) / 2.0;
        c.text((tx, top + (19.0 - 14.0 * 1.3) / 2.0), m.ellipsize(&row.title, max, &b), b);
        let s = c.ts(12.0, 400, ink2);
        c.text((tx, top + 19.0 + (16.0 - 12.0 * 1.3) / 2.0), m.ellipsize(&row.sub, max, &s), s);
    }
    if row.action != Action::Noop {
        c.hits.push(Hit { rect: r, action: row.action });
        items.push((r, pp::ROW_R));
    }
}

/// A `.pgroup` of `rows` from `y` under its `label`; its height. The rows'
/// plates are `{id}-row-{i}`.
fn group(c: &mut Ctx, id: &str, (x, y, w): (f32, f32, f32), label: Option<&str>, rows: Vec<Row>, items: &mut Vec<(RectF, f32)>, m: &mut dyn Measure) -> f32 {
    let g = RectF::new(x, y, w, group_h(label.is_some(), rows.len()));
    c.raised(format!("{id}-group"), g, c.tile(pp::GROUP_R), &c.tile_drops());
    let mut ry = g.y + pp::GROUP_PAD;
    if let Some(label) = label {
        let ls = c.ts(11.0, 400, c.text2());
        c.text((g.x + pp::GROUP_PAD + 10.0, ry + 6.0), label, ls);
        ry += pp::LABEL;
    }
    for (i, item) in rows.into_iter().enumerate() {
        let rr = RectF::new(g.x + pp::GROUP_PAD, ry + i as f32 * (pp::ROW + pp::ROW_GAP), g.w - 2.0 * pp::GROUP_PAD, pp::ROW);
        row(c, &format!("{id}-row-{i}"), rr, item, items, m);
    }
    g.h
}

/// The popover `v` under the left pill.
pub(super) fn pop(c: &mut Ctx, v: &PopView, m: &mut dyn Measure) {
    // The music's popover with nothing playing has nothing to show.
    if v.kind == PopKind::Music && v.music.is_none() {
        return;
    }
    let (ow, oh) = c.input.output;
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode).clone();
    // A click outside closes it, its own icon in the bar too.
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: Action::ClosePop });
    let r = pop_rect(c.input, v, m);
    c.frost_under("pop", r, theme.radius.outer);
    c.shadows("pop-shadow", r, theme.radius.outer, &super::window::window_drops(&p, true));
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    c.plate("pop", r, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(theme.radius.outer, fill, fill) });
    c.hits.push(Hit { rect: r, action: Action::Noop });
    if v.kind == PopKind::Agents {
        return super::agents_pop::body(c, r, &v.agents, v.ring, m);
    }
    if let (PopKind::Music, Some(music)) = (v.kind, v.music) {
        return super::music::body(c, r, &music, v.ring, m);
    }
    let accent = c.accent();
    let (x, inner) = (r.x + pp::PAD, r.w - 2.0 * pp::PAD);
    let mut items: Vec<(RectF, f32)> = Vec::new();

    // `.phead`: 4 px by 6 around the disc, the name and its state, the switch.
    let (icon, lit, title, sub, switch) = head(v.kind, v.system);
    let disc = RectF::new(x + 6.0, r.y + pp::PAD + 4.0, pp::PIC, pp::PIC);
    pic(c, "pop-pic".into(), disc, icon, lit, 18.0);
    let tx = disc.x + pp::PIC + 12.0;
    let tmax = x + inner - 6.0 - SWITCH_W - 12.0 - tx;
    let bs = c.ts(15.0, 600, c.text_color());
    c.text((tx, disc.y + 2.0 + (20.0 - 15.0 * 1.3) / 2.0), m.ellipsize(title, tmax, &bs), bs);
    let ss = c.ts(12.0, 400, c.text2());
    c.text((tx, disc.y + 22.0 + (16.0 - 12.0 * 1.3) / 2.0), m.ellipsize(&sub, tmax, &ss), ss);
    if let Some((on, action)) = switch {
        let (sx, sy) = (x + inner - 6.0 - SWITCH_W, disc.y + (pp::PIC - SWITCH_H) / 2.0);
        c.toggle("pop-switch", sx, sy, on, accent);
        let rect = RectF::new(sx, sy, SWITCH_W, SWITCH_H);
        c.hits.push(Hit { rect, action });
        c.names.push((rect, title.to_string()));
        c.checks.push((rect, on));
        items.push((rect, SWITCH_H / 2.0));
    }
    let mut y = r.y + pp::PAD + pp::HEAD;

    // `.slp`: the speaker and the volume in a capsule; muted, it is faint and still moves.
    if let (PopKind::Sound, Some(sound)) = (v.kind, v.system.sound.ready()) {
        y += pp::GAP;
        let cap = RectF::new(x, y, inner, pp::SLP);
        c.raised("pop-slp", cap, c.chip(pp::SLP / 2.0), &c.tile_drops());
        let cy = cap.y + cap.h / 2.0;
        c.icon(RectF::new(cap.x + 16.0, cy - 8.0, 16.0, 16.0), if sound.muted { Icon::VolumeOff } else { Icon::Volume }, c.text2());
        let track = RectF::new(cap.x + 16.0 + 16.0 + 12.0, cy - slider::HEIGHT / 2.0, cap.w - 16.0 - 16.0 - 12.0 - 16.0, slider::HEIGHT);
        let value = sound.volume.min(100);
        let shown = format!("{value}%");
        let s = Slider { value: f32::from(value) / 100.0, accent, tip: v.sliding.then_some(shown.as_str()), disabled: sound.muted };
        let ground = c.ground(false);
        let (track_c, knob) = (c.pal().track, theme.chrome.knob);
        c.prims.extend(s.prims("pop-volume", track, &ground, track_c, knob, m));
        let reach = RectF::new(track.x - slider::KNOB / 2.0, cap.y, track.w + slider::KNOB, cap.h);
        c.hits.push(Hit { rect: reach, action: Action::Slide(SliderKey::Volume, track) });
        items.push((cap, pp::SLP / 2.0));
        y += pp::SLP;
    }

    // `.pgroup` of `.prow`s, with its `.group` label; Звук's inputs in a group of their own.
    let (label, list, link) = rows(v.kind, v.system);
    let (outputs, inputs) = pop_input::split(list.len(), v.kind, v.system);
    if !list.is_empty() {
        y += pp::GAP;
        y += group(c, "pop", (x, y, inner), label, list.into_iter().take(outputs).collect(), &mut items, m);
    }
    if inputs > 0 {
        y += pp::GAP;
        let list = pop_input::rows(v.kind, v.system).into_iter().take(inputs).collect();
        y += group(c, "pop-in", (x, y, inner), Some("Вход"), list, &mut items, m);
        y += pop_input::note(c, (x, y, inner), v.system, m);
    }
    // `.plink`: a row of its own under the group.
    if let Some(link) = link {
        y += pp::GAP;
        row(c, "pop-link", RectF::new(x, y, inner, pp::ROW), link, &mut items, m);
    }
    if let Some((rect, radius)) = v.ring.and_then(|i| items.get(i).copied()) {
        focus_ring(c, rect, radius);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_system::{AudioOutput, Network, Part, Sound, Wifi};

    fn system(muted: bool) -> SystemState {
        let out = |id, name: &str, kind, current| AudioOutput { id, name: name.into(), kind, current };
        let net = |ssid: &str, signal, secure, connected| Network { ssid: ssid.into(), signal, secure, connected, ..Default::default() };
        SystemState {
            sound: Part::Ready(Sound {
                volume: 62,
                muted,
                output: "HyperX QuadCast".into(),
                outputs: vec![out(47, "HyperX QuadCast", OutputKind::Usb, true), out(69, "ALC1220 Analog", OutputKind::Analog, false), out(61, "U28E590", OutputKind::Hdmi, false)],
                ..Default::default()
            }),
            wifi: Part::Ready(Wifi { on: true, blocked: false, network: Some("Nova".into()), networks: vec![net("Nova", 90, true, true), net("Гость", 30, false, false)], ..Default::default() }),
            ..Default::default()
        }
    }

    fn shown(kind: PopKind, s: &SystemState, ring: Option<usize>) -> Scene {
        let t = theme();
        build(&ShellInput { pop: Some(PopView { kind, system: s, agents: AgentsPop::default(), music: None, ring, sliding: false }), ..input(&t, &[]) }, &mut Mono)
    }

    #[test]
    fn the_sound_popover_hangs_under_the_left_pill() {
        let s = system(false);
        let scene = shown(PopKind::Sound, &s, None);
        let pop = plate(&scene, "pop").expect("the popover");
        let left = plate(&scene, "bar-left").unwrap();
        assert_eq!(pop.x, left.x, "its left edge is the pill's");
        assert!(pop.y > left.y + left.h, "under the bar");
        assert_eq!(pop.w, 320.0);
        let texts = texts(&scene);
        for want in ["Звук", "62% · HyperX QuadCast", "Выход", "ALC1220 Analog", "Аналоговый", "U28E590", "HDMI"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        let slp = plate(&scene, "pop-slp").unwrap();
        let row = plate(&scene, "pop-row-2-pic").unwrap();
        assert_eq!(scene.hit_test(slp.x + 100.0, slp.y + 22.0).map(|a| matches!(a, Action::Slide(SliderKey::Volume, _))), Some(true));
        assert_eq!(scene.hit_test(row.x + 150.0, row.y + 10.0), Some(&Action::System(SystemChange::Output(61))));
        assert_eq!(scene.hit_test(pop.x + pop.w - 30.0, pop.y + 34.0), Some(&Action::System(SystemChange::Muted(true))), "the switch mutes");
        assert_eq!(scene.hit_test(900.0, 600.0), Some(&Action::ClosePop));
        assert_eq!(pop.y + pop.h, plate(&scene, "pop-group").map(|g| g.y + g.h + 10.0).unwrap(), "as tall as it needs");
    }

    #[test]
    fn muted_it_says_so_and_the_items_follow_the_keyboard_order() {
        let s = system(true);
        let scene = shown(PopKind::Sound, &s, Some(1));
        assert!(texts(&scene).contains(&"Без звука"));
        assert!(scene.prims.iter().filter(|p| matches!(p, Prim::Icon { icon: Icon::VolumeOff, .. })).count() >= 2, "the disc and the capsule's speaker");
        assert_eq!(plate(&scene, "cc-ring").map(|r| r.y), plate(&scene, "pop-slp").map(|r| r.y - 4.0), "the ring on the volume");
        let items = items(PopKind::Sound, &s);
        assert_eq!(items, [
            PopItem::Act(Action::System(SystemChange::Muted(false))),
            PopItem::Volume,
            PopItem::Act(Action::System(SystemChange::Output(69))),
            PopItem::Act(Action::System(SystemChange::Output(61))),
        ]);
    }

    #[test]
    fn the_wifi_popover_lists_networks_and_leads_to_settings() {
        let s = system(false);
        let scene = shown(PopKind::Wifi, &s, None);
        let texts = texts(&scene);
        for want in ["Подключено · Nova", "Гость", "Открытая сеть", "Настройки Wi‑Fi…"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        assert!(plate(&scene, "pop-row-0-sig-3").is_some(), "signal bars");
        assert_eq!(items(PopKind::Wifi, &s).last(), Some(&PopItem::Act(Action::Settings(SettingsAction::OpenAt(crate::chrome::settings_section::WIFI)))));
        let off = SystemState { wifi: Part::Ready(Wifi::default()), ..system(false) };
        assert!(texts_of(&shown(PopKind::Wifi, &off, None)).contains(&"Wi‑Fi выключен".to_string()));
        assert_eq!(items(PopKind::Wifi, &off), [PopItem::Act(Action::System(SystemChange::Wifi(true)))]);
        let missing = SystemState::default();
        assert!(items(PopKind::Sound, &missing).is_empty(), "not read yet: nothing to do");
        let mut searching = system(false);
        if let Part::Ready(w) = &mut searching.wifi {
            w.scanning = true;
        }
        assert!(texts_of(&shown(PopKind::Wifi, &searching, None)).contains(&"Поиск сетей…".to_string()));
        assert_eq!(items(PopKind::Wifi, &searching), items(PopKind::Wifi, &s), "the search's row does nothing");
    }

    fn items(kind: PopKind, s: &SystemState) -> Vec<PopItem> {
        pop_items(&PopView { kind, system: s, agents: AgentsPop::default(), music: None, ring: None, sliding: false })
    }

    fn texts_of(s: &Scene) -> Vec<String> {
        texts(s).into_iter().map(str::to_owned).collect()
    }
}
