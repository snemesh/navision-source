// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Питание: the power profile as the control centre switches it
//! (`SystemChange::Profile`), what the computer draws from the mains, and a
//! row per battery — the computer's own and its devices' — with its charge
//! and a meter. What this computer lacks (power-profiles-daemon, a meter the
//! user may read) is said in its row, with what would bring it.

use super::super::control::{battery_icon, profile_label};
use super::*;
use nova_settings::{Known, PowerModel};
use nova_system::{Battery, BatteryKind, Charge, PowerProfile};

/// A battery's meter at the right of its row, as Лимиты' bars.
const BAR_W: f32 = 120.0;
const BAR_H: f32 = 6.0;
/// The figure of the charge left of the meter.
const FIGURE_W: f32 = 44.0;
/// At this charge or less, a battery that is not charging shows in the
/// danger colour, as the control centre's line does.
const LOW: u8 = 15;

/// Питание in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Питание"
    }
    fn words(&self) -> &'static str {
        "питание энергия батарея заряд ватты потребление режим экономия мощность power battery energy profile watts"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Питание", "Режим питания, потребление и батареи устройств")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Bolt, a.mint)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Режим питания", "Сейчас потребляет", "Батареи устройств"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        let device = |name: &str, kind, percent, charge| Battery { name: name.into(), kind, percent, charge, ..Default::default() };
        PowerModel {
            profile: Some(PowerProfile::Balanced),
            profiles: Known::Ready,
            meter: Known::Ready,
            watts: Some(38),
            batteries: vec![
                device("Magic Keyboard with Touch ID", BatteryKind::Keyboard, 100, Charge::Full),
                device("Logitech G502 X PLUS", BatteryKind::Mouse, 32, Charge::Discharging),
            ],
        }
        .into()
    }
}

impl From<PowerModel> for SettingsView<'_> {
    fn from(v: PowerModel) -> Self {
        SettingsView::new(section::POWER, v)
    }
}

impl Body for PowerModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let mut g = Group::new(c, "set-power-group", area.x, area.y, area.w);
        let icon = c.input.theme.accent.mint;
        match (self.profile, self.profiles) {
            (Some(on), _) => {
                let labels: Vec<&str> = PowerProfile::ALL.iter().map(|p| profile_label(*p)).collect();
                let chosen = PowerProfile::ALL.iter().position(|p| *p == on).unwrap_or(1);
                let action = |i: usize| Action::System(SystemChange::Profile(PowerProfile::ALL[i]));
                let segments = Trail::Segments { items: one_of(&labels, chosen), tint: Tint::Accent(c.accent()[1]), checks: false, action: &action };
                g.row(c, Row::new("set-power-profile", "Режим питания", profile_sub(on), segments).icon(Icon::Bolt, icon), m);
            }
            (None, Known::Missing) => {
                let sub = "Режимы переключает power-profiles-daemon, а его на этом компьютере нет: sudo apt install power-profiles-daemon";
                g.row(c, Row::new("set-power-profile", "Режим питания", sub, Trail::None).icon(Icon::Bolt, icon), m);
            }
            (None, _) => {
                g.row(c, Row::new("set-power-profile", "Режим питания", "Узнаю режим…", Trail::None).icon(Icon::Bolt, icon), m);
            }
        }
        draw_row(self, c, &mut g, m);
        let mut y = g.end(c);
        if !self.batteries.is_empty() {
            y = c.group_title(area.x, y + row::GROUP_GAP, "Батареи устройств");
            let mut g = Group::new(c, "set-power-batteries", area.x, y, area.w);
            for (i, b) in self.batteries.iter().enumerate() {
                battery_row(c, &mut g, i, b, m);
            }
            y = g.end(c);
        }
        let note = "Ватты считает счётчик энергии процессора (RAPL), и только пока открыта эта страница или пункт управления.";
        c.footnotes(area.x, y, area.w, area.y + area.h, &[note], m);
    }
}

/// What the chosen profile does, under its row.
fn profile_sub(p: PowerProfile) -> &'static str {
    match p {
        PowerProfile::Saver => "Экономия: процессор медленнее, батарея и вентиляторы бережнее",
        PowerProfile::Balanced => "Баланс: обычная работа",
        PowerProfile::Performance => "Мощность: для игр и сборки, расход выше",
    }
}

/// «Сейчас потребляет»: the watts, or why they are not seen.
fn draw_row(v: &PowerModel, c: &mut Ctx, g: &mut Group, m: &mut dyn Measure) {
    let (sub, figure) = match (v.meter, v.watts) {
        (Known::Ready, Some(w)) => ("Процессор с графикой, от сети", Some(format!("{w} Вт"))),
        (Known::Ready, None) | (Known::Unknown, _) => ("Измеряю…", None),
        (Known::Missing, _) => ("Счётчик энергии закрыт для пользователя: sudo scripts/install-power", None),
    };
    let st = c.ts(13.0, 500, c.text2());
    let w = figure.as_deref().map_or(0.0, |f| m.text_width(f, &st).ceil());
    let trail = if figure.is_some() { Trail::Space(w, 18.0) } else { Trail::None };
    let at = g.row(c, Row::new("set-power-draw", "Сейчас потребляет", sub, trail).icon(Icon::Plug, c.input.theme.accent.peach), m).control;
    if let Some(f) = figure {
        c.text((at.x, at.y + (at.h - 13.0 * 1.3) / 2.0), f, st);
    }
}

