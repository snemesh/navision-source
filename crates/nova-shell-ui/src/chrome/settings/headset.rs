// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Bluetooth → a connected headset's page: its own features, as
//! it told them over its protocol (AirPods) — the charge of the left and
//! right bud and of the case and whether each is worn (a row of the device's
//! group, [`cells`]), the noise control and its switches, the microphone
//! (groups of their own, [`controls`]), as macOS shows AirPods. Only what
//! the headset told is drawn: nothing is promised that it cannot do.

use super::*;
use nova_system::{Cell, Device, Headset, HeadsetSet, MicSide, NoiseMode, Wear};

/// The row of charges: a battery and its percent, the part's name under it,
/// and the model in small type at the bottom.
const CELLS_H: f32 = 86.0;
const BATTERY: f32 = 28.0;
const PERCENT: f32 = 15.0;
const CAPTION: f32 = 12.0;

/// The charges the headset told, as a row of the device's group `g`.
pub(super) fn cells(c: &mut Ctx, g: &mut Group, h: &Headset, m: &mut dyn Measure) {
    let parts = parts(h);
    if !parts.is_empty() {
        let r = g.custom(c, CELLS_H, 0.0);
        draw_cells(c, r, &parts, &about(h), m);
    }
}

/// The noise control and the microphone of connected headphones `d`, each
/// a group under `y`, only what it told; returns the bottom (`y` for none).
pub(super) fn controls(c: &mut Ctx, d: &Device, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let Some(h) = d.headset.as_ref().filter(|_| d.connected) else { return y };
    let id = "set-bt-hs";
    let set = |s: HeadsetSet| Action::System(SystemChange::Headset { address: d.address.clone(), set: s });
    let rose = c.input.theme.accent.rose;
    let mut y = y;
    let noise = h.noise.filter(|_| !h.modes.is_empty());
    if noise.is_some() || h.conversation.is_some() || h.one_bud.is_some() {
        let top = c.group_title(x, y + row::GROUP_GAP, "Управление шумом");
        let mut g = Group::new(c, format!("{id}-noise-group"), x, top, w);
        if let Some(now) = noise {
            let labels: Vec<&str> = h.modes.iter().map(|m| m.label()).collect();
            let chosen = h.modes.iter().position(|m| *m == now).unwrap_or(usize::MAX);
            let pick = |k: usize| set(HeadsetSet::Noise(h.modes[k]));
            let trail = Trail::Segments { items: one_of(&labels, chosen), tint: Tint::Clear, checks: false, action: &pick };
            g.row(c, Row::new(&format!("{id}-noise"), "Режим", noise_sub(now), trail).under(true).icon(Icon::Headset, rose), m);
        }
        if let Some(on) = h.conversation {
            let (row_id, sub) = (format!("{id}-talk"), "Когда вы заговорите, музыка станет тише, а шум снаружи — слышнее");
            g.row(c, Row::new(&row_id, "Осведомлённость о разговоре", sub, Trail::Switch(on, set(HeadsetSet::Conversation(!on)))), m);
        }
        if let Some(on) = h.one_bud {
            let (row_id, sub) = (format!("{id}-one"), "Шумоподавление работает, даже когда в ухе один наушник");
            g.row(c, Row::new(&row_id, "Шумоподавление с одним наушником", sub, Trail::Switch(on, set(HeadsetSet::OneBud(!on)))), m);
        }
        y = g.end(c);
    }
    if let Some(side) = h.mic {
        const SIDES: [MicSide; 3] = [MicSide::Auto, MicSide::Left, MicSide::Right];
        let top = c.group_title(x, y + row::GROUP_GAP, "Микрофон");
        let mut g = Group::new(c, format!("{id}-mic-group"), x, top, w);
        let chosen = SIDES.iter().position(|s| *s == side).unwrap_or(0);
        let pick = |k: usize| set(HeadsetSet::Mic(SIDES[k]));
        let trail = Trail::Segments { items: one_of(&["Авто", "Левый", "Правый"], chosen), tint: Tint::Clear, checks: false, action: &pick };
        g.row(c, Row::new(&format!("{id}-mic"), "Микрофон", "Какой наушник слушает вас", trail), m);
        y = g.end(c);
    }
    y
}

