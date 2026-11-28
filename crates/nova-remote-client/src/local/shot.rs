// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshot overlay, drawn by the client (`Part::Shot`): the server
//! says what it shows ([`ShotModel`]); this lays it out with the shell's
//! own code ([`nova_shell_ui::build_shot`]) as the server would, runs the
//! countdown and the flash on this side's clock from where the server says
//! they are, lights the panel's button under this pointer, and leads a
//! selection dragged out under it with the shell's own automaton
//! ([`AreaDrag`]), telling the server the area as it is let go of
//! (`Input::ShotArea`). The panel's glass buttons go in under this
//! pointer, and from the middle under a key the server says holds one, on
//! the shell's springs ([`Presses`]); the press goes to the server, which
//! acts on the release. The thumbnail and the loupe are the server's: they
//! are not drawn here.

use super::dock::BitmapOf;
use super::parts::Drawn;
use nova_anim::RectF;
use nova_paint::press::{share, KEY_POINT};
use nova_paint::{Measure, Presses, Prim};
use nova_remote_protocol::input::Input;
use nova_remote_protocol::scene::local::shot::{self as wire, PickerModel, ShotButton, ShotModel};
use nova_remote_protocol::scene::local::{KeyHeld, Look, Model};
use nova_shell_ui::shot::{countdown_at, countdown_due, flash_alpha, flash_over, AreaDrag, Released};
use nova_shell_ui::{build_shot, PickerView, RecSound, ShellInput, ShotHit, ShotKind, ShotMode, ShotScene, ShotView, WindowPick};
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub struct LocalShot {
    model: Option<ShotModel>,
    /// The countdown shown, by the server's number of its start, and when
    /// it started on this side's clock (`None`: before this clock's start,
    /// long over).
    countdown: Option<(u64, Option<Instant>)>,
    /// The flash shown, likewise.
    flash: Option<(u64, Option<Instant>)>,
    /// A selection dragged out under this pointer.
    drag: Option<Drag>,
    /// The selection let go of, shown until the server's next model.
    let_go: Option<Option<RectF>>,
    /// The area let go of, not told the server yet.
    told: Option<RectF>,
    /// The last layout's buttons, and the one under this pointer.
    laid: ShotScene,
    hot: Option<ShotHit>,
    /// The panel's glass buttons held or springing back.
    presses: Presses<ShotHit>,
    /// The button a key holds on the server, as last told; played once `fresh`.
    key: Option<KeyHeld<ShotButton>>,
    fresh: bool,
    /// The press a key began here, while it holds its button.
    by_key: Option<(u64, ShotHit)>,
    /// «Меньше движения» is off, as the last look said.
    motion: bool,
}

/// A press on the picker in area mode, as the compositor's own picker has it.
#[derive(Debug)]
struct Drag {
    auto: AreaDrag,
    /// The selection now.
    area: Option<RectF>,
}

/// The panel's buttons of Liquid Glass, which go in when pressed; the
/// others act on the press, on the server.
fn pressable(hit: ShotHit) -> bool {
    matches!(hit, ShotHit::Close | ShotHit::Capture)
}

fn hit(button: ShotButton) -> ShotHit {
    match button {
        ShotButton::Close => ShotHit::Close,
        ShotButton::Capture => ShotHit::Capture,
    }
}

impl LocalShot {
    fn picker(&self) -> Option<&PickerModel> {
        self.model.as_ref()?.picker.as_ref()
    }

    /// The screen, in its own points.
    fn screen(&self) -> RectF {
        let (w, h) = self.model.as_ref().map_or((0.0, 0.0), |m| m.size);
        RectF::new(0.0, 0.0, w, h)
    }

    /// The selection shown: the one dragged out here, the one let go of,
    /// or the server's.
    fn area(&self, picker: &PickerModel) -> Option<RectF> {
        match (&self.drag, self.let_go) {
            (Some(d), _) => d.area,
            (None, Some(area)) => area,
            (None, None) => picker.area,
        }
    }

    /// The last layout's glass button under `at`, and where it is.
    fn glass_at(&self, at: (f32, f32)) -> Option<(RectF, ShotHit)> {
        let hit = self.laid.hit(at.0, at.1).filter(|h| pressable(*h))?;
        self.laid.hits.iter().find(|(_, h)| *h == hit).copied()
    }

    /// The key the server told: a new press goes in from the middle, a
    /// key let go lets its button spring back.
    fn play_key(&mut self, now: Instant) {
        let told = self.key.map(|k| (k.since, hit(k.button)));
        if told == self.by_key {
            return;
        }
        if let Some((_, key)) = self.by_key.take() {
            if self.presses.held() == Some(&key) {
                self.presses.release(now, self.motion);
            }
        }
        if let Some((since, pressed)) = told {
            self.presses.press(pressed, KEY_POINT, now, self.motion);
            self.by_key = Some((since, pressed));
        }
    }

    /// The picker closed: what it held lets go with it, as on NovaOS.
    fn let_go_all(&mut self) {
        self.drag = None;
        self.presses = Presses::default();
        self.by_key = None;
    }

    /// The glass buttons' springs move to `now`; those of buttons the
    /// overlay does not show stop. Returns whether any still moves.
    fn springs(&mut self, now: Instant) -> bool {
        let (open, laid) = (self.picker().is_some(), &self.laid);
        self.presses.tick(now, |h| open && laid.hits.iter().any(|(_, on)| on == h))
    }

