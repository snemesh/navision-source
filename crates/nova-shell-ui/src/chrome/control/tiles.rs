// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre's tiles, drawn after the kit: icons on 32 px discs,
//! a title and a line under it, the sliders, the round Liquid Glass buttons
//! with the battery line under them ([`fn@super::supply`]), Помощник's segments.

use super::*;
use nova_paint::{slider, Glass, Slider, Tint};
use nova_system::Part;

const ICO: f32 = 32.0;

/// The kit's `.ico`: a 32 px disc, the accent (`on`) or the plain chip.
fn ico(c: &mut Ctx, id: &str, x: f32, cy: f32, icon: Icon, on: Option<[Color; 2]>) {
    let r = RectF::new(x, cy - ICO / 2.0, ICO, ICO);
    let fg = match on {
        Some(colors) => {
            c.raised(id, r, c.gradient(ICO / 2.0, colors), &c.glow(c.input.theme.glow.button, colors[1]));
            c.on_accent()
        }
        None => {
            // `.ico`: `inset 0 1px 0 var(--key-in), 0 0 0 .5px var(--edge-in), 0 2px 6px -3px rgba(20,20,60,.25)`.
            let p = c.pal();
            let key_in = Color::WHITE.with_alpha(if c.dark() { 0.12 } else { 0.9 });
            let style = PlateStyle { rim: key_in, ring: p.edge_in, ..PlateStyle::fill(ICO / 2.0, p.tile_strong_top, p.tile_strong_bottom) };
            let shade = Color::rgba(20.0 / 255.0, 20.0 / 255.0, 60.0 / 255.0, 0.25);
            c.raised(id, r, style, &[(2.0, 6.0, -3.0, shade)]);
            c.text_color()
        }
    };
    c.icon(RectF::new(x + 8.0, cy - 8.0, 16.0, 16.0), icon, fg);
}

/// A title (14/600) and a line under it (12/400), centred on `cy`.
fn lines(c: &mut Ctx, x: f32, cy: f32, max: f32, title: &str, sub: &str, m: &mut dyn Measure) {
    let b = c.ts(14.0, 600, c.text_color());
    let s = c.ts(12.0, 400, c.text2());
    c.text((x, cy - 17.0), m.ellipsize(title, max, &b), b);
    c.text((x, cy + 1.0), m.ellipsize(sub, max, &s), s);
}

/// A row of the network tile: whether it is on and the line under its
/// title, once known; how to switch it.
struct NetRow {
    icon: Icon,
    title: &'static str,
    state: Option<(bool, String)>,
    switch: fn(bool) -> SystemChange,
}

pub(super) fn network(c: &mut Ctx, l: &Layout, view: &ControlView, m: &mut dyn Measure) {
    let blue = c.accent();
    let rows = [
        NetRow {
            icon: Icon::Wifi,
            title: "Wi‑Fi",
            state: view.system.wifi.ready().map(|w| (w.on, if !w.on { "Выкл.".into() } else { w.network.clone().unwrap_or_else(|| "Не подключено".into()) })),
            switch: SystemChange::Wifi,
        },
        NetRow {
            icon: Icon::Bluetooth,
            title: "Bluetooth",
            state: view.system.bluetooth.ready().map(|b| (b.on, match (b.on, b.connected.len()) {
                (false, _) => "Выкл.".into(),
                (true, 0) => "Вкл.".into(),
                (true, n) => format!("Вкл., {}", nova_words::count(n, ["устройство", "устройства", "устройств"])),
            })),
            switch: SystemChange::Bluetooth,
        },
    ];
    let unknown = [view.system.wifi == Part::Unknown, view.system.bluetooth == Part::Unknown];
    for (i, NetRow { icon, title, state, switch: change }) in rows.into_iter().enumerate() {
        let row = l.network_row(i);
        let cy = row.y + row.h / 2.0;
        let on = state.as_ref().is_some_and(|(on, _)| *on);
        ico(c, &format!("cc-net-{i}"), row.x + 10.0, cy, icon, on.then_some(blue));
        let sub = match &state {
            Some((_, sub)) => sub.clone(),
            None if unknown[i] => "…".into(),
            None => "Недоступно".into(),
        };
        let tx = row.x + 10.0 + ICO + 10.0;
        lines(c, tx, cy, row.x + row.w - 10.0 - tx, title, &sub, m);
        // The row opens its sheet; its disc switches the radio at once.
        let sheet = if i == 0 { ControlSheet::Wifi } else { ControlSheet::Bluetooth };
        c.hits.push(Hit { rect: row, action: Action::OpenSheet(sheet) });
        if let Some((on, _)) = state {
            c.hits.push(Hit { rect: RectF::new(row.x + 10.0, cy - ICO / 2.0, ICO, ICO), action: Action::System(change(!on)) });
        }
    }
}

