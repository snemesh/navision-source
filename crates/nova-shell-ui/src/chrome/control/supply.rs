// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What powers the computer, as the control centre tells it: its own
//! battery, or the mains with the watts it draws, and beside it the charge
//! of its devices (a mouse, a keyboard) — the line under the round buttons
//! and the big figures of its sheet.

use super::sheets::sh;
use super::*;
use nova_system::{Battery, BatteryKind, Charge, Part};

/// What powers the computer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Supply<'a> {
    /// Its own battery (a laptop's).
    Battery(&'a Battery),
    /// The mains; the watts while they are measured.
    Mains(Option<u32>),
}

/// What powers the computer; none when there is nothing to tell (no battery
/// of its own, no meter, no device with a battery).
pub fn supply(system: &SystemState) -> Option<Supply<'_>> {
    let batteries = system.batteries.ready().map_or(&[][..], Vec::as_slice);
    if let Some(b) = batteries.iter().find(|b| b.system) {
        return Some(Supply::Battery(b));
    }
    match &system.draw {
        Part::Ready(d) => Some(Supply::Mains(d.watts)),
        _ if !batteries.is_empty() => Some(Supply::Mains(None)),
        _ => None,
    }
}

/// The batteries of the computer's devices, not its own.
pub(super) fn devices(system: &SystemState) -> impl Iterator<Item = &Battery> {
    system.batteries.ready().into_iter().flatten().filter(|b| !b.system)
}

/// What the battery is in.
pub(in crate::chrome) fn battery_icon(b: &Battery) -> Icon {
    match b.kind {
        BatteryKind::Keyboard => Icon::Keyboard,
        BatteryKind::Mouse | BatteryKind::Touchpad => Icon::Mouse,
        BatteryKind::Headset => Icon::Headset,
        BatteryKind::Gamepad => Icon::Gamepad,
        _ => Icon::Battery(b.percent),
    }
}

/// The sheet's title.
pub(super) fn title(system: &SystemState) -> &'static str {
    match supply(system) {
        Some(Supply::Battery(_)) => "Батарея",
        _ => "Питание",
    }
}

/// A device's battery running out: it shows in the danger colour.
fn low(b: &Battery) -> bool {
    b.percent <= 15 && b.charge != Charge::Charging
}

/// `.batt-line`: the computer's charge with a meter, or the plug with the
/// watts and the devices' charge at the right; it opens the sheet.
pub(super) fn line(c: &mut Ctx, l: &Layout, view: &ControlView, m: &mut dyn Measure) {
    let Some(supply) = supply(view.system) else { return };
    let line = l.battery();
    c.hits.push(Hit { rect: line, action: Action::OpenSheet(ControlSheet::Battery) });
    match supply {
        Supply::Battery(b) => charge_line(c, line, b, m),
        Supply::Mains(watts) => mains_line(c, line, watts, view.system, m),
    }
}

fn charge_line(c: &mut Ctx, line: RectF, b: &Battery, m: &mut dyn Measure) {
    let cy = line.y + line.h / 2.0;
    let st = c.ts(12.0, 500, c.text2());
    let label = format!("{}%", b.percent);
    let lw = m.text_width(&label, &st);
    let x = line.x + 8.0;
    c.text((x, cy - 12.0 * 1.3 / 2.0), label, st);
    // `.batt i` is 22 px wide, its nub reaching 4 px past it into the line's padding.
    let glyph_w = 22.0;
    let gx = line.x + line.w - 8.0 - glyph_w;
    let meter = RectF::new(x + lw + 10.0, cy - 3.0, (gx - 10.0 - (x + lw + 10.0)).max(0.0), 6.0);
    let track = c.pal().track;
    c.plate("cc-meter", meter, PlateStyle::fill(3.0, track, track));
    let [top, bottom] = c.pal().charge;
    let fill = meter.w * f32::from(b.percent.min(100)) / 100.0;
    if fill > 0.0 {
        c.plate("cc-meter-fill", RectF::new(meter.x, meter.y, fill.max(6.0), 6.0), PlateStyle { across: true, ..PlateStyle::fill(3.0, top, bottom) });
    }
    // The glyph's box is 28 px: its ring starts 1.2 px before `.batt i`.
    c.icon(RectF::new(gx - 1.2, cy - 14.0, 28.0, 28.0), Icon::Battery(b.percent), c.text2());
}

/// Gap between the plug and its words, and between the devices' charges.
const ICON_GAP: f32 = 6.0;
const DEVICE_GAP: f32 = 12.0;
const DEVICE_ICON: f32 = 14.0;

