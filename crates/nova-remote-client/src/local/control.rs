// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre, drawn by the client: what it shows comes from the
//! server ([`ControlModel`], in the server's [`Look`]), how it moves is this
//! side's — it grows out of the top bar's right pill and goes back on this
//! clock ([`ControlLive`], the compositor's own), a sheet grows out of its
//! tile, the keyboard ring glides, the control under the pointer lights
//! up, and a slider held follows this pointer. It is laid out with the
//! shell's own code ([`nova_shell_ui::build_control`]), so it looks as the
//! server's would, to the pixel.
//!
//! The server keeps its own control centre at rest, where its clicks land:
//! the content keeps its place while the shape grows, so a press goes to
//! the server where it is. A slider dragged sends the server its pointer
//! as before; the value drawn is this pointer's until the server reports a
//! new one after the release. At rest nothing here asks for a frame.

use nova_anim::RectF;
use super::dock::BitmapOf;
use super::parts::Drawn;
use super::press::Buttons;
use nova_paint::{slider, Measure, Prim};
use nova_remote_protocol::scene::local::control::{ControlModel, Game, Part, Ring, Sheet, SheetKind, Slider, SystemState, Tile};
use nova_remote_protocol::scene::local::{Look, Model};
use nova_shell_ui::{
    build_control, control_targets, highlights, sheet_rect, Action, ControlLayout, ControlLive, ControlRing, ControlSheet, ControlTile, ControlView,
    GameView, Hit, Scene, ShellInput, SheetView, SliderKey,
};
use std::time::Instant;

/// The control centre as this side has it.
#[derive(Default)]
pub struct LocalControl {
    /// What it shows, as last told; kept while it goes away.
    model: Option<ControlModel>,
    /// Its motion: from the frame that opened it until it has gone.
    live: Option<ControlLive>,
    /// The pointer on the screen; none off the window.
    pointer: Option<(f32, f32)>,
    /// A slider this pointer holds or let go of.
    held: Option<Held>,
    /// The last layout: where the pointer lights it up and takes a slider.
    laid: Scene,
    /// Its segment plates (Помощник's, a sheet's), sliding to a new choice
    /// on this clock, and any glass button pressed under this pointer.
    buttons: Buttons,
}

/// A slider of the control centre this pointer moved.
#[derive(Debug, Clone, Copy)]
struct Held {
    key: Slider,
    track: RectF,
    /// Its value under the pointer, in percent.
    percent: u8,
    /// The button is still down; let go, the value stays until the server's comes.
    down: bool,
}

impl std::fmt::Debug for LocalControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let open = self.live.as_ref().map(ControlLive::is_open);
        f.debug_struct("LocalControl").field("model", &self.model).field("open", &open).field("held", &self.held).finish_non_exhaustive()
    }
}

impl Drawn for LocalControl {
    fn model(&mut self, model: Model, _now: Instant) {
        if let Model::Control(model) = model {
            self.take(*model);
        }
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        let prims = self.lay_out(look, m);
        // As the compositor does once a scene is drawn: a plate whose
        // choice moved sets off from where this frame drew it.
        let motion = self.motion();
        self.buttons.drawn(&self.laid, now, motion);
        prims
    }

    fn step(&mut self, now: Instant) -> bool {
        self.advance(now)
    }

    fn takes_pointer(&self, at: (f32, f32)) -> bool {
        self.takes(at)
    }

    fn pointer(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        let motion = self.motion();
        self.point(at) | self.buttons.follow(&self.laid, at, now, motion)
    }

    /// The press lands on the server where it is: the content keeps its
    /// place while the shape grows. A slider under it is held from now.
    fn click(&mut self, at: (f32, f32), now: Instant) -> Option<(f32, f32)> {
        self.press(at);
        let motion = self.motion();
        self.buttons.press(&self.laid, at, now, motion);
        None
    }

    fn release(&mut self, now: Instant) -> bool {
        let motion = self.motion();
        self.let_go() | self.buttons.release(now, motion)
    }