/// What the battery is in and how it charges, under its name.
fn battery_sub(b: &Battery) -> String {
    let kind = match b.kind {
        BatteryKind::Computer => "Компьютер",
        BatteryKind::Keyboard => "Клавиатура",
        BatteryKind::Mouse => "Мышь",
        BatteryKind::Touchpad => "Трекпад",
        BatteryKind::Headset => "Наушники",
        BatteryKind::Gamepad => "Геймпад",
        BatteryKind::Pen => "Перо",
        BatteryKind::Phone => "Телефон",
        BatteryKind::Other => "Устройство",
    };
    let time = |min: u32| format!("{} ч {} мин", min / 60, min % 60);
    let charge = match (b.charge, b.minutes) {
        (Charge::Charging, Some(min)) => format!("заряжается, до полной {}", time(min)),
        (Charge::Charging, None) => "заряжается".into(),
        (Charge::Discharging, Some(min)) => format!("разряжается, осталось {}", time(min)),
        (Charge::Discharging, None) => "разряжается".into(),
        (Charge::Full, _) => "заряжена".into(),
        (Charge::Unknown, _) => String::new(),
    };
    if charge.is_empty() {
        kind.into()
    } else {
        format!("{kind} · {charge}")
    }
}

/// A battery's row: its name, kind and charging, the figure and a meter.
fn battery_row(c: &mut Ctx, g: &mut Group, i: usize, b: &Battery, m: &mut dyn Measure) {
    let id = format!("set-power-battery-{i}");
    let sub = battery_sub(b);
    let low = b.percent <= LOW && b.charge != Charge::Charging;
    let colors = if low { c.input.theme.accent.danger_soft } else { c.input.theme.accent.sky };
    let row = Row::new(&id, &b.name, &sub, Trail::Space(FIGURE_W + BAR_W, 18.0)).icon(battery_icon(b), colors);
    let at = g.row(c, row, m).control;
    let st = c.ts(13.0, 500, c.text2());
    let figure = format!("{}%", b.percent.min(100));
    let fw = m.text_width(&figure, &st);
    c.text((at.x + FIGURE_W - 10.0 - fw, at.y + (at.h - 13.0 * 1.3) / 2.0), figure, st);
    let bar = RectF::new(at.x + FIGURE_W, at.y + (at.h - BAR_H) / 2.0, BAR_W, BAR_H);
    let track = c.pal().hair;
    c.plate(format!("{id}-track"), bar, PlateStyle::fill(BAR_H / 2.0, track, track));
    let [a, z] = if low { [c.input.theme.accent.danger; 2] } else { c.pal().charge };
    let done = RectF::new(bar.x, bar.y, (bar.w * f32::from(b.percent.min(100)) / 100.0).round().max(BAR_H), BAR_H);
    c.plate(format!("{id}-bar"), done, PlateStyle { across: true, ..PlateStyle::fill(BAR_H / 2.0, a, z) });
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    fn page(v: PowerModel) -> Scene {
        scene(&theme(), v.into())
    }

    #[test]
    fn each_profile_is_a_segment() {
        let t = theme();
        let s = scene(&t, view(section::POWER));
        for p in PowerProfile::ALL {
            assert!(s.hits.iter().any(|h| h.action == Action::System(SystemChange::Profile(p))), "{p:?}");
        }
        let texts = texts(&s);
        for want in ["38 Вт", "Сейчас потребляет", "Батареи устройств", "Magic Keyboard with Touch ID", "Мышь · разряжается", "32%"] {
            assert!(texts.contains(&want), "{want:?} in {texts:?}");
        }
    }

    #[test]
    fn without_the_daemon_the_page_says_so_and_offers_no_profiles() {
        let s = page(PowerModel { profiles: Known::Missing, meter: Known::Missing, ..Default::default() });
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::System(SystemChange::Profile(_)))));
        let texts = texts(&s);
        assert!(texts.iter().any(|t| t.contains("power-profiles-daemon")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("install-power")), "the meter: what opens it");
        assert!(!texts.contains(&"Батареи устройств"), "no batteries: no group");
        let unknown = page(PowerModel::default());
        assert!(texts_of(&unknown, "Узнаю режим…"), "not heard yet is not «missing»");
    }

    fn texts_of(s: &Scene, want: &str) -> bool {
        texts(s).contains(&want)
    }

    #[test]
    fn a_low_battery_that_is_not_charging_is_red_and_the_computer_has_its_time() {
        let b = Battery { name: "Батарея".into(), kind: BatteryKind::Computer, percent: 9, charge: Charge::Discharging, system: true, minutes: Some(75), ..Default::default() };
        assert_eq!(battery_sub(&b), "Компьютер · разряжается, осталось 1 ч 15 мин");
        let s = page(PowerModel { batteries: vec![b], ..Default::default() });
        assert!(plate(&s, "set-power-battery-0-bar").is_some());
        assert_eq!(battery_sub(&Battery { charge: Charge::Unknown, kind: BatteryKind::Other, ..Default::default() }), "Устройство");
    }
}