    /// The overlay at `now`, as the server's `shot_view` has it.
    fn view(&self, now: Instant) -> ShotView<'_> {
        let Some(model) = &self.model else { return ShotView::default() };
        let picker = model.picker.as_ref().map(|p| {
            let area = self.area(p);
            PickerView {
                kind: kind(p.kind),
                mode: mode(p.mode),
                area,
                area_px: area.map_or((0, 0), |a| ((a.w as f64 * p.scale).round() as i32, (a.h as f64 * p.scale).round() as i32)),
                handles: p.kind == wire::ShotKind::Panel && self.drag.as_ref().is_none_or(|d| !matches!(d.auto, AreaDrag::New { started: true, .. })),
                window: p.window.as_ref().map(|w| WindowPick { rect: w.rect, name: w.name.clone(), radius: w.radius }),
                here: p.here,
                toolbar: p.toolbar,
                cursor: p.cursor,
                timer: p.timer,
                output_name: &p.output_name,
                hint: p.hint.as_deref(),
                hot: self.hot.filter(|h| !h.on_thumb()),
                pressed: self.presses.view(),
                loupe: None,
                text: p.text,
                record: p.record,
                sound: sound(p.sound),
            }
        });
        let countdown = model.countdown.zip(self.countdown.and_then(|(_, came)| came)).and_then(|(c, came)| {
            let elapsed = now.saturating_duration_since(came);
            (!countdown_due(c.total(), elapsed)).then(|| countdown_at(c.total(), elapsed, c.target))
        });
        let flash = model.flash.zip(self.flash.and_then(|(_, came)| came)).and_then(|(f, came)| {
            let t = nova_anim::clock::between(came, now);
            (!flash_over(t)).then(|| (f.rect, flash_alpha(t)))
        });
        ShotView { picker, countdown, flash, thumb: None }
    }
}

/// A moment the server numbers (`started`, `ago` before it was sent), and
/// when it started on this side's clock: the same number keeps this side's
/// clock, another starts it `ago` before `now` (`None` before this clock's
/// start: long over).
pub(super) fn came(kept: Option<(u64, Option<Instant>)>, started: Option<(u64, Duration)>, now: Instant) -> Option<(u64, Option<Instant>)> {
    let (started, ago) = started?;
    Some(kept.filter(|(n, _)| *n == started).unwrap_or_else(|| (started, now.checked_sub(ago))))
}

fn kind(kind: wire::ShotKind) -> ShotKind {
    match kind {
        wire::ShotKind::Quick => ShotKind::Quick,
        wire::ShotKind::Panel => ShotKind::Panel,
        wire::ShotKind::Share => ShotKind::Share,
    }
}

fn mode(mode: wire::ShotMode) -> ShotMode {
    match mode {
        wire::ShotMode::Screen => ShotMode::Screen,
        wire::ShotMode::Window => ShotMode::Window,
        wire::ShotMode::Area => ShotMode::Area,
    }
}

fn sound(sound: wire::RecSound) -> RecSound {
    match sound {
        wire::RecSound::Off => RecSound::Off,
        wire::RecSound::Mic => RecSound::Mic,
        wire::RecSound::System => RecSound::System,
        wire::RecSound::Both => RecSound::Both,
    }
}

impl Drawn for LocalShot {
    fn model(&mut self, model: Model, now: Instant) {
        let Model::Shot(model) = model else { return };
        self.countdown = came(self.countdown, model.countdown.map(|c| (c.started, c.ago())), now);
        self.flash = came(self.flash, model.flash.map(|f| (f.started, f.ago())), now);
        let key = model.picker.as_ref().and_then(|p| p.key);
        self.fresh |= key != self.key;
        self.key = key;
        if model.picker.is_none() {
            self.let_go_all();
        }
        if self.drag.is_none() {
            self.let_go = None;
        }
        self.model = Some(*model);
    }

    fn told_motion(&mut self, motion: bool) {
        self.motion = motion;
    }

    /// Closed on the server with a key or a button still held (Esc closes
    /// it in the key's own handler): no model comes without the picker,
    /// and opened again its buttons are at rest, as on NovaOS. The model
    /// stays: the server does not send it again unchanged.
    fn gone(&mut self, _now: Instant) {
        self.let_go_all();
        self.key = None;
        self.fresh = false;
        self.let_go = None;
        self.hot = None;
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        self.motion = look.motion;
        if std::mem::take(&mut self.fresh) {
            self.play_key(now);
        }
        // The springs where they are at `now`, as the server draws them.
        self.springs(now);
        let Some(model) = &self.model else { return Vec::new() };
        let view = self.view(now);
        if view.picker.is_none() && view.countdown.is_none() && view.flash.is_none() {
            self.laid = ShotScene::default();
            return Vec::new();
        }
        let input = ShellInput { blur: look.blur, ..ShellInput::bare(model.size, model.zone, &look.theme, look.mode, look.solid) };
        let scene = build_shot(&input, &view, m);
        let prims = [scene.below, scene.above, scene.under_loupe, scene.over_loupe].concat();
        self.laid = ShotScene { hits: scene.hits, ..ShotScene::default() };
        prims
    }

    fn step(&mut self, now: Instant) -> bool {
        let view = self.view(now);
        let runs = view.countdown.is_some() || view.flash.is_some();
        runs | self.springs(now) | self.fresh
    }

    fn takes_pointer(&self, _at: (f32, f32)) -> bool {
        // The picker has the pointer over the whole screen, as on NovaOS.
        self.picker().is_some()
    }