pub(super) fn sliders(c: &mut Ctx, l: &Layout, view: &ControlView, m: &mut dyn Measure) {
    let accent = c.accent();
    let track_c = c.pal().track;
    let knob = c.input.theme.chrome.knob;
    let ground = c.ground(false);
    let sound = view.system.sound.ready();
    let muted = sound.is_some_and(|s| s.muted);
    let parts = [
        (SliderKey::Volume, if muted { Icon::VolumeOff } else { Icon::Volume }, sound.map(|s| s.volume)),
        (SliderKey::Brightness, Icon::Sun, view.system.brightness.ready().map(|b| b.percent)),
    ];
    for (i, (key, icon, value)) in parts.into_iter().enumerate() {
        let row = l.slider_row(i);
        // The speaker opens Звук: mute and the outputs.
        if key == SliderKey::Volume && sound.is_some() {
            let speaker = l.speaker();
            if c.hovered(speaker, &Action::OpenSheet(ControlSheet::Sound)) {
                c.hover_plate("cc-speaker-hover", speaker);
            }
            c.hits.push(Hit { rect: speaker, action: Action::OpenSheet(ControlSheet::Sound) });
        }
        c.icon(RectF::new(row.x, row.y + 3.5, 15.0, 15.0), icon, c.text2());
        let track = l.slider(i);
        let v = value.unwrap_or(0).min(100);
        let shown = format!("{v}%");
        // `.sl.tipon`: the value over the knob while the pointer holds it.
        let tip = (view.sliding == Some(key)).then_some(shown.as_str());
        // Nothing to change (no output, a monitor without DDC): the kit's disabled 45 %.
        // Muted, the volume shows faint and still moves (moving it unmutes).
        let s = Slider { value: f32::from(v) / 100.0, accent, tip, disabled: value.is_none() || (key == SliderKey::Volume && muted) };
        c.prims.extend(s.prims(&format!("cc-slider-{i}"), track, &ground, track_c, knob, m));
        let reach = RectF::new(track.x - slider::KNOB / 2.0, row.y, track.w + slider::KNOB, row.h);
        c.hits.push(Hit { rect: reach, action: if value.is_some() { Action::Slide(key, track) } else { Action::Noop } });
    }
}

/// The glyph of a Фокус mode: the tile's and the top bar's while it is on.
pub(in crate::chrome) fn focus_icon(mode: FocusMode) -> Icon {
    match mode {
        FocusMode::DoNotDisturb => Icon::Moon,
        FocusMode::Work => Icon::Briefcase,
        FocusMode::Sleep => Icon::Bed,
        FocusMode::Personal => Icon::User,
    }
}