fn mains_line(c: &mut Ctx, line: RectF, watts: Option<u32>, system: &SystemState, m: &mut dyn Measure) {
    let cy = line.y + line.h / 2.0;
    let ink = c.text2();
    let st = c.ts(12.0, 500, ink);
    let ty = cy - 12.0 * 1.3 / 2.0;
    let x = line.x + 8.0;
    c.icon(RectF::new(x, cy - 8.0, 16.0, 16.0), Icon::Plug, ink);
    let badges: Vec<(&Battery, String, f32)> = devices(system)
        .map(|b| {
            let text = format!("{}%", b.percent);
            let w = DEVICE_ICON + 4.0 + m.text_width(&text, &st);
            (b, text, w)
        })
        .collect();
    let all = badges.iter().map(|(_, _, w)| w).sum::<f32>() + DEVICE_GAP * badges.len().saturating_sub(1) as f32;
    let right = line.x + line.w - 8.0;
    let tx = x + 16.0 + ICON_GAP;
    let full = match watts {
        Some(w) => format!("От сети · {w} Вт"),
        None => "От сети".into(),
    };
    // The words give way to the devices: the plug alone says «от сети».
    let label = match watts {
        Some(w) if !badges.is_empty() && tx + m.text_width(&full, &st) + DEVICE_GAP + all > right => format!("{w} Вт"),
        _ => full,
    };
    let taken = tx + m.text_width(&label, &st);
    c.text((tx, ty), label, st);
    // The devices' charge, in their order, as many as fit, flush right.
    let room = right - (taken + DEVICE_GAP);
    let mut used = 0.0;
    let fit = badges.iter().take_while(|(_, _, w)| {
        used += w + if used > 0.0 { DEVICE_GAP } else { 0.0 };
        used <= room
    });
    let fit: Vec<_> = fit.collect();
    let total: f32 = fit.iter().map(|(_, _, w)| w).sum::<f32>() + DEVICE_GAP * fit.len().saturating_sub(1) as f32;
    let mut bx = right - total;
    let danger = c.input.theme.accent.danger;
    for (b, text, w) in fit {
        let ink = if low(b) { danger } else { ink };
        c.icon(RectF::new(bx, cy - DEVICE_ICON / 2.0, DEVICE_ICON, DEVICE_ICON), battery_icon(b), ink);
        c.text((bx + DEVICE_ICON + 4.0, ty), text.clone(), TextStyle { color: ink, ..st });
        bx += w + DEVICE_GAP;
    }
}

/// `.bt-big` of a battery: the charge in big figures with what it means
/// under it, the bars of the last hours at the right.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
pub(super) fn charge_figures(c: &mut Ctx, x: f32, y: f32, w: f32, b: &Battery, pose: Option<SheetPose>, alpha: f32, m: &mut dyn Measure) {
    c.prims.push(Prim::Opacity(alpha));
    // `letter-spacing: -.03em`: tracking is in ems.
    let big = TextStyle { tracking: -0.03, ..c.ts(56.0, 700, c.text_color()) };
    c.text((x + 4.0, y + 4.0 + (60.0 - 56.0 * 1.3) / 2.0), format!("{}%", b.percent), big);
    let sub = match (b.charge, b.minutes) {
        (Charge::Discharging, Some(min)) => format!("Около {} ч {} мин", min / 60, min % 60),
        (Charge::Charging, Some(min)) => format!("До полной {} ч {} мин", min / 60, min % 60),
        (Charge::Charging, None) => "Заряжается".into(),
        (Charge::Full, _) => "Заряжена".into(),
        _ => String::new(),
    };
    let ss = c.ts(13.0, 400, c.text2());
    c.text((x + 4.0, y + 4.0 + 60.0 + (20.0 - 13.0 * 1.3) / 2.0), m.ellipsize(&sub, w - 220.0, &ss), ss);
    // `.bars`: up to 12 bars of 12 px, bottoms on the line under the sub.
    let bars = &b.history[b.history.len().saturating_sub(12)..];
    let [top, bottom] = c.pal().charge;
    let total = bars.len() as f32 * (sh::BAR + sh::BAR_GAP) - sh::BAR_GAP;
    let base = y + 4.0 + 80.0;
    for (i, pct) in bars.iter().enumerate() {
        // `.bars i` grow from the bottom one after another.
        let grown = pose.map_or(1.0, |p| p.bars.get(i).copied().unwrap_or(1.0));
        let h = (f32::from(*pct) * sh::BARS_H / 100.0).max(3.0) * grown;
        if h <= 0.0 {
            continue;
        }
        let bx = x + w - 4.0 - total + i as f32 * (sh::BAR + sh::BAR_GAP);
        c.plate(format!("cc-bar-{i}"), RectF::new(bx, base - h, sh::BAR, h), PlateStyle::fill(3.0, top, bottom));
    }
}