    #[cfg(test)]
    fn laid(&self) -> &Scene {
        &self.laid
    }
}

impl LocalControl {
    /// What the server says it shows now, as of `now`.
    fn take(&mut self, model: ControlModel) {
        if !model.open {
            // Closed: it goes back into the pill from what it last showed.
            if let (Some(live), Some(last)) = (self.live.as_mut().filter(|l| l.is_open()), self.model.as_ref()) {
                live.close(last.pill);
            }
            self.held = None;
            return;
        }
        // The server's value has come back: it takes over from the pointer's.
        if self.held.is_some_and(|h| !h.down) {
            self.held = None;
        }
        let was = self.model.as_ref().filter(|_| self.live.as_ref().is_some_and(ControlLive::is_open)).and_then(|m| m.sheet);
        match &mut self.live {
            None => self.live = Some(ControlLive::opening(model.pill, model.panel, model.motion)),
            Some(live) if !live.is_open() => live.reopen(model.panel),
            Some(_) => {}
        }
        if let Some(live) = self.live.as_mut().filter(|_| was.map(|s| s.kind) != model.sheet.map(|s| s.kind)) {
            match model.sheet {
                Some(sheet) => {
                    let kind = sheet_kind(sheet.kind);
                    let tile = ControlLayout::new(model.panel).tile(kind.tile());
                    let to = sheet_rect(model.panel, kind, &view(&model, &model.system, None));
                    live.open_sheet(kind, tile, to, model.motion);
                }
                None => live.close_sheet(model.motion),
            }
        }
        self.model = Some(model);
    }

    /// Whether a press at `at` is this part's: anywhere while it is open,
    /// as a click outside closes it.
    fn takes(&self, at: (f32, f32)) -> bool {
        self.live.as_ref().is_some_and(ControlLive::is_open) && self.laid.top_hit(at.0, at.1).is_some()
    }

    /// The pointer is at `at` on the screen (`None`: off the window).
    /// Returns whether it looks different now.
    fn point(&mut self, at: Option<(f32, f32)>) -> bool {
        let before = self.hover().cloned();
        self.pointer = at;
        let mut changed = self.hover().cloned() != before;
        if let (Some(held), Some((x, _))) = (self.held.as_mut().filter(|h| h.down), at) {
            let percent = percent(slider::value_at(x, held.track));
            changed |= percent != held.percent;
            held.percent = percent;
        }
        changed
    }

    /// The button went down at `at`: a slider of it under the pointer is
    /// held from now. The press goes to the server where it is (the
    /// content keeps its place while the shape grows). Returns whether it
    /// looks different now.
    fn press(&mut self, at: (f32, f32)) -> bool {
        let open = self.live.as_ref().is_some_and(ControlLive::is_open);
        let hit = self.laid.top_hit(at.0, at.1).filter(|_| open).map(|h| h.action.clone());
        let Some(Action::Slide(key, track)) = hit else { return false };
        let key = match key {
            SliderKey::Volume => Slider::Volume,
            SliderKey::Brightness => Slider::Brightness,
            _ => return false,
        };
        self.held = Some(Held { key, track, percent: percent(slider::value_at(at.0, track)), down: true });
        true
    }

    /// The button came up: the value let go stays until the server's comes.
    fn let_go(&mut self) -> bool {
        let held = self.held.as_mut().filter(|h| h.down);
        held.map(|h| h.down = false).is_some()
    }

    /// Move to `now`. Returns whether it still moves.
    fn advance(&mut self, now: Instant) -> bool {
        let (Some(model), Some(live)) = (self.model.as_ref(), self.live.as_mut()) else { return false };
        let moving = live.tick(now, control_targets(model.panel, &view(model, &model.system, None))) | self.buttons.tick(&self.laid, now);
        if live.gone() {
            self.live = None;
            self.laid = Scene::default();
            self.buttons = Buttons::default();
        }
        moving
    }

