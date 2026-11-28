// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre (the kit's «Пункт управления»): a 520 × 324 glass panel
//! under the top bar's right pill, with tiles for the network, the volume and
//! brightness sliders, Фокус, a row of round buttons with the battery or the
//! mains under them, and Помощник's autonomy. Its geometry ([`Layout`]) and the way the
//! keyboard moves through it ([`ControlRing`]) are plain data, shared by the
//! drawing and the compositor.

mod live;
mod mic;
mod motion;
mod sheets;
pub(in crate::chrome) mod streams;
mod supply;
mod tiles;

use super::*;
pub use nova_system::{Change as SystemChange, FocusMode, SystemState};
pub use live::{targets, ControlLive};
pub use motion::{coverage, ControlMotion, ControlPose, Entrance, SheetPose};
pub use sheets::{sheet_items, sheet_rect, ControlSheet, SheetView};
pub(super) use sheets::device_icon;
pub(in crate::chrome) use sheets::{focus_label, profile_label};
pub(super) use tiles::focus_icon;
pub use supply::{supply, Supply};
pub(in crate::chrome) use supply::battery_icon;
use tiles::{assistant, buttons, focus, network, sliders};

/// Panel geometry (the kit's `.cc-body` and `#ccGrid`).
pub mod cc {
    pub const W: f32 = 520.0;
    pub const H: f32 = 324.0;
    pub const RADIUS: f32 = 26.0;
    pub const PAD: f32 = 14.0;
    pub const COL: f32 = 240.0;
    pub const GAP: f32 = 12.0;
    /// Below the top bar.
    pub const DROP: f32 = 10.0;
    pub const TILE_RADIUS: f32 = 16.0;
}

/// The tiles, in the order the keyboard ring starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlTile {
    Network,
    Focus,
    Sliders,
    Buttons,
    Assistant,
}

impl ControlTile {
    pub const ALL: [ControlTile; 5] = [ControlTile::Network, ControlTile::Focus, ControlTile::Sliders, ControlTile::Buttons, ControlTile::Assistant];

    /// How many controls Enter steps into (none: Enter acts on the tile).
    pub fn inner(self) -> usize {
        match self {
            ControlTile::Network | ControlTile::Sliders => 2,
            // The four round buttons, then the battery line.
            ControlTile::Buttons => 5,
            ControlTile::Focus | ControlTile::Assistant => 0,
        }
    }
}

/// The round buttons under Фокус, left to right. The game mode has the
/// kit's auto-brightness place: no computer here has a light sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoundButton {
    Night,
    Game,
    SecondScreen,
    Appearance,
}

impl RoundButton {
    pub const ALL: [RoundButton; 4] = [RoundButton::Night, RoundButton::Game, RoundButton::SecondScreen, RoundButton::Appearance];

    /// It does something on this computer: the game mode needs its session
    /// installed, a second screen a second monitor. One that does not is
    /// drawn disabled and the keyboard passes it by.
    pub fn works(self, screens: usize, game: GameView) -> bool {
        match self {
            RoundButton::Night | RoundButton::Appearance => true,
            RoundButton::Game => game.installed,
            RoundButton::SecondScreen => screens > 1,
        }
    }
}

/// Игровой режим (Steam on a console of its own), as the compositor sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GameView {
    /// Its session is installed here.
    pub installed: bool,
    /// It runs or is starting: the round button is lit.
    pub on: bool,
    /// It runs: the top bar has a gamepad after the desktops to go to it.
    pub shown: bool,
}

/// Where the keyboard is in the control centre: on a tile (the kit's ring),
/// or on one control inside it after Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlRing {
    Tile(ControlTile),
    Inner(ControlTile, usize),
}

/// An arrow key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

impl Arrow {
    fn dir(self) -> (f32, f32) {
        match self {
            Arrow::Left => (-1.0, 0.0),
            Arrow::Right => (1.0, 0.0),
            Arrow::Up => (0.0, -1.0),
            Arrow::Down => (0.0, 1.0),
        }
    }
}