/// `.bt-big` of the mains: the watts in big figures (or «От сети» until
/// measured), what they count under them, a big plug at the right.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
pub(super) fn mains_figures(c: &mut Ctx, x: f32, y: f32, w: f32, watts: Option<u32>, system: &SystemState, alpha: f32, m: &mut dyn Measure) {
    c.prims.push(Prim::Opacity(alpha));
    let big = TextStyle { tracking: -0.03, ..c.ts(56.0, 700, c.text_color()) };
    let figure = watts.map_or_else(|| "От сети".into(), |w| format!("{w} Вт"));
    c.text((x + 4.0, y + 4.0 + (60.0 - 56.0 * 1.3) / 2.0), figure, big);
    let sub = match (watts, &system.draw) {
        (Some(_), _) => "От сети · процессор с графикой",
        (None, Part::Ready(_)) => "Измеряю потребление…",
        _ => "Ватты не видны: sudo scripts/install-power",
    };
    let ss = c.ts(13.0, 400, c.text2());
    let plug = 56.0;
    c.text((x + 4.0, y + 4.0 + 60.0 + (20.0 - 13.0 * 1.3) / 2.0), m.ellipsize(sub, w - 8.0 - plug - 12.0, &ss), ss);
    c.icon(RectF::new(x + w - 4.0 - plug, y + 4.0 + 80.0 - plug, plug, plug), Icon::Plug, c.text2().with_alpha(0.45));
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::{laptop, view};
    use super::*;
    use nova_system::Draw;

    fn desktop(watts: Option<u32>) -> SystemState {
        let device = |name: &str, kind, percent, charge| Battery { name: String::from(name), kind, percent, charge, ..Default::default() };
        SystemState {
            batteries: Part::Ready(vec![
                device("G502 X PLUS", BatteryKind::Mouse, 9, Charge::Discharging),
                device("Magic Keyboard", BatteryKind::Keyboard, 100, Charge::Charging),
            ]),
            draw: Part::Ready(Draw { watts }),
            profile: Part::Missing,
            ..laptop()
        }
    }

    #[test]
    fn what_powers_the_computer() {
        let system = laptop();
        assert!(matches!(supply(&system), Some(Supply::Battery(b)) if b.percent == 78), "a laptop's own battery");
        assert_eq!(supply(&desktop(Some(28))), Some(Supply::Mains(Some(28))));
        let no_meter = SystemState { draw: Part::Missing, ..desktop(None) };
        assert_eq!(supply(&no_meter), Some(Supply::Mains(None)), "the devices' charge is still worth a line");
        let bare = SystemState { batteries: Part::Ready(vec![]), ..no_meter };
        assert_eq!(supply(&bare), None);
        assert_eq!(devices(&desktop(None)).count(), 2);
        assert_eq!(devices(&system).count(), 0, "the laptop's own is not a device's");
        assert_eq!((title(&system), title(&desktop(None))), ("Батарея", "Питание"));
    }

    #[test]
    fn on_the_mains_the_line_shows_the_plug_the_watts_and_each_device() {
        let t = theme();
        let system = desktop(Some(28));
        let s = build(&ShellInput { control: Some(view(&system)), ..input(&t, &[]) }, &mut Mono);
        let l = Layout::new(plate(&s, "cc").unwrap());
        let line = l.battery();
        let icons: Vec<Icon> = s.prims.iter().filter_map(|p| match p { Prim::Icon { icon, rect, .. } if rect.y >= line.y && rect.y + rect.h <= line.y + line.h && rect.x >= line.x => Some(*icon), _ => None }).collect();
        assert_eq!(icons, [Icon::Plug, Icon::Mouse, Icon::Keyboard], "the mouse's charge is told as the mouse's");
        let texts = texts(&s);
        assert!(texts.contains(&"28 Вт") && texts.contains(&"9%") && texts.contains(&"100%"), "the words give way to the devices: {texts:?}");
        assert!(plate(&s, "cc-meter").is_none(), "no charge meter for the mains");
        assert_eq!(s.hit_test(line.x + 30.0, line.y + 14.0), Some(&Action::OpenSheet(ControlSheet::Battery)));
        let alone = SystemState { batteries: Part::Ready(vec![]), ..desktop(Some(28)) };
        let s = build(&ShellInput { control: Some(view(&alone)), ..input(&t, &[]) }, &mut Mono);
        assert!(super::super::super::testkit::texts(&s).contains(&"От сети · 28 Вт"), "room for the words without devices");
    }

    #[test]
    fn the_sheet_of_the_mains_tells_the_watts_and_lists_every_device() {
        let t = theme();
        let system = desktop(Some(28));
        let open = ControlView { sheet: Some(SheetView { kind: ControlSheet::Battery, ring: None }), ..view(&system) };
        let s = build(&ShellInput { control: Some(open), ..input(&t, &[]) }, &mut Mono);
        let texts = texts(&s);
        for want in ["Питание", "28 Вт", "От сети · процессор с графикой", "G502 X PLUS", "Magic Keyboard"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        let unmeasured = SystemState { draw: Part::Missing, ..desktop(None) };
        let open = ControlView { sheet: Some(SheetView { kind: ControlSheet::Battery, ring: None }), ..view(&unmeasured) };
        let s = build(&ShellInput { control: Some(open), ..input(&t, &[]) }, &mut Mono);
        assert!(texts_of(&s).iter().any(|t| t.contains("install-power")), "how to see the watts");
    }

    fn texts_of(s: &Scene) -> Vec<String> {
        texts(s).into_iter().map(String::from).collect()
    }
}