    /// A dragged selection follows the pointer, the button under it lights
    /// up; off the glass button held here it springs back, back on it goes
    /// in again. A key's press does not follow the pointer.
    fn pointer(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        let screen = self.screen();
        let mut changed = false;
        if let Some(held) = self.presses.held().copied().filter(|_| self.by_key.is_none()) {
            let on = at.and_then(|at| self.glass_at(at).filter(|(_, h)| *h == held).map(|(r, _)| share(r, at)));
            changed |= self.presses.over(on, now, self.motion);
        }
        if let (Some(at), Some(d)) = (at, &mut self.drag) {
            let area = d.auto.follow(d.area, (at.0 as f64, at.1 as f64), screen);
            changed |= area != d.area;
            d.area = area;
        }
        let hot = at.filter(|_| self.picker().is_some()).and_then(|(x, y)| self.laid.hit(x, y));
        changed |= hot != self.hot;
        self.hot = hot;
        changed
    }

    fn click(&mut self, at: (f32, f32), now: Instant) -> Option<(f32, f32)> {
        // A press on the panel's buttons goes to the server as it is (a
        // glass one goes in here where it is pressed); one on the screen
        // in area mode starts a selection here.
        self.picker()?;
        if let Some((rect, hit)) = self.glass_at(at) {
            self.by_key = None;
            self.presses.press(hit, share(rect, at), now, self.motion);
            return None;
        }
        let p = self.picker().filter(|p| p.mode == wire::ShotMode::Area)?;
        if self.laid.hit(at.0, at.1).is_some_and(|h| !h.on_thumb()) {
            return None;
        }
        let (auto, area) = AreaDrag::press(kind(p.kind), self.area(p), (at.0 as f64, at.1 as f64));
        self.drag = Some(Drag { auto, area });
        self.told = None;
        None
    }

    fn release(&mut self, now: Instant) -> bool {
        let let_go = self.by_key.is_none() && self.presses.release(now, self.motion).is_some();
        let (Some(d), Some(p)) = (self.drag.take(), self.picker()) else { return let_go };
        let kind = kind(p.kind);
        // A sliver dragged out is no selection: the last area taken on
        // this screen stands in for it, else the screen's middle.
        let fallback = p.last_area.unwrap_or_else(|| nova_core::area::default_area(self.screen()));
        let (told, shown) = match d.auto.release(kind, d.area, fallback) {
            Released::Take(r) => (Some(r), Some(r)),
            Released::Area(a) if kind == ShotKind::Quick => (None, a),
            Released::Area(a) => (a, a),
        };
        self.told = told;
        self.let_go = Some(shown);
        true
    }

    fn told(&mut self, screen: &str) -> Option<Input> {
        self.told.take().map(|area| Input::ShotArea { screen: screen.to_owned(), area })
    }
}

#[cfg(test)]
mod tests {
    // T42: the overlay drawn here from the server's model, on this side's
    // clock, is the server's at each moment; the area dragged out under this
    // pointer goes to the server as it is let go of.
    //
    // The model (`Model::Shot`) and the input (`Input::ShotArea`) are not in
    // the protocol yet: the tests write them as the wire is to carry them
    // (by their names, in CBOR), so that they build before the protocol has
    // them; a field the protocol names otherwise fails them.

    use super::*;
    use crate::local::testkit::Mono;
    use nova_anim::RectF;
    use nova_remote_protocol::wire;
    use nova_shell_ui::shot::{countdown_at, flash_alpha, flash_over, AreaDrag, Released};
    use nova_paint::press::{share, KEY_POINT};
    use nova_paint::Presses;
    use nova_shell_ui::{build_shot, PickerView, RecSound, ShellInput, ShotHit, ShotKind, ShotMode, ShotView};
    use nova_theme::{Mode, Theme};
    use serde_json::{json, Value};
    use std::time::Duration;