/// What the control centre shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlView<'a> {
    pub system: &'a SystemState,
    /// The Фокус mode on, if any.
    pub focus: Option<FocusMode>,
    pub night: bool,
    /// Помощник: 0 asks before acting, 1 acts alone.
    pub autonomy: usize,
    /// Monitors connected: the second-screen button works with two or more.
    pub screens: usize,
    pub ring: Option<ControlRing>,
    /// The slider under the pointer: it shows its value in a tip.
    pub sliding: Option<SliderKey>,
    /// The sheet over the tiles, when one is open.
    pub sheet: Option<SheetView>,
    /// Where it is in its motion; `None`: at rest.
    pub pose: Option<ControlPose>,
}

/// Where the panel goes: under the right pill, its right edge on the pill's.
pub fn panel_rect(zone: RectF, shell: &ShellMetrics) -> RectF {
    let inset = shell.screen_inset;
    let x = (zone.x + zone.w - inset - cc::W).max(zone.x + inset);
    RectF::new(x, zone.y + shell.top_bar_inset + shell.top_bar_height + cc::DROP, cc::W, cc::H)
}

/// Where everything in the panel is (the kit's grid, in its pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub panel: RectF,
}

impl Layout {
    pub fn new(panel: RectF) -> Self {
        Self { panel }
    }

    pub fn tile(&self, t: ControlTile) -> RectF {
        let (x0, y0) = (self.panel.x + cc::PAD, self.panel.y + cc::PAD);
        let x1 = x0 + cc::COL + cc::GAP;
        match t {
            ControlTile::Network => RectF::new(x0, y0, cc::COL, 112.0),
            ControlTile::Sliders => RectF::new(x0, y0 + 112.0 + cc::GAP, cc::COL, 100.0),
            ControlTile::Focus => RectF::new(x1, y0, cc::COL, 60.0),
            ControlTile::Buttons => RectF::new(x1, y0 + 60.0 + cc::GAP, cc::COL, 152.0),
            ControlTile::Assistant => RectF::new(x0, y0 + 224.0 + cc::GAP, 2.0 * cc::COL + cc::GAP, 60.0),
        }
    }

    /// Wi‑Fi and Bluetooth (`.t-row`: 8 px by 10 around a 32 px icon and two lines).
    pub fn network_row(&self, i: usize) -> RectF {
        let t = self.tile(ControlTile::Network);
        // Two rows of 50 and a gap of 2 centred in the 100 px inside the tile's 6 px padding.
        RectF::new(t.x + 6.0, t.y + 5.0 + i as f32 * 52.0, t.w - 12.0, 50.0)
    }

    /// A slider row (`.slw`): its 15 px icon, then the slider.
    pub fn slider_row(&self, i: usize) -> RectF {
        let t = self.tile(ControlTile::Sliders);
        RectF::new(t.x + 16.0, t.y + 21.0 + i as f32 * 36.0, t.w - 32.0, nova_paint::slider::HEIGHT)
    }

    /// The volume's speaker, a disc round its 15 px icon before the track: it opens Звук.
    pub fn speaker(&self) -> RectF {
        let r = self.slider_row(0);
        RectF::new(r.x - 3.0, r.y + 0.5, 21.0, 21.0)
    }

    /// The slider's own box: the track's length × its height.
    pub fn slider(&self, i: usize) -> RectF {
        let r = self.slider_row(i);
        RectF::new(r.x + 25.0, r.y, r.w - 25.0, r.h)
    }

    /// Round button `i` (40 px, spread over the tile's width).
    pub fn round(&self, i: usize) -> RectF {
        let t = self.tile(ControlTile::Buttons);
        let gap = (t.w - 32.0 - 4.0 * 40.0) / 3.0;
        RectF::new(t.x + 16.0 + i as f32 * (40.0 + gap), t.y + 14.0, 40.0, 40.0)
    }