    /// Its prims as they are now, in the server's `look`; nothing while it is not shown.
    fn lay_out(&mut self, look: &Look, m: &mut dyn Measure) -> Vec<Prim> {
        self.laid = self.lay(look, m).unwrap_or_default();
        self.laid.prims.clone()
    }

    /// Things move («Меньше движения» is off on the server).
    fn motion(&self) -> bool {
        self.model.as_ref().is_none_or(|m| m.motion)
    }

    /// The hit the pointer lights up, as the compositor's pointer has it.
    fn hover(&self) -> Option<&Hit> {
        let (x, y) = self.pointer?;
        self.laid.top_hit(x, y).filter(|h| highlights(&h.action))
    }

    fn lay(&self, look: &Look, m: &mut dyn Measure) -> Option<Scene> {
        let (model, live) = (self.model.as_ref()?, self.live.as_ref()?);
        let mut system = model.system.clone();
        if let Some(held) = self.held {
            match (held.key, &mut system.sound, &mut system.brightness) {
                (Slider::Volume, Part::Ready(sound), _) => sound.volume = held.percent,
                (Slider::Brightness, _, Part::Ready(brightness)) => brightness.percent = held.percent,
                _ => {}
            }
        }
        let held = self.held.filter(|h| h.down).map(|h| h.key);
        let mut view = view(model, &system, held);
        view.pose = Some(live.motion().pose());
        let (pressed, slides) = (self.buttons.pressed(), self.buttons.plates());
        let input = ShellInput {
            control: Some(view),
            pressed: &pressed,
            slides: &slides,
            game: game(model.game),
            blur: look.blur,
            hover: self.hover(),
            pointer: self.pointer.unwrap_or((0.0, 0.0)),
            ..ShellInput::bare(model.screen, model.zone, &look.theme, look.mode, look.solid)
        };
        Some(build_control(&input, m))
    }
}

/// A slider's value at `k` (0 to 1), as the compositor rounds it.
fn percent(k: f32) -> u8 {
    (k.clamp(0.0, 1.0) * 100.0).round() as u8
}

/// What the shell's control centre shows for `model`; the slider `held`
/// here shows its tip as the server's held one does.
fn view<'a>(model: &ControlModel, system: &'a SystemState, held: Option<Slider>) -> ControlView<'a> {
    ControlView {
        system,
        focus: model.focus,
        night: model.night,
        autonomy: model.autonomy as usize,
        screens: model.screens as usize,
        ring: model.ring.map(ring),
        sliding: held.or(model.sliding).map(|s| match s {
            Slider::Volume => SliderKey::Volume,
            Slider::Brightness => SliderKey::Brightness,
        }),
        sheet: model.sheet.map(|s: Sheet| SheetView { kind: sheet_kind(s.kind), ring: s.ring.map(|r| r as usize) }),
        pose: None,
    }
}

fn game(g: Game) -> GameView {
    GameView { installed: g.installed, on: g.on, shown: g.shown }
}

fn tile(t: Tile) -> ControlTile {
    match t {
        Tile::Network => ControlTile::Network,
        Tile::Focus => ControlTile::Focus,
        Tile::Sliders => ControlTile::Sliders,
        Tile::Buttons => ControlTile::Buttons,
        Tile::Assistant => ControlTile::Assistant,
    }
}

fn ring(r: Ring) -> ControlRing {
    match r {
        Ring::Tile(t) => ControlRing::Tile(tile(t)),
        Ring::Inner(t, i) => ControlRing::Inner(tile(t), i as usize),
    }
}

fn sheet_kind(k: SheetKind) -> ControlSheet {
    match k {
        SheetKind::Wifi => ControlSheet::Wifi,
        SheetKind::Bluetooth => ControlSheet::Bluetooth,
        SheetKind::Sound => ControlSheet::Sound,
        SheetKind::Focus => ControlSheet::Focus,
        SheetKind::Battery => ControlSheet::Battery,
    }
}

#[cfg(test)]
mod tests;
