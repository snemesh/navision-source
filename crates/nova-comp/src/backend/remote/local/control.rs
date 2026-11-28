// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre as a part the client draws itself
//! (`nova_remote_protocol::scene::local::control`): where it is in the
//! scene (an empty place while it is closed, so the client knows where to
//! draw it on its way out) and what it shows, owned. Closed, or open on
//! another screen, it is [`ControlModel::closed`].

use super::port::{ControlNow, Shell};
use super::PartNow;
use nova_anim::RectF;
use nova_core::OutputId;
use nova_remote_protocol::scene::local::control::{ControlModel, Game, Ring, Sheet, SheetKind, Slider, Tile};
use nova_remote_protocol::scene::local::Model;
use nova_shell_ui::{ControlRing, ControlSheet, ControlTile, Scene, SliderKey};

/// The control centre of `output`'s `scene`: always a slot, closed or open.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let span = scene.parts.control.clone();
    let (screen, zone) = shell.place(output);
    let model = shell.control(output).map(|now| model(now, screen, zone)).unwrap_or_else(ControlModel::closed);
    Some(PartNow { span, model: Model::Control(Box::new(model)), pictures: Vec::new() })
}

/// What the open control centre shows, owned, on `screen` with the
/// shell laid out in `zone` (both in the layout's points).
fn model(now: ControlNow, screen: RectF, zone: RectF) -> ControlModel {
    let game = now.game;
    ControlModel {
        open: true,
        zone: RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h),
        screen: (screen.w, screen.h),
        panel: now.panel,
        pill: now.pill,
        motion: now.motion,
        system: now.system.into_owned(),
        focus: now.focus,
        night: now.night,
        autonomy: now.autonomy.min(u8::MAX as usize) as u8,
        screens: now.screens.min(u8::MAX as usize) as u8,
        game: Game { installed: game.installed, on: game.on, shown: game.shown },
        ring: now.ring.map(ring),
        sliding: now.sliding.and_then(|s| match s {
            SliderKey::Volume => Some(Slider::Volume),
            SliderKey::Brightness => Some(Slider::Brightness),
            _ => None,
        }),
        sheet: now.sheet.map(|s| Sheet { kind: sheet_kind(s.kind), ring: s.ring.map(|r| r as u32) }),
    }
}

fn tile(t: ControlTile) -> Tile {
    match t {
        ControlTile::Network => Tile::Network,
        ControlTile::Focus => Tile::Focus,
        ControlTile::Sliders => Tile::Sliders,
        ControlTile::Buttons => Tile::Buttons,
        ControlTile::Assistant => Tile::Assistant,
    }
}

fn ring(r: ControlRing) -> Ring {
    match r {
        ControlRing::Tile(t) => Ring::Tile(tile(t)),
        ControlRing::Inner(t, i) => Ring::Inner(tile(t), i as u32),
    }
}

fn sheet_kind(k: ControlSheet) -> SheetKind {
    match k {
        ControlSheet::Wifi => SheetKind::Wifi,
        ControlSheet::Bluetooth => SheetKind::Bluetooth,
        // The client draws Звук's outputs; its inputs side is the local shell's for now.
        ControlSheet::Sound | ControlSheet::Mic => SheetKind::Sound,
        ControlSheet::Focus => SheetKind::Focus,
        ControlSheet::Battery => SheetKind::Battery,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_shell_ui::{FocusMode, GameView, SheetView};
    use nova_system::{Part as Ready, Sound, SystemState};

    #[test]
    fn the_open_control_centre_goes_as_the_shell_has_it() {
        let system = SystemState { sound: Ready::Ready(Sound { volume: 33, ..Default::default() }), ..SystemState::default() };
        let now = ControlNow {
            system: std::borrow::Cow::Owned(system.clone()),
            focus: Some(FocusMode::Sleep),
            night: true,
            autonomy: 1,
            screens: 2,
            ring: Some(ControlRing::Inner(ControlTile::Sliders, 1)),
            sliding: Some(SliderKey::Blur),
            sheet: Some(SheetView { kind: ControlSheet::Battery, ring: Some(3) }),
            game: GameView { installed: true, on: false, shown: false },
            pill: RectF::new(2300.0, 8.0, 240.0, 34.0),
            panel: RectF::new(2020.0, 52.0, 520.0, 324.0),
            motion: false,
        };
        let screen = RectF::new(1280.0, 0.0, 1280.0, 800.0);
        let m = model(now, screen, RectF::new(1280.0, 32.0, 1280.0, 768.0));
        assert!(m.open && !m.motion);
        assert_eq!(m.zone, RectF::new(0.0, 32.0, 1280.0, 768.0), "in the screen's own points");
        assert_eq!(m.system, system);
        assert_eq!((m.focus, m.night, m.autonomy, m.screens), (Some(FocusMode::Sleep), true, 1, 2));
        assert_eq!(m.ring, Some(Ring::Inner(Tile::Sliders, 1)));
        assert_eq!(m.sliding, None, "a slider of Settings is no slider of the control centre");
        assert_eq!(m.sheet, Some(Sheet { kind: SheetKind::Battery, ring: Some(3) }));
        assert_eq!(m.game, Game { installed: true, on: false, shown: false });
    }
}