pub(super) fn focus(c: &mut Ctx, l: &Layout, view: &ControlView, m: &mut dyn Measure) {
    let t = l.tile(ControlTile::Focus);
    let cy = t.y + t.h / 2.0;
    let violet = c.violet();
    let icon = view.focus.map_or(Icon::Moon, focus_icon);
    ico(c, "cc-focus", t.x + 14.0, cy, icon, view.focus.is_some().then_some(violet));
    let tx = t.x + 14.0 + ICO + 10.0;
    lines(c, tx, cy, t.x + t.w - 14.0 - tx, "Фокус", sheets::focus_name(view.focus), m);
    // The tile opens the sheet of modes; its disc switches «Не беспокоить» (or the mode on) at once.
    c.hits.push(Hit { rect: t, action: Action::OpenSheet(ControlSheet::Focus) });
    let disc = RectF::new(t.x + 14.0, cy - ICO / 2.0, ICO, ICO);
    c.hits.push(Hit { rect: disc, action: Action::Focus(if view.focus.is_some() { None } else { Some(FocusMode::DoNotDisturb) }) });
}

/// The round buttons and the battery line; `base` is the tile's opacity,
/// each button comes in on its own from 85 %.
pub(super) fn buttons(c: &mut Ctx, l: &Layout, view: &ControlView, base: f32, m: &mut dyn Measure) {
    let night = c.input.theme.accent.night[1];
    let ground = c.ground(false);
    for (i, button) in RoundButton::ALL.into_iter().enumerate() {
        let hit = l.round(i);
        let e = view.pose.map_or(Entrance::REST, |p| p.rounds[i]);
        let side = hit.w * e.scale;
        let r = RectF::new(hit.x + (hit.w - side) / 2.0, hit.y + (hit.h - side) / 2.0, side, side);
        c.prims.push(Prim::Opacity(base * e.alpha));
        let (icon, on) = match button {
            RoundButton::Night => (Icon::Moon, view.night),
            RoundButton::Game => (Icon::Gamepad, c.input.game.on),
            RoundButton::SecondScreen => (Icon::Monitor, false),
            RoundButton::Appearance => (Icon::Gear, false),
        };
        let works = button.works(view.screens, c.input.game);
        let action = Action::Round(button);
        let tint = if on { Tint::Accent(night) } else { Tint::Clear };
        let glass = Glass::button(r.h, tint, &ground);
        let glass = if !works { glass.disabled() } else if c.hovered(hit, &action) { glass.hovered() } else { glass };
        c.lay(format!("cc-round-{i}"), r, &glass);
        let fg = if on { c.on_accent() } else { c.text_color() };
        let k = side / 40.0;
        c.icon(RectF::new(r.x + 11.0 * k, r.y + 11.0 * k, 18.0 * k, 18.0 * k), icon, if works { fg } else { fg.with_alpha(0.45) });
        c.hits.push(Hit { rect: hit, action: if works { action } else { Action::Noop } });
    }
    c.prims.push(Prim::Opacity(base));
    super::supply::line(c, l, view, m);
}

pub(super) fn assistant(c: &mut Ctx, l: &Layout, view: &ControlView, m: &mut dyn Measure) {
    let t = l.tile(ControlTile::Assistant);
    let cy = t.y + t.h / 2.0;
    let violet = c.violet();
    ico(c, "cc-nova", t.x + 14.0, cy, Icon::Spark, Some(violet));
    let items = [("Спрашивать", view.autonomy == 0), ("Автономно", view.autonomy == 1)];
    let seg_w = c.segments_width(&items, m);
    let sx = t.x + t.w - 14.0 - seg_w;
    let tx = t.x + 14.0 + ICO + 10.0;
    let sub = if view.autonomy == 0 { "Спрашивает перед действиями" } else { "Действует сам, отчитывается" };
    lines(c, tx, cy, sx - 10.0 - tx, "Помощник", sub, m);
    c.hits.push(Hit { rect: t, action: Action::Noop });
    let input = c.input;
    let hovered = |r: RectF, i: usize| input.hover.is_some_and(|h| h.rect == r && h.action == settings::AssistantAction::Autonomy(i).into());
    let hits = c.segments("cc-nova-seg", sx, cy, seg_w, &items, Tint::Accent(c.accent()[1]), false, &hovered, m);
    for (i, r) in hits.into_iter().enumerate() {
        c.hits.push(Hit { rect: r, action: settings::AssistantAction::Autonomy(i).into() });
    }
}