    /// The battery line at the bottom of the buttons' tile.
    pub fn battery(&self) -> RectF {
        let t = self.tile(ControlTile::Buttons);
        RectF::new(t.x + 8.0, t.y + t.h - 14.0 - 28.0, t.w - 16.0, 28.0)
    }

    /// The box the keyboard ring goes around.
    pub fn ring_rect(&self, ring: ControlRing) -> (RectF, f32) {
        match ring {
            ControlRing::Tile(t) => (self.tile(t), cc::TILE_RADIUS),
            ControlRing::Inner(ControlTile::Network, i) => (self.network_row(i), 12.0),
            ControlRing::Inner(ControlTile::Sliders, i) => (self.slider_row(i), 11.0),
            ControlRing::Inner(ControlTile::Buttons, 4) => (self.battery(), 10.0),
            ControlRing::Inner(ControlTile::Buttons, i) => (self.round(i), 20.0),
            ControlRing::Inner(t, _) => (self.tile(t), cc::TILE_RADIUS),
        }
    }
}

impl ControlRing {
    /// The ring after an arrow: to the nearest tile that way (the kit's
    /// `moveRing`), or along the controls inside a tile. Inside the sliders,
    /// left and right belong to the slider ([`Self::adjusts`]).
    pub fn step(self, arrow: Arrow) -> ControlRing {
        match self {
            ControlRing::Tile(t) => ControlRing::Tile(nearest(t, arrow)),
            ControlRing::Inner(t, i) => {
                let n = t.inner();
                let next = match (t, arrow) {
                    (ControlTile::Sliders, Arrow::Up) | (ControlTile::Network, Arrow::Up) => i.saturating_sub(1),
                    (ControlTile::Sliders, Arrow::Down) | (ControlTile::Network, Arrow::Down) => (i + 1).min(n - 1),
                    (ControlTile::Buttons, Arrow::Left) => i.saturating_sub(1),
                    (ControlTile::Buttons, Arrow::Right) => (i + 1).min(n - 1),
                    _ => i,
                };
                ControlRing::Inner(t, next)
            }
        }
    }

    /// The slider an arrow moves instead of the ring, and which way.
    pub fn adjusts(self, arrow: Arrow) -> Option<(SliderKey, i8)> {
        let ControlRing::Inner(ControlTile::Sliders, i) = self else { return None };
        let slider = if i == 0 { SliderKey::Volume } else { SliderKey::Brightness };
        match arrow {
            Arrow::Left => Some((slider, -1)),
            Arrow::Right => Some((slider, 1)),
            _ => None,
        }
    }
}