/// What the noise mode does, under its row.
fn noise_sub(mode: NoiseMode) -> &'static str {
    match mode {
        NoiseMode::Off => "Шум снаружи не убирается и не усиливается",
        NoiseMode::Cancel => "Шум снаружи убирается",
        NoiseMode::Transparency => "Слышно всё вокруг",
        NoiseMode::Adaptive => "Шум убирается, голоса и сигналы вокруг слышны",
        NoiseMode::Unknown => "Наушники в режиме, который Navision не знает",
    }
}

/// One charge to show: its name, the charge and where the part is.
#[derive(Debug, Clone, PartialEq)]
struct Part {
    name: &'static str,
    cell: Cell,
    worn: Option<Wear>,
}

/// The parts the headset told the charge of, in macOS's order.
fn parts(h: &Headset) -> Vec<Part> {
    let part = |name, cell: Option<Cell>, worn| cell.map(|cell| Part { name, cell, worn });
    [part("Наушники", h.whole, None), part("Левый", h.left, h.left_worn), part("Правый", h.right, h.right_worn), part("Кейс", h.case, None)]
        .into_iter()
        .flatten()
        .collect()
}

/// The words under a part's charge: its name, where it is, whether it charges.
fn caption(p: &Part) -> String {
    let worn = p.worn.map(|w| match w {
        Wear::InEar => "в ухе",
        Wear::InCase => "в кейсе",
        Wear::Out => "не в ухе",
    });
    let charging = p.cell.charging.then_some("заряжается");
    [Some(p.name), worn, charging].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The model in small type: what it names itself, its number and firmware.
fn about(h: &Headset) -> String {
    let firmware = (!h.firmware.is_empty()).then(|| format!("прошивка {}", h.firmware));
    [Some(h.product.clone()), Some(h.model.clone()), firmware].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The charges side by side, each centred in its column.
fn draw_cells(c: &mut Ctx, r: RectF, parts: &[Part], about: &str, m: &mut dyn Measure) {
    let col = r.w / parts.len() as f32;
    let top = r.y + 12.0;
    for (k, p) in parts.iter().enumerate() {
        let cx = r.x + col * (k as f32 + 0.5);
        let pct = format!("{}%", p.cell.percent);
        let st = c.ts(PERCENT, 600, c.text_color());
        let bolt = if p.cell.charging { 14.0 } else { 0.0 };
        let line = BATTERY + 6.0 + m.text_width(&pct, &st) + bolt;
        let mut lx = cx - line / 2.0;
        c.icon(RectF::new(lx, top, BATTERY, BATTERY), Icon::Battery(p.cell.percent), c.text2());
        lx += BATTERY + 6.0;
        c.text((lx, top + (BATTERY - PERCENT * 1.3) / 2.0), pct.clone(), st);
        if p.cell.charging {
            let mint = c.input.theme.accent.mint[0];
            c.icon(RectF::new(lx + m.text_width(&pct, &st), top + 7.0, 14.0, 14.0), Icon::Bolt, mint);
        }
        let words = caption(p);
        let cs = c.ts(CAPTION, 500, c.text2());
        let words = m.ellipsize(&words, col - 8.0, &cs);
        c.text((cx - m.text_width(&words, &cs) / 2.0, top + BATTERY + 4.0), words, cs);
    }
    if !about.is_empty() {
        let st = c.ts(11.0, 400, c.text2());
        c.text((r.x + (r.w - m.text_width(about, &st)) / 2.0, r.y + r.h - 22.0), about.to_owned(), st);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::scene;
    use super::*;
    use nova_system::Part as Told;

    fn airpods() -> Headset {
        Headset {
            product: "AirPods Pro".into(),
            model: "A2698".into(),
            firmware: "6807".into(),
            left: Some(Cell { percent: 96, charging: false }),
            right: Some(Cell { percent: 100, charging: false }),
            case: Some(Cell { percent: 54, charging: true }),
            left_worn: Some(Wear::InEar),
            right_worn: Some(Wear::Out),
            noise: Some(NoiseMode::Cancel),
            modes: vec![NoiseMode::Transparency, NoiseMode::Adaptive, NoiseMode::Cancel],
            conversation: Some(true),
            one_bud: Some(false),
            ..Default::default()
        }
    }

    /// The headphones' own page.
    fn at(h: Option<Headset>, connected: bool) -> Scene {
        let pods = Device { address: "2C".into(), name: "AirPods Pro - Find My".into(), kind: nova_system::DeviceKind::Headset, connected, headset: h, ..Default::default() };
        let b = nova_system::Bluetooth { on: true, name: "build-node".into(), devices: vec![pods], ..Default::default() };
        let model = BluetoothModel { bluetooth: Told::Ready(b), page: nova_settings::BluetoothPage::Device("2C".into()), ..Default::default() };
        let model: &'static BluetoothModel = Box::leak(Box::new(model));
        scene(&theme(), BluetoothView { model }.into())
    }

    fn has_text(s: &Scene, want: &str) -> bool {
        s.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.contains(want)))
    }

    fn set(s: HeadsetSet) -> Action {
        Action::System(SystemChange::Headset { address: "2C".into(), set: s })
    }

    #[test]
    fn airpods_show_their_charges_and_controls() {
        let s = at(Some(airpods()), true);
        for want in ["96%", "100%", "54%", "Левый · в ухе", "Правый · не в ухе", "Кейс · заряжается", "AirPods Pro · A2698 · прошивка 6807", "Управление шумом", "Шумоподавление", "Адаптивный", "Осведомлённость о разговоре", "с одним наушником"] {
            assert!(has_text(&s, want), "{want}");
        }
        let actions: Vec<Action> = s.hits.iter().map(|h| h.action.clone()).collect();
        for want in [HeadsetSet::Noise(NoiseMode::Transparency), HeadsetSet::Noise(NoiseMode::Adaptive), HeadsetSet::Conversation(false), HeadsetSet::OneBud(true)] {
            assert!(actions.contains(&set(want)), "{want:?}");
        }
        assert!(!actions.contains(&set(HeadsetSet::Noise(NoiseMode::Off))), "«Off» was not offered");
        assert!(!has_text(&s, "Микрофон"), "no microphone setting told, none shown");
    }

    #[test]
    fn only_what_was_told_is_shown() {
        let mut h = Headset { right: Some(Cell { percent: 40, charging: false }), ..Default::default() };
        let s = at(Some(h.clone()), true);
        assert!(has_text(&s, "40%") && has_text(&s, "Правый"));
        assert!(!has_text(&s, "Левый") && !has_text(&s, "Управление шумом") && !has_text(&s, "Осведомлённость"));
        h.mic = Some(MicSide::Left);
        let s = at(Some(h), true);
        assert!(has_text(&s, "Микрофон") && s.hits.iter().any(|x| x.action == set(HeadsetSet::Mic(MicSide::Auto))));
        assert!(!has_text(&at(Some(airpods()), false), "Управление шумом"), "not connected: nothing");
        assert!(!has_text(&at(None, true), "Управление шумом"), "a headset that told nothing");
    }

    #[test]
    fn captions_say_where_a_part_is() {
        let p = |worn, charging| Part { name: "Левый", cell: Cell { percent: 5, charging }, worn };
        assert_eq!(caption(&p(Some(Wear::InCase), true)), "Левый · в кейсе · заряжается");
        assert_eq!(caption(&p(None, false)), "Левый");
        assert_eq!(about(&Headset::default()), "");
        let one = Headset { whole: Some(Cell { percent: 70, charging: false }), case: Some(Cell::default()), ..Default::default() };
        assert_eq!(parts(&one).iter().map(|p| p.name).collect::<Vec<_>>(), ["Наушники", "Кейс"]);
    }
}