    const SIZE: (f32, f32) = (1280.0, 800.0);
    const ZONE: RectF = RectF { x: 0.0, y: 32.0, w: 1280.0, h: 768.0 };
    const SCREEN: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };
    /// The panel's first selection: the middle of the screen.
    const AREA: RectF = RectF { x: 320.0, y: 200.0, w: 640.0, h: 400.0 };
    const SCALE: f64 = 2.0;

    fn look() -> Look {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Dark, blur: true, solid: false, motion: true, recolor: None }
    }

    fn rect(r: RectF) -> Value {
        json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
    }

    /// The picker of `kind` with the selection `area`, as the server sends it.
    fn picker(kind: &str, area: Option<RectF>) -> Value {
        json!({
            "kind": kind,
            "mode": "Area",
            "area": area.map(rect),
            "scale": SCALE,
            "window": null,
            "here": true,
            "toolbar": kind == "Panel",
            "cursor": false,
            "timer": 3,
            "output_name": "HDMI-A-1",
            "hint": null,
            "text": false,
            "record": false,
            "sound": "Off",
        })
    }

    /// The overlay's model: its picker, a countdown of `total` started at the
    /// server's moment `started`, a flash started at `flashed`.
    fn model(picker: Option<Value>, countdown: Option<(Duration, u64)>, flash: Option<(RectF, u64)>) -> Model {
        let shot = json!({
            "size": [SIZE.0, SIZE.1],
            "zone": rect(ZONE),
            "picker": picker,
            "countdown": countdown.map(|(total, started)| json!({ "total_ms": total.as_millis() as u64, "started": started, "target": [rect(AREA), 0.0] })),
            "flash": flash.map(|(r, started)| json!({ "rect": rect(r), "started": started })),
        });
        let sent = json!({ "Shot": shot });
        wire::decode(&wire::encode(&sent).unwrap()).unwrap_or_else(|e| panic!("this build has no Model::Shot as the wire is to carry it: {e}; sent {sent}"))
    }

    /// The server's picker of `kind` with `area`, as it draws it.
    fn servers_picker(kind: ShotKind, area: Option<RectF>, dragging_new: bool) -> PickerView<'static> {
        PickerView {
            kind,
            mode: ShotMode::Area,
            area,
            area_px: area.map_or((0, 0), |a| ((a.w as f64 * SCALE).round() as i32, (a.h as f64 * SCALE).round() as i32)),
            handles: kind == ShotKind::Panel && !dragging_new,
            window: None,
            here: true,
            toolbar: kind == ShotKind::Panel,
            cursor: false,
            timer: 3,
            output_name: "HDMI-A-1",
            hint: None,
            hot: None,
            pressed: Vec::new(),
            loupe: None,
            text: false,
            record: false,
            sound: RecSound::Off,
        }
    }

    /// The overlay as the server lays it out: under and over the
    /// thumbnail's picture, the loupe's (none here) after them.
    fn servers(look: &Look, view: &ShotView<'_>) -> Vec<Prim> {
        let input = ShellInput { blur: look.blur, ..ShellInput::bare(SIZE, ZONE, &look.theme, look.mode, look.solid) };
        let s = build_shot(&input, view, &mut Mono);
        [s.below, s.above, s.under_loupe, s.over_loupe].concat()
    }

    fn drawn(shot: &mut LocalShot, look: &Look, at: Instant) -> Vec<Prim> {
        shot.prims(look, &mut Mono, &mut |_| None, at)
    }

    #[test]
    fn overlay_matches_server() {
        let (look, t0) = (look(), Instant::now());
        let total = Duration::from_secs(3);

        // The panel as it opens: at 0, the server's own.
        let mut shot = LocalShot::default();
        shot.model(model(Some(picker("Panel", Some(AREA))), None, None), t0);
        let panel = ShotView { picker: Some(servers_picker(ShotKind::Panel, Some(AREA), false)), ..Default::default() };
        let mine = drawn(&mut shot, &look, t0);
        assert!(!mine.is_empty(), "the panel is drawn here");
        assert_eq!(mine, servers(&look, &panel), "the panel at 0");

        // A 3 s countdown that came at t0: at its start, its middle, its last
        // second, on this side's clock from the moment it came.
        let mut shot = LocalShot::default();
        shot.model(model(None, Some((total, 7)), None), t0);
        for ms in [0, 1500, 2999] {
            let at = t0 + Duration::from_millis(ms);
            let view = ShotView { countdown: Some(countdown_at(total, at - t0, Some((AREA, 0.0)))), ..Default::default() };
            assert_eq!(drawn(&mut shot, &look, at), servers(&look, &view), "the countdown at {ms} ms");
            assert!(shot.step(at), "the countdown runs at {ms} ms: frames are due");
        }

        // The flash of the selection taken: at 0, its middle, its end.
        let mut shot = LocalShot::default();
        shot.model(model(None, None, Some((AREA, 9))), t0);
        for ms in [0, 160, 319] {
            let at = t0 + Duration::from_millis(ms);
            let t = nova_anim::clock::between(t0, at);
            assert!(!flash_over(t), "the flash is still there at {ms} ms");
            let view = ShotView { flash: Some((AREA, flash_alpha(t))), ..Default::default() };
            assert_eq!(drawn(&mut shot, &look, at), servers(&look, &view), "the flash at {ms} ms");
            assert!(shot.step(at), "the flash fades at {ms} ms: frames are due");
        }
        let over = t0 + nova_anim::clock::stretch(nova_shell_ui::shot::FLASH);
        assert_eq!(drawn(&mut shot, &look, over), Vec::<Prim>::new(), "the flash is gone");
        assert!(!shot.step(over + Duration::from_millis(16)), "faded: nothing more to draw");
    }

    #[test]
    fn overlay_matches_server_when_its_model_comes_again() {
        // A model that comes again with the same countdown (the selection
        // moved on the server) keeps this side's clock: the countdown does
        // not start over.
        let (look, t0) = (look(), Instant::now());
        let total = Duration::from_secs(3);
        let mut shot = LocalShot::default();
        shot.model(model(Some(picker("Panel", Some(AREA))), Some((total, 7)), None), t0);
        let moved = RectF { x: 100.0, ..AREA };
        shot.model(model(Some(picker("Panel", Some(moved))), Some((total, 7)), None), t0 + Duration::from_millis(1000));
        let at = t0 + Duration::from_millis(1500);
        let view = ShotView {
            picker: Some(servers_picker(ShotKind::Panel, Some(moved), false)),
            countdown: Some(countdown_at(total, at - t0, Some((AREA, 0.0)))),
            ..Default::default()
        };
        assert_eq!(drawn(&mut shot, &look, at), servers(&look, &view), "1.5 s into the countdown that came at t0");

        // Another countdown (a new start) does start over.
        shot.model(model(None, Some((total, 8)), None), at);
        let view = ShotView { countdown: Some(countdown_at(total, Duration::ZERO, Some((AREA, 0.0)))), ..Default::default() };
        assert_eq!(drawn(&mut shot, &look, at), servers(&look, &view), "a new countdown from its start");

        // The overlay closed on the server: nothing here.
        shot.model(model(None, None, None), at);
        assert_eq!(drawn(&mut shot, &look, at), Vec::<Prim>::new(), "closed: nothing is drawn");
        assert!(!shot.step(at + Duration::from_millis(16)), "closed: no frames are due");
    }

    /// What the server hears of `input`, as the wire carries it.
    fn heard(input: Option<Input>) -> Option<Value> {
        input.map(|i| wire::decode::<Value>(&wire::encode(&i).unwrap()).unwrap())
    }

    fn area_input(screen: &str, r: RectF) -> Value {
        json!({ "ShotArea": { "screen": screen, "area": rect(r) } })
    }

    /// ⇧⊞4's picker: a press at `from`, the pointer through `path`; what
    /// the overlay shows on the way (checked against the server's, by the
    /// shared automaton) and what the release tells the server.
    fn drag(kind: &str, area: Option<RectF>, from: (f32, f32), path: &[(f32, f32)]) -> (Option<RectF>, Option<Value>) {
        let (look, t0) = (look(), Instant::now());
        let shot_kind = if kind == "Panel" { ShotKind::Panel } else { ShotKind::Quick };
        let mut shot = LocalShot::default();
        shot.model(model(Some(picker(kind, area)), None, None), t0);
        assert!(shot.takes_pointer(from), "the picker takes the pointer over the whole screen: the parts under it do not see it");
        shot.pointer(Some(from), t0);
        shot.click(from, t0);
        let at = |p: (f32, f32)| (p.0 as f64, p.1 as f64);
        let (mut auto, mut a) = AreaDrag::press(shot_kind, area, at(from));
        let mut t = t0;
        for &to in path {
            t += Duration::from_millis(16);
            shot.pointer(Some(to), t);
            a = auto.follow(a, at(to), SCREEN);
            let new = matches!(auto, AreaDrag::New { started: true, .. });
            let view = ShotView { picker: Some(servers_picker(shot_kind, a, new)), ..Default::default() };
            assert_eq!(drawn(&mut shot, &look, t), servers(&look, &view), "{kind}: the selection under this pointer at {to:?}");
        }
        shot.release(t);
        let expected = match auto.release(shot_kind, a, AREA) {
            Released::Take(r) => Some(r),
            Released::Area(r) if shot_kind == ShotKind::Panel => r,
            Released::Area(_) => None,
        };
        let told = heard(shot.told("built-in"));
        assert_eq!(heard(shot.told("built-in")), None, "{kind}: the release is told once");
        (expected, told)
    }

    #[test]
    fn rect_sent_on_release() {
        // ⇧⊞4: an area dragged out goes to the server as it is let go of.
        let (area, told) = drag("Quick", None, (100.0, 100.0), &[(103.0, 102.0), (300.4, 250.6)]);
        assert_eq!(area, Some(RectF::new(100.0, 100.0, 200.0, 151.0)), "the shared automaton's area");
        assert_eq!(told, Some(area_input("built-in", RectF::new(100.0, 100.0, 200.0, 151.0))), "the server hears the area let go of");

        // Past the screen's edge: the area stays on the screen.
        let (area, told) = drag("Quick", None, (1000.0, 600.0), &[(1100.0, 700.0), (2500.0, 1200.0)]);
        assert_eq!(area, Some(RectF::new(1000.0, 600.0, 280.0, 200.0)), "kept on the screen");
        assert_eq!(told, area.map(|r| area_input("built-in", r)), "the area on the screen goes");

        // The panel: its selection moved goes too (the server takes it with «Снять»).
        let (area, told) = drag("Panel", Some(AREA), (640.0, 400.0), &[(700.0, 450.0), (740.0, 480.0)]);
        assert_eq!(area, Some(RectF { x: 420.0, y: 280.0, ..AREA }), "moved with the pointer");
        assert_eq!(told, area.map(|r| area_input("built-in", r)), "the panel's selection goes as it is let go of");
    }

    #[test]
    fn rect_sent_on_release_only_for_an_area() {
        // A click with no drag, and a line, take nothing: nothing is told.
        let (area, told) = drag("Quick", None, (100.0, 100.0), &[(102.0, 101.0)]);
        assert_eq!((area, told), (None, None), "a click takes nothing");
        let (area, told) = drag("Quick", None, (100.0, 100.0), &[(105.0, 100.0)]);
        assert_eq!((area, told), (None, None), "a line takes nothing");

        // No picker: the pointer is not the overlay's, and nothing is told.
        let t0 = Instant::now();
        let mut shot = LocalShot::default();
        shot.model(model(None, Some((Duration::from_secs(3), 7)), None), t0);
        assert!(!shot.takes_pointer((100.0, 100.0)), "a countdown takes no pointer");
        shot.click((100.0, 100.0), t0);
        shot.pointer(Some((300.0, 300.0)), t0);
        shot.release(t0);
        assert_eq!(heard(shot.told("built-in")), None, "no picker: nothing is let go of");
    }

    // T42b: the overlay on the Mac 1:1 with NovaOS — the panel's glass
    // buttons pressed here and by the server's keys, a sliver giving way
    // to the last area taken, the countdown and the flash going on after
    // a reconnect from where they are.
    //
    // As in T42, the model is written as the wire is to carry it; the
    // fields T42b adds to the protocol (`scene/local/shot.rs`):
    // `PickerModel.key: Option<KeyHeld<ShotButton>>` (`ShotButton`:
    // `Close`, `Capture`; `KeyHeld` of `scene/local.rs`, as the password's),
    // `PickerModel.last_area: Option<RectF>` (the last area taken on this
    // screen, in its points), `CountdownModel.ago_ms` and `FlashModel.ago_ms`
    // (how long ago it started when sent; `#[serde(default)]`: the T42
    // tests above send none).

    fn at(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    /// A moment far enough from the process's start that moments before it are moments too.
    fn start() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    /// The panel (⇧⊞5) in area mode, or the share bar of a program in
    /// `mode`, on this screen: its model, and the server's view of it.
    fn bar(kind: &str, mode: ShotMode) -> (Value, PickerView<'static>) {
        let (shot_kind, area) = if kind == "Share" { (ShotKind::Share, None) } else { (ShotKind::Panel, Some(AREA)) };
        let mut p = picker(kind, area);
        p["mode"] = json!(format!("{mode:?}"));
        p["toolbar"] = json!(true);
        (p, PickerView { mode, toolbar: true, ..servers_picker(shot_kind, area, false) })
    }

    /// The server's overlay of `view` with `hot` under the pointer and the springs' presses.
    fn lit(view: PickerView<'static>, hot: Option<ShotHit>, springs: &Presses<ShotHit>) -> ShotView<'static> {
        ShotView { picker: Some(PickerView { hot, pressed: springs.view(), ..view }), ..Default::default() }
    }

    /// Where the server's overlay of `view` has the button `hit`.
    fn button(look: &Look, view: PickerView<'static>, hit: ShotHit) -> RectF {
        let input = ShellInput { blur: look.blur, ..ShellInput::bare(SIZE, ZONE, &look.theme, look.mode, look.solid) };
        let laid = build_shot(&input, &ShotView { picker: Some(view), ..Default::default() }, &mut Mono);
        laid.hits.iter().find(|(_, h)| *h == hit).map(|(r, _)| *r).unwrap_or_else(|| panic!("no {hit:?} on the server's overlay"))
    }

    /// `prims` as `want`, told apart by their count when they differ.
    fn same(prims: &[Prim], want: &[Prim], what: &str) {
        assert!(prims == want, "{what}: {} prims on the Mac, {} on the server", prims.len(), want.len());
    }

    #[test]
    fn a_glass_button_of_the_panel_goes_in_under_the_macs_pointer_as_on_the_server() {
        // NovaOS (screen/shot/press.rs): close and «Снять» («Показать» on
        // the share bar) light up from where they are pressed, spring back
        // off the button and go in again back on it, on the shell's
        // springs (`Presses`); the press itself goes to the server, which
        // acts on the release.
        let look = look();
        for kind in ["Panel", "Share"] {
            for hit in [ShotHit::Capture, ShotHit::Close] {
                let t0 = start();
                let mode = if kind == "Share" { ShotMode::Screen } else { ShotMode::Area };
                let view = || bar(kind, mode).1;
                let model_of = bar(kind, mode).0;
                let mut shot = LocalShot::default();
                shot.model(model(Some(model_of), None, None), t0);
                let mut springs = Presses::default();
                same(&drawn(&mut shot, &look, t0), &servers(&look, &lit(view(), None, &springs)), &format!("{kind}: at rest"));
                let rect = button(&look, view(), hit);
                let down = (rect.x + rect.w * 0.3, rect.y + rect.h / 2.0);
                assert!(shot.takes_pointer(down), "{kind}: the picker takes the pointer");
                shot.pointer(Some(down), t0);
                assert_eq!(shot.click(down, t0), None, "{kind}: the press goes to the server where it is");
                springs.press(hit, share(rect, down), t0, true);
                for ms in [0, 16, 40, 120] {
                    let now = at(t0, ms);
                    springs.tick(now, |_| true);
                    if ms > 0 {
                        assert!(shot.step(now), "{kind} {hit:?}: {ms} ms in, the button still goes in: frames are due");
                    }
                    let prims = drawn(&mut shot, &look, now);
                    same(&prims, &servers(&look, &lit(view(), Some(hit), &springs)), &format!("{kind} {hit:?}: {ms} ms in"));
                    if ms > 0 {
                        assert!(prims != servers(&look, &lit(view(), Some(hit), &Presses::default())), "{kind} {hit:?}: {ms} ms in, it looks pressed");
                    }
                }
                // Off the button it springs back; back on, it goes in again.
                let off = (5.0, 5.0);
                shot.pointer(Some(off), at(t0, 140));
                springs.over(None, at(t0, 140), true);
                same(&drawn(&mut shot, &look, at(t0, 140)), &servers(&look, &lit(view(), None, &springs)), &format!("{kind} {hit:?}: off it"));
                shot.pointer(Some(down), at(t0, 200));
                springs.over(Some(share(rect, down)), at(t0, 200), true);
                same(&drawn(&mut shot, &look, at(t0, 200)), &servers(&look, &lit(view(), Some(hit), &springs)), &format!("{kind} {hit:?}: back on it"));
                // Let go over it: it springs back, lit under the pointer.
                shot.release(at(t0, 240));
                springs.release(at(t0, 240), true);
                let mut now = at(t0, 240);
                while springs.tick(now, |_| true) {
                    shot.step(now);
                    same(&drawn(&mut shot, &look, now), &servers(&look, &lit(view(), Some(hit), &springs)), &format!("{kind} {hit:?}: springing back"));
                    now += Duration::from_millis(16);
                    assert!(now < at(t0, 5000), "{kind} {hit:?}: it comes to rest");
                }
                shot.step(now);
                same(&drawn(&mut shot, &look, now), &servers(&look, &lit(view(), Some(hit), &springs)), &format!("{kind} {hit:?}: at rest under the pointer"));
                assert!(!shot.step(now + Duration::from_millis(16)), "{kind} {hit:?}: at rest nothing moves");
            }
        }
    }

    #[test]
    fn a_key_held_on_the_server_lights_its_button_from_the_middle_as_there() {
        // Enter holds «Снять», Esc the close button (screen/shot/press.rs
        // `press_key`): the model says which and from when, the Mac presses
        // it from the middle on its own clock, and lets it spring back when
        // the model says no key holds it.
        let look = look();
        for (button, hit) in [("Capture", ShotHit::Capture), ("Close", ShotHit::Close)] {
            let t0 = start();
            let rest = bar("Panel", ShotMode::Area).0;
            let view = || bar("Panel", ShotMode::Area).1;
            let mut held = rest.clone();
            held["key"] = json!({ "button": button, "since": 5 });
            let mut shot = LocalShot::default();
            let mut springs = Presses::default();
            shot.model(model(Some(held.clone()), None, None), t0);
            springs.press(hit, KEY_POINT, t0, true);
            for ms in [0, 16, 40, 120] {
                let now = at(t0, ms);
                springs.tick(now, |_| true);
                if ms > 0 {
                    assert!(shot.step(now), "{button}: {ms} ms in, frames are due");
                }
                same(&drawn(&mut shot, &look, now), &servers(&look, &lit(view(), None, &springs)), &format!("{button} held: {ms} ms in"));
            }
            // The model comes again with the same key (the selection moved): nothing starts over.
            shot.model(model(Some(held.clone()), None, None), at(t0, 160));
            springs.tick(at(t0, 160), |_| true);
            same(&drawn(&mut shot, &look, at(t0, 160)), &servers(&look, &lit(view(), None, &springs)), &format!("{button}: the same key, still held"));
            // The key went up: the button springs back.
            shot.model(model(Some(rest.clone()), None, None), at(t0, 200));
            springs.release(at(t0, 200), true);
            for ms in [200, 216, 260] {
                let now = at(t0, ms);
                springs.tick(now, |_| true);
                shot.step(now);
                same(&drawn(&mut shot, &look, now), &servers(&look, &lit(view(), None, &springs)), &format!("{button} let go: {ms} ms in"));
            }
            // Another press of the key (another moment): it goes in again.
            let mut again = rest.clone();
            again["key"] = json!({ "button": button, "since": 9 });
            shot.model(model(Some(again), None, None), at(t0, 300));
            springs.press(hit, KEY_POINT, at(t0, 300), true);
            for ms in [300, 340] {
                let now = at(t0, ms);
                springs.tick(now, |_| true);
                shot.step(now);
                same(&drawn(&mut shot, &look, now), &servers(&look, &lit(view(), None, &springs)), &format!("{button} again: {ms} ms in"));
            }
            // The panel closed (Esc acted): nothing is drawn, nothing moves.
            shot.model(model(None, None, None), at(t0, 400));
            assert_eq!(drawn(&mut shot, &look, at(t0, 400)), Vec::<Prim>::new(), "{button}: closed");
            assert!(!shot.step(at(t0, 416)), "{button}: closed, no frames are due");
        }
    }

    #[test]
    fn a_sliver_gives_way_to_the_last_area_taken_as_on_the_server() {
        // NovaOS (screen/shot/pointer.rs `shot_release`): a sliver dragged
        // out on the panel is no selection; the last area taken on this
        // screen stands in for it, else the middle of the screen — not the
        // selection before the press.
        let before = RectF::new(100.0, 100.0, 300.0, 200.0);
        let last = RectF::new(500.0, 300.0, 200.0, 150.0);
        let middle = RectF::new(320.0, 200.0, 640.0, 400.0);
        let to_rect = |r: nova_core::Rect| RectF::new(r.x, r.y, r.w, r.h);
        assert_eq!(to_rect(nova_core::area::default_area(nova_core::Rect::new(SCREEN.x, SCREEN.y, SCREEN.w, SCREEN.h))), middle, "the screen's middle");
        for (name, taken, fallback) in [("an area taken here before", Some(last), last), ("none taken here", None, middle)] {
            let (look, t0) = (look(), start());
            let mut p = picker("Panel", Some(before));
            p["last_area"] = taken.map_or(Value::Null, rect);
            let mut shot = LocalShot::default();
            shot.model(model(Some(p), None, None), t0);
            drawn(&mut shot, &look, t0);
            let from = (900.0, 80.0);
            shot.pointer(Some(from), t0);
            shot.click(from, t0);
            for (i, to) in [(903.0, 81.0), (905.0, 83.0)].into_iter().enumerate() {
                shot.pointer(Some(to), at(t0, 16 * (i as u64 + 1)));
            }
            assert!(shot.release(at(t0, 48)), "{name}: a selection was let go of");
            let shown = ShotView { picker: Some(servers_picker(ShotKind::Panel, Some(fallback), false)), ..Default::default() };
            same(&drawn(&mut shot, &look, at(t0, 48)), &servers(&look, &shown), &format!("{name}: the sliver gives way to {fallback:?}"));
            assert_eq!(heard(shot.told("built-in")), Some(area_input("built-in", fallback)), "{name}: the server hears the area that stands");
        }
    }

    #[test]
    fn the_share_bar_starts_no_selection_here_as_on_the_server() {
        // NovaOS: the share bar picks a screen or a window by the press
        // itself (screen/shot/pointer.rs `shot_press`), it never drags an
        // area out; on the Mac a press and a release on the screen start
        // no selection and tell the server nothing beyond the buttons.
        let look = look();
        for mode in [ShotMode::Screen, ShotMode::Window] {
            let t0 = start();
            let (p, view) = bar("Share", mode);
            let mut shot = LocalShot::default();
            shot.model(model(Some(p), None, None), t0);
            let rest = servers(&look, &lit(view, None, &Presses::default()));
            same(&drawn(&mut shot, &look, t0), &rest, &format!("share {mode:?}: at rest"));
            let from = (300.0, 300.0);
            shot.pointer(Some(from), t0);
            assert_eq!(shot.click(from, t0), None, "share {mode:?}: the press goes to the server where it is");
            shot.pointer(Some((500.0, 450.0)), at(t0, 16));
            shot.release(at(t0, 32));
            same(&drawn(&mut shot, &look, at(t0, 32)), &rest, &format!("share {mode:?}: no selection is drawn"));
            assert_eq!(heard(shot.told("built-in")), None, "share {mode:?}: no area is told");
        }
    }

    /// A model of a countdown of `total` and a flash, started at the
    /// server's moments `started`, `ago_ms` before it was sent.
    fn model_ago(countdown: Option<(Duration, u64, u64)>, flash: Option<(u64, u64)>) -> Model {
        let shot = json!({
            "size": [SIZE.0, SIZE.1],
            "zone": rect(ZONE),
            "picker": null,
            "countdown": countdown.map(|(total, started, ago)| json!({ "total_ms": total.as_millis() as u64, "started": started, "target": [rect(AREA), 0.0], "ago_ms": ago })),
            "flash": flash.map(|(started, ago)| json!({ "rect": rect(AREA), "started": started, "ago_ms": ago })),
        });
        let sent = json!({ "Shot": shot });
        wire::decode(&wire::encode(&sent).unwrap()).unwrap_or_else(|e| panic!("this build has no Model::Shot with ago_ms as the wire is to carry it: {e}; sent {sent}"))
    }

    fn countdown(total: Duration, elapsed: Duration) -> ShotView<'static> {
        ShotView { countdown: Some(countdown_at(total, elapsed, Some((AREA, 0.0)))), ..Default::default() }
    }

    #[test]
    fn after_a_reconnect_the_countdown_goes_on_from_where_it_is() {
        // A 10 s countdown 6 s in when the connection came back: the first
        // model of the new session says so, and the Mac shows «4», not
        // «10» (the server takes the shot in 4 s).
        let look = look();
        let total = Duration::from_secs(10);
        let t0 = start();
        let mut shot = LocalShot::default();
        shot.model(model_ago(Some((total, 7, 6000)), None), t0);
        for ms in [0, 1500, 3999] {
            let now = at(t0, ms);
            same(&drawn(&mut shot, &look, now), &servers(&look, &countdown(total, Duration::from_millis(6000 + ms))), &format!("{ms} ms after it came"));
            assert!(shot.step(now), "{ms} ms after it came: it still counts");
        }
        assert_eq!(drawn(&mut shot, &look, at(t0, 4000)), Vec::<Prim>::new(), "due when the server takes the shot");
        assert!(!shot.step(at(t0, 4016)), "due: no frames");

        // The same countdown again, later, with another «ago» (the model
        // changed for something else): this side's clock goes on.
        let mut shot = LocalShot::default();
        shot.model(model_ago(Some((total, 7, 1000)), None), t0);
        shot.model(model_ago(Some((total, 7, 5000)), None), at(t0, 1000));
        same(&drawn(&mut shot, &look, at(t0, 1500)), &servers(&look, &countdown(total, Duration::from_millis(2500))), "the same countdown keeps this side's clock");

        // Past its end, or a number out of reason: nothing is shown, nothing panics.
        for ago in [10_000, 25_000, u64::from(u32::MAX)] {
            let mut shot = LocalShot::default();
            shot.model(model_ago(Some((total, 7, ago)), None), t0);
            assert_eq!(drawn(&mut shot, &look, t0), Vec::<Prim>::new(), "{ago} ms ago: over");
            assert!(!shot.step(at(t0, 16)), "{ago} ms ago: no frames");
        }
    }

    #[test]
    fn after_a_reconnect_the_flash_goes_on_from_where_it_is() {
        let look = look();
        let t0 = start();
        let mut shot = LocalShot::default();
        shot.model(model_ago(None, Some((9, 160))), t0);
        let went_off = t0 - Duration::from_millis(160);
        for ms in [0, 80] {
            let now = at(t0, ms);
            let t = nova_anim::clock::between(went_off, now);
            assert!(!flash_over(t), "still there {ms} ms after it came");
            let view = ShotView { flash: Some((AREA, flash_alpha(t))), ..Default::default() };
            same(&drawn(&mut shot, &look, now), &servers(&look, &view), &format!("the flash {ms} ms after it came, 160 ms after it went off"));
        }
        let over = went_off + nova_anim::clock::stretch(nova_shell_ui::shot::FLASH);
        assert_eq!(drawn(&mut shot, &look, over), Vec::<Prim>::new(), "gone when it is gone on the server");
        for ago in [400, u64::from(u32::MAX)] {
            let mut shot = LocalShot::default();
            shot.model(model_ago(None, Some((9, ago))), t0);
            assert_eq!(drawn(&mut shot, &look, t0), Vec::<Prim>::new(), "{ago} ms ago: faded");
            assert!(!shot.step(at(t0, 16)), "{ago} ms ago: no frames");
        }
    }

    // Audit 6 of «Remote Navision» (as T54b for the orb): a look told
    // between two layouts holds from then on, not from the next layout:
    // «Меньше движения» turned on, a glass button pressed before the panel
    // is drawn again goes in at once, as NovaOS's.
    #[test]
    fn a_press_after_less_motion_was_told_goes_in_at_once() {
        let look = look();
        let t0 = start();
        let mut shot = LocalShot::default();
        shot.model(model(Some(bar("Panel", ShotMode::Area).0), None, None), t0);
        drawn(&mut shot, &look, t0);
        shot.told_motion(false);
        let rect = button(&look, bar("Panel", ShotMode::Area).1, ShotHit::Capture);
        let down = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        shot.pointer(Some(down), at(t0, 10));
        shot.click(down, at(t0, 10));
        assert!(!shot.step(at(t0, 26)), "with less motion it is in at once: no frames for it");
    }
}