/// The tile nearest to `from` in the arrow's direction, by their centres;
/// `from` itself when there is none that way.
fn nearest(from: ControlTile, arrow: Arrow) -> ControlTile {
    let l = Layout::new(RectF::new(0.0, 0.0, cc::W, cc::H));
    let centre = |t: ControlTile| {
        let r = l.tile(t);
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let (cx, cy) = centre(from);
    let (dx, dy) = arrow.dir();
    let mut best = (from, f32::MAX);
    for t in ControlTile::ALL.into_iter().filter(|t| *t != from) {
        let (x, y) = centre(t);
        let (vx, vy) = (x - cx, y - cy);
        let along = vx * dx + vy * dy;
        if along <= 1.0 {
            continue;
        }
        let score = along + 2.0 * (vx * dy - vy * dx).abs();
        if score < best.1 {
            best = (t, score);
        }
    }
    best.0
}

/// The control centre over everything but dialogs.
pub(super) fn control_centre(c: &mut Ctx, view: &ControlView, m: &mut dyn Measure) {
    let rest = panel_rect(c.input.zone, &c.shell());
    let pose = view.pose;
    let shape = pose.map_or(rest, |p| p.panel);
    let alpha = pose.map_or(1.0, |p| p.alpha);
    let closing = pose.is_some_and(|p| p.closing);
    if alpha <= 0.0 {
        return;
    }
    let hits_start = c.hits.len();
    let (ow, oh) = c.input.output;
    // A click outside closes it, as the power menu.
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: Action::CloseControl });
    let p = c.pal().clone();
    c.prims.push(Prim::Opacity(alpha));
    c.panel_glass("cc", shape, pose.map_or(cc::RADIUS, |p| p.radius));
    // The content keeps its place while the shape grows around it (the
    // kit's `.cc-body` translated against the shape).
    let l = Layout::new(rest);
    let sheet_pose = pose.and_then(|p| p.sheet);
    let sheet_kind = sheet_pose.map(|s| s.kind).or(view.sheet.map(|s| s.kind));
    // Under a sheet the tiles fade to 35 % (`#ccGrid.dim`), its own tile goes,
    // and a click on them closes the sheet.
    let own = sheet_kind.map(|k| k.tile());
    let dim = pose.map_or(if view.sheet.is_some() { motion::DIMMED } else { 1.0 }, |p| p.dim);
    let own_alpha = pose.map_or(if view.sheet.is_some() { 0.0 } else { 1.0 }, |p| p.own_tile);
    let (prims_from, hits_from) = (c.prims.len(), c.hits.len());
    // `.tile`: a 0.5 px edge and `0 1px 2px rgba(20,20,60,.06)` outside, no hairline inside.
    let tile = PlateStyle { ring: Color::TRANSPARENT, ..c.tile(cc::TILE_RADIUS) };
    let tile_drops = [(0.0, 0.0, 0.5, p.edge_in), (1.0, 2.0, 0.0, Color::rgba(20.0 / 255.0, 20.0 / 255.0, 60.0 / 255.0, 0.06))];
    for (i, t) in ControlTile::ALL.into_iter().enumerate() {
        let e = pose.map_or(Entrance::REST, |p| p.tiles[i]);
        // In its turn of the queue, as far as the shape has reached it.
        let mut a = alpha * e.alpha * coverage(l.tile(t), shape);
        if Some(t) == own {
            a *= own_alpha;
            // Under its sheet for good: not drawn, no clicks.
            if a <= 0.0 {
                continue;
            }
        }
        let from = c.prims.len();
        c.prims.push(Prim::Opacity(a));
        c.raised(format!("cc-tile-{t:?}"), l.tile(t), tile, &tile_drops);
        match t {
            ControlTile::Network => network(c, &l, view, m),
            ControlTile::Sliders => sliders(c, &l, view, m),
            ControlTile::Focus => focus(c, &l, view, m),
            ControlTile::Buttons => buttons(c, &l, view, a, m),
            ControlTile::Assistant => assistant(c, &l, view, m),
        }
        shift(&mut c.prims[from..], e.dy);
    }
    if dim < 1.0 {
        dim_spans(&mut c.prims[prims_from..], dim);
    }
    c.prims.push(Prim::Opacity(alpha));
    match sheet_kind {
        Some(kind) => {
            c.hits.truncate(hits_from);
            if view.sheet.is_some() {
                c.hits.push(Hit { rect: rest, action: Action::CloseSheet });
            }
            let ring = view.sheet.and_then(|s| s.ring);
            let items = sheets::sheet(c, &l, view, sheets::SheetDraw { kind, ring, pose: sheet_pose, base: alpha }, m);
            if let Some((r, radius)) = ring.and_then(|i| items.get(i).copied()) {
                focus_ring(c, r, radius);
            }
        }
        None => {
            c.hits.insert(hits_from, Hit { rect: rest, action: Action::Noop });
            match (pose.and_then(|p| p.ring), view.ring) {
                (Some((r, radius, a)), Some(_)) => {
                    c.prims.push(Prim::Opacity(alpha * a));
                    focus_ring(c, r, radius);
                }
                (_, Some(ring)) => {
                    let (r, radius) = l.ring_rect(ring);
                    focus_ring(c, r, radius);
                }
                _ => {}
            }
        }
    }
    c.prims.push(Prim::Opacity(1.0));
    // Closing, it is only a picture on its way out.
    if closing {
        c.hits.truncate(hits_start);
    }
}

/// Moves `prims` down by `dy` (a part rising into place).
pub(super) fn shift(prims: &mut [Prim], dy: f32) {
    if dy == 0.0 {
        return;
    }
    for p in prims {
        match p {
            Prim::Plate { rect, .. } | Prim::Icon { rect, .. } | Prim::Bitmap { rect, .. } => rect.y += dy,
            Prim::Shadow { frame, .. } => frame.y += dy,
            Prim::Text { pos, .. } => pos.1 += dy,
            _ => {}
        }
    }
}

/// Everything in `prims` at `k` of its opacity: each [`Prim::Opacity`]
/// span in it fades, and no colour changes, so the text and icons drawn
/// keep their pixels as the tiles dim (a colour of another alpha is
/// another texture, made again each frame). `prims` starts with a span.
fn dim_spans(prims: &mut [Prim], k: f32) {
    debug_assert!(prims.first().is_none_or(|p| matches!(p, Prim::Opacity(_))), "a prim before any span would not dim");
    for p in prims {
        if let Prim::Opacity(a) = p {
            *a *= k;
        }
    }
}

/// The kit's `.ring` around `r`: 2 px of the accent 4 px out, and a 4 px
/// halo of it at 18 %. On dark tiles the accent's deep end falls short of
/// 3 : 1, so the ring takes its light end there.
pub(in crate::chrome) fn focus_ring(c: &mut Ctx, r: RectF, radius: f32) {
    let accent = if c.dark() { c.accent()[0] } else { c.accent()[1] };
    let grow = |r: RectF, by: f32| RectF::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by);
    let halo = PlateStyle { ring: accent.with_alpha(0.18), ring_w: 4.0, ..PlateStyle::fill(radius + 8.0, Color::TRANSPARENT, Color::TRANSPARENT) };
    c.plate("cc-ring-halo", grow(r, 8.0), halo);
    let line = PlateStyle { ring: accent, ring_w: 2.0, ..PlateStyle::fill(radius + 4.0, Color::TRANSPARENT, Color::TRANSPARENT) };
    c.plate("cc-ring", grow(r, 4.0), line);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_system::{Battery, BatteryKind, Bluetooth, Brightness, Charge, Device, DeviceKind, Network, Part, PowerProfile, Sound, Wifi};

    pub(super) fn laptop() -> SystemState {
        let net = |ssid: &str, connected| Network { ssid: ssid.into(), signal: 80, secure: true, connected, ..Default::default() };
        let dev = |a: &str, name: &str, kind, battery| Device { address: a.into(), name: name.into(), kind, connected: true, battery, ..Default::default() };
        let devices = vec![dev("01", "Наушники Sails", DeviceKind::Headset, Some(80)), dev("02", "Клавиатура K3", DeviceKind::Keyboard, None), dev("03", "Мышь MX", DeviceKind::Mouse, None)];
        SystemState {
            wifi: Part::Ready(Wifi { on: true, blocked: false, network: Some("Nova Studio".into()), networks: vec![net("Дом‑5G", false), net("Nova Studio", true), net("Гость", false)], ..Default::default() }),
            bluetooth: Part::Ready(Bluetooth { on: true, connected: devices.iter().map(|d| d.name.clone()).collect(), devices, ..Default::default() }),
            sound: Part::Ready(Sound { volume: 62, muted: false, output: "Динамики".into(), ..Default::default() }),
            brightness: Part::Ready(Brightness { percent: 80, displays: vec!["Экран".into()] }),
            batteries: Part::Ready(vec![Battery { name: "Батарея".into(), kind: BatteryKind::Computer, percent: 78, charge: Charge::Discharging, system: true, minutes: Some(320), history: vec![54, 71, 46, 86, 75, 61, 93, 79, 68, 82, 57, 36] }]),
            profile: Part::Ready(PowerProfile::Balanced),
            packages: Part::Ready(Default::default()),
            media: Part::Missing,
            draw: Part::Missing,
        }
    }

    pub(super) fn view(system: &SystemState) -> ControlView<'_> {
        ControlView { system, focus: None, night: false, autonomy: 0, screens: 1, ring: None, sliding: None, sheet: None, pose: None }
    }

    /// The text and icons of a scene with their colours: what their
    /// textures are made from.
    fn glyphs(s: &Scene) -> Vec<String> {
        s.prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text { text, style, .. } => Some(format!("{text} {:?}", style.color.to_rgba8())),
                Prim::Icon { icon, color, .. } => Some(format!("{icon:?} {:?}", color.to_rgba8())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_tiles_dim_under_a_sheet_and_their_glyphs_stay_as_they_were() {
        let t = theme();
        let system = laptop();
        let base = ControlMotion::rest(panel_rect(input(&t, &[]).zone, &t.shell)).pose();
        let at = |dim: f32| {
            let v = ControlView { sheet: Some(SheetView { kind: ControlSheet::Wifi, ring: None }), pose: Some(ControlPose { dim, ..base }), ..view(&system) };
            build(&ShellInput { control: Some(v), ..input(&t, &[]) }, &mut Mono)
        };
        let frames = [1.0, 0.8, 0.5, motion::DIMMED].map(at);
        // No colour of a text or an icon moves: each is drawn from the texture it had.
        for f in &frames[1..] {
            assert_eq!(glyphs(f), glyphs(&frames[0]));
        }
        // The spans fade instead.
        let spans = |s: &Scene| s.prims.iter().filter_map(|p| if let Prim::Opacity(a) = p { Some(*a) } else { None }).collect::<Vec<_>>();
        let (lit, dim) = (spans(&frames[0]), spans(&frames[3]));
        assert_eq!(lit.len(), dim.len());
        assert!(lit.iter().zip(&dim).any(|(a, b)| (a * motion::DIMMED - b).abs() < 1e-6 && *a > 0.0), "{lit:?} → {dim:?}");
    }

    #[test]
    fn the_panel_hangs_under_the_right_pill_as_in_the_kit() {
        let t = theme();
        let r = panel_rect(RectF::new(0.0, 0.0, 1080.0, 675.0), &t.shell);
        assert_eq!((r.x, r.y, r.w, r.h), (1080.0 - t.shell.screen_inset - 520.0, 8.0 + 34.0 + 10.0, 520.0, 324.0));
        let l = Layout::new(RectF::new(0.0, 0.0, cc::W, cc::H));
        // The kit's grid: two columns of 240, rows meeting at the bottom.
        let (net, sl, foc, ctl, nova) = (l.tile(ControlTile::Network), l.tile(ControlTile::Sliders), l.tile(ControlTile::Focus), l.tile(ControlTile::Buttons), l.tile(ControlTile::Assistant));
        assert_eq!((net.x, net.y, foc.x), (14.0, 14.0, 266.0));
        assert_eq!(sl.y + sl.h, ctl.y + ctl.h, "both columns end together");
        assert_eq!((nova.y, nova.w, nova.y + nova.h + 14.0), (250.0, 492.0, 324.0));
        assert_eq!(l.round(3).x + 40.0, ctl.x + ctl.w - 16.0, "the last round button on the tile's padding");
        assert_eq!(l.slider(0).x + l.slider(0).w, sl.x + sl.w - 16.0);
    }

    #[test]
    fn arrows_move_the_ring_as_in_the_kit() {
        use ControlTile::*;
        let step = |t, a| ControlRing::Tile(t).step(a);
        assert_eq!(step(Network, Arrow::Right), ControlRing::Tile(Focus));
        assert_eq!(step(Network, Arrow::Down), ControlRing::Tile(Sliders));
        assert_eq!(step(Focus, Arrow::Down), ControlRing::Tile(Buttons));
        assert_eq!(step(Buttons, Arrow::Left), ControlRing::Tile(Sliders));
        assert_eq!(step(Sliders, Arrow::Down), ControlRing::Tile(Assistant));
        assert_eq!(step(Assistant, Arrow::Up), ControlRing::Tile(Sliders), "the nearer of the two above");
        assert_eq!(step(Network, Arrow::Up), ControlRing::Tile(Focus), "its centre is higher, as in the kit");
        assert_eq!(step(Focus, Arrow::Up), ControlRing::Tile(Focus), "nothing that way: stays");
        let inside = ControlRing::Inner(Buttons, 0);
        assert_eq!(inside.step(Arrow::Right).step(Arrow::Right).step(Arrow::Right).step(Arrow::Right), ControlRing::Inner(Buttons, 4), "the battery line after the buttons");
        assert_eq!(ControlRing::Inner(Buttons, 4).step(Arrow::Right), ControlRing::Inner(Buttons, 4));
        assert_eq!(ControlRing::Inner(Sliders, 0).step(Arrow::Down), ControlRing::Inner(Sliders, 1));
        assert_eq!(ControlRing::Inner(Sliders, 1).adjusts(Arrow::Left), Some((SliderKey::Brightness, -1)));
        assert_eq!(ControlRing::Inner(Buttons, 1).adjusts(Arrow::Left), None);
    }

    #[test]
    fn the_panel_answers_clicks_and_closes_from_outside() {
        let t = theme();
        let system = laptop();
        let s = build(&ShellInput { control: Some(view(&system)), ..input(&t, &[]) }, &mut Mono);
        let panel = plate(&s, "cc").expect("the panel");
        let l = Layout::new(panel);
        let row = l.network_row(0);
        assert_eq!(s.hit_test(row.x + 100.0, row.y + 25.0), Some(&Action::OpenSheet(ControlSheet::Wifi)), "the row opens its sheet");
        assert_eq!(s.hit_test(row.x + 26.0, row.y + 25.0), Some(&Action::System(SystemChange::Wifi(false))), "its disc switches Wi‑Fi off");
        let bt = l.network_row(1);
        assert_eq!(s.hit_test(bt.x + 100.0, bt.y + 25.0), Some(&Action::OpenSheet(ControlSheet::Bluetooth)));
        assert_eq!(s.hit_test(bt.x + 26.0, bt.y + 25.0), Some(&Action::System(SystemChange::Bluetooth(false))));
        let sl = l.slider(0);
        assert_eq!(s.hit_test(sl.x - 5.0, sl.y + 11.0), Some(&Action::Slide(SliderKey::Volume, sl)), "the knob's overhang");
        let speaker = l.speaker();
        assert_eq!(s.hit_test(speaker.x + 10.0, speaker.y + 10.0), Some(&Action::OpenSheet(ControlSheet::Sound)), "the speaker opens Звук");
        let foc = l.tile(ControlTile::Focus);
        assert_eq!(s.hit_test(foc.x + 120.0, foc.y + 30.0), Some(&Action::OpenSheet(ControlSheet::Focus)));
        assert_eq!(s.hit_test(foc.x + 30.0, foc.y + 30.0), Some(&Action::Focus(Some(FocusMode::DoNotDisturb))), "the disc: «Не беспокоить» at once");
        let batt = l.battery();
        assert_eq!(s.hit_test(batt.x + 100.0, batt.y + 14.0), Some(&Action::OpenSheet(ControlSheet::Battery)));
        let night = l.round(0);
        assert_eq!(s.hit_test(night.x + 20.0, night.y + 20.0), Some(&Action::Round(RoundButton::Night)));
        let game = l.round(1);
        assert_eq!(s.hit_test(game.x + 20.0, game.y + 20.0), Some(&Action::Noop), "no game session installed: nothing to switch");
        let installed = build(&ShellInput { control: Some(view(&system)), game: GameView { installed: true, ..GameView::default() }, ..input(&t, &[]) }, &mut Mono);
        assert_eq!(installed.hit_test(game.x + 20.0, game.y + 20.0), Some(&Action::Round(RoundButton::Game)));
        assert_eq!(s.hit_test(panel.x + 4.0, panel.y + 4.0), Some(&Action::Noop), "the panel's own margin");
        assert_eq!(s.hit_test(20.0, 600.0), Some(&Action::CloseControl));
        let texts = texts(&s);
        for want in ["Wi‑Fi", "Nova Studio", "Bluetooth", "Вкл., 3 устройства", "Фокус", "Выкл.", "78%", "Помощник", "Спрашивает перед действиями", "Спрашивать", "Автономно"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
    }

    #[test]
    fn muted_the_speaker_is_crossed_out_and_the_volume_still_moves() {
        let t = theme();
        let mut system = laptop();
        if let Part::Ready(sound) = &mut system.sound {
            sound.muted = true;
        }
        let s = build(&ShellInput { control: Some(view(&system)), ..input(&t, &[]) }, &mut Mono);
        let l = Layout::new(plate(&s, "cc").unwrap());
        let sl = l.slider(0);
        assert_eq!(s.hit_test(sl.x + 50.0, sl.y + 11.0), Some(&Action::Slide(SliderKey::Volume, sl)), "moving it unmutes");
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::VolumeOff, .. })), "the speaker crossed out");
    }

    #[test]
    fn missing_parts_say_so_and_take_no_clicks() {
        let t = theme();
        let system = SystemState { brightness: Part::Missing, wifi: Part::Missing, batteries: Part::Ready(vec![]), ..laptop() };
        let s = build(&ShellInput { control: Some(view(&system)), ..input(&t, &[]) }, &mut Mono);
        let l = Layout::new(plate(&s, "cc").unwrap());
        let row = l.network_row(0);
        assert_eq!(s.hit_test(row.x + 26.0, row.y + 25.0), Some(&Action::OpenSheet(ControlSheet::Wifi)), "no switch on a missing radio: only its sheet");
        assert!(texts(&s).contains(&"Недоступно"));
        let sl = l.slider(1);
        assert_eq!(s.hit_test(sl.x + 50.0, sl.y + 11.0), Some(&Action::Noop), "no brightness to drag");
        assert!(!texts(&s).iter().any(|t| t.ends_with('%')), "no battery line without a battery");
    }

    #[test]
    fn the_clock_opens_it_and_its_pill_is_lit_while_open() {
        let t = theme();
        let closed = build(&input(&t, &[]), &mut Mono);
        let pill = plate(&closed, "bar-right").unwrap();
        let clock = closed.hits.iter().find(|h| h.action == Action::ToggleControl).expect("the clock is a button").rect;
        assert!(clock.x > pill.x && clock.x + clock.w < pill.x + pill.w);
        assert_eq!(closed.hit_test(clock.x + 5.0, clock.y + 10.0), Some(&Action::ToggleControl));
        assert!(plate(&closed, "bar-right-lit").is_none());
        let system = laptop();
        let open = build(&ShellInput { control: Some(view(&system)), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&open, "bar-right-lit").is_some());
        // The panel's right edge is the pill's.
        assert_eq!(plate(&open, "cc").map(|r| r.x + r.w), Some(pill.x + pill.w));
    }

    #[test]
    fn the_ring_goes_around_the_tile_or_the_control() {
        let t = theme();
        let system = laptop();
        let ring = |r| {
            let s = build(&ShellInput { control: Some(ControlView { ring: Some(r), ..view(&system) }), ..input(&t, &[]) }, &mut Mono);
            (plate(&s, "cc-ring").unwrap(), Layout::new(plate(&s, "cc").unwrap()))
        };
        let (r, l) = ring(ControlRing::Tile(ControlTile::Focus));
        let tile = l.tile(ControlTile::Focus);
        assert_eq!((r.x, r.w), (tile.x - 4.0, tile.w + 8.0));
        let (r, l) = ring(ControlRing::Inner(ControlTile::Buttons, 2));
        assert_eq!(r.x, l.round(2).x - 4.0);
    }
}
