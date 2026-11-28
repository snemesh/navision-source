// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshot overlay, for a client that draws it itself: what it
//! shows (the picker, a countdown, a flash) and when the countdown and the
//! flash started ([`ShotNow`]), so the client lays it out, runs them on its
//! own clock and leads a selection under its own pointer. It is drawn past
//! the shell's scene (`render::overlay_elements`): its slot is at the
//! scene's end, over every other part, and no prim of the scene is left out
//! for it. The thumbnail and the loupe stay the server's.

use super::port::Shell;
use super::{serial, PartNow};
use nova_anim::RectF;
use nova_core::OutputId;
use nova_remote_protocol::scene::local::shot::{self as wire, CountdownModel, FlashModel, PickerModel, ShotButton, ShotModel, ShotWindow};
use nova_remote_protocol::scene::local::{KeyHeld, Model};
use nova_shell_ui::{RecSound, Scene, ShotHit, ShotKind, ShotMode, ShotView};
use std::time::{Duration, Instant};

/// What the compositor has of a screen's overlay, as the port gives it.
pub(in crate::backend::remote) struct ShotNow<'a> {
    /// The overlay as the server draws it now (`NovaState::shot_view`).
    pub view: ShotView<'a>,
    /// The screen's size and its free part, in its own points.
    pub size: (f32, f32),
    pub zone: RectF,
    /// Physical pixels a point (the selection's size under it).
    pub scale: f64,
    /// The countdown's whole delay, and when it started.
    pub countdown: Option<(Duration, Instant)>,
    /// When the flash went off.
    pub flash: Option<Instant>,
    /// The panel's glass button a key holds down (Enter: «Снять», Esc:
    /// close), and when the key went down.
    pub key: Option<(ShotHit, Instant)>,
    /// The last area taken on this screen, in its own points: a sliver
    /// dragged out on the panel gives way to it.
    pub last_area: Option<RectF>,
}

/// The overlay of `output`, while its picker, a countdown or a flash shows there.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let mut model = None;
    shell.shot(output, &mut |now| {
        let v = &now.view;
        if v.picker.is_some() || v.countdown.is_some() || v.flash.is_some() {
            model = Some(self::model(now, Instant::now(), &serial));
        }
    });
    let end = scene.prims.len();
    Some(PartNow { span: end..end, model: model?, pictures: Vec::new() })
}

/// The wire's overlay of `now`, gathered at `at`: what it shows, and its
/// moments as `moment` numbers them ([`serial`]), so it does not change
/// while they run; how long before `at` they started, for a session that
/// comes in on them (the model's equality leaves that out).
pub(super) fn model(now: &ShotNow<'_>, at: Instant, moment: &dyn Fn(Instant) -> u64) -> Model {
    let ago = |started: Instant| at.saturating_duration_since(started).as_millis() as u64;
    let picker = now.view.picker.as_ref().map(|p| PickerModel {
        kind: kind(p.kind),
        mode: mode(p.mode),
        area: p.area,
        scale: now.scale,
        window: p.window.as_ref().map(|w| ShotWindow { rect: w.rect, name: w.name.clone(), radius: w.radius }),
        here: p.here,
        toolbar: p.toolbar,
        cursor: p.cursor,
        timer: p.timer,
        output_name: p.output_name.to_owned(),
        hint: p.hint.map(str::to_owned),
        text: p.text,
        record: p.record,
        sound: sound(p.sound),
        key: now.key.and_then(|(hit, since)| Some(KeyHeld { button: button(hit)?, since: moment(since) })),
        last_area: now.last_area,
    });
    let countdown = now.view.countdown.as_ref().zip(now.countdown).map(|(c, (total, started))| CountdownModel {
        total_ms: total.as_millis() as u64,
        started: moment(started),
        target: c.target,
        ago_ms: ago(started),
    });
    let flash = now.view.flash.zip(now.flash).map(|((rect, _), started)| FlashModel { rect, started: moment(started), ago_ms: ago(started) });
    Model::Shot(Box::new(ShotModel { size: now.size, zone: now.zone, picker, countdown, flash }))
}

/// The panel's glass button `hit`, if it is one.
fn button(hit: ShotHit) -> Option<ShotButton> {
    match hit {
        ShotHit::Close => Some(ShotButton::Close),
        ShotHit::Capture => Some(ShotButton::Capture),
        _ => None,
    }
}

fn kind(kind: ShotKind) -> wire::ShotKind {
    match kind {
        ShotKind::Quick => wire::ShotKind::Quick,
        ShotKind::Panel => wire::ShotKind::Panel,
        ShotKind::Share => wire::ShotKind::Share,
    }
}

fn mode(mode: ShotMode) -> wire::ShotMode {
    match mode {
        ShotMode::Screen => wire::ShotMode::Screen,
        ShotMode::Window => wire::ShotMode::Window,
        ShotMode::Area => wire::ShotMode::Area,
    }
}

fn sound(sound: RecSound) -> wire::RecSound {
    match sound {
        RecSound::Off => wire::RecSound::Off,
        RecSound::Mic => wire::RecSound::Mic,
        RecSound::System => wire::RecSound::System,
        RecSound::Both => wire::RecSound::Both,
    }
}

#[cfg(test)]
mod tests {
    // T42: for a client that draws the overlay itself, the server sends what
    // it shows and when its countdown and its flash started, not how far
    // they went: the client runs them on its own clock, and the model does
    // not change from frame to frame while they run.
    //
    // The model is read as the wire carries it (by its names, in CBOR), so
    // that a field the protocol names otherwise fails the tests.
    //
    // T42b: the moments are numbered by the tests' own clock (`clock`), not
    // by the process's [`serial`], whose start is the first moment any test
    // numbered; the model carries the button a key holds, the last area
    // taken, and, to a session that has not had it, how long ago the
    // countdown and the flash started. The fields T42b adds to the protocol
    // (`scene/local/shot.rs`): `PickerModel.key: Option<KeyHeld<ShotButton>>`
    // (`ShotButton`: `Close`, `Capture`), `PickerModel.last_area:
    // Option<RectF>`, `CountdownModel.ago_ms` and `FlashModel.ago_ms`
    // (`#[serde(default)]`), which the model's equality does not look at:
    // the same countdown gathered a frame later is no news.

    use super::super::{parts, Kept, LocalNow};
    use super::*;
    use nova_remote_protocol::blob::BlobId;
    use nova_remote_protocol::scene::local::Draws;
    use nova_remote_protocol::wire;
    use nova_shell_ui::shot::countdown_at;
    use nova_shell_ui::{PickerView, RecSound, ShotKind, ShotMode};
    use serde_json::{json, Value};

    const SIZE: (f32, f32) = (1280.0, 800.0);
    const ZONE: RectF = RectF { x: 0.0, y: 32.0, w: 1280.0, h: 768.0 };
    const AREA: RectF = RectF { x: 320.0, y: 200.0, w: 640.0, h: 400.0 };

    /// The tests' clock: a moment as nanoseconds since `t0`, from 1.
    fn clock(t0: Instant) -> impl Fn(Instant) -> u64 {
        move |at| at.saturating_duration_since(t0).as_nanos() as u64 + 1
    }

    fn ms(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    fn rect(r: RectF) -> Value {
        json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
    }

    fn picker(kind: ShotKind, area: Option<RectF>) -> PickerView<'static> {
        PickerView {
            kind,
            mode: ShotMode::Area,
            area,
            area_px: area.map_or((0, 0), |a| ((a.w * 2.0).round() as i32, (a.h * 2.0).round() as i32)),
            handles: kind == ShotKind::Panel,
            window: None,
            here: true,
            toolbar: kind == ShotKind::Panel,
            cursor: true,
            timer: 5,
            output_name: "HDMI-A-1",
            hint: Some("Выберите окно"),
            hot: None,
            pressed: Vec::new(),
            loupe: None,
            text: false,
            record: false,
            sound: RecSound::Off,
        }
    }

    /// The overlay at `at`: the panel, a 3 s countdown started at `counted`,
    /// a flash at `flashed`.
    fn now(at: Instant, counted: Option<Instant>, flashed: Option<Instant>) -> ShotNow<'static> {
        let total = Duration::from_secs(3);
        let view = ShotView {
            picker: Some(picker(ShotKind::Panel, Some(AREA))),
            countdown: counted.map(|c| countdown_at(total, at - c, Some((AREA, 0.0)))),
            flash: flashed.map(|f| (AREA, nova_shell_ui::shot::flash_alpha(nova_anim::clock::between(f, at)))),
            thumb: None,
        };
        ShotNow { view, size: SIZE, zone: ZONE, scale: 2.0, countdown: counted.map(|c| (total, c)), flash: flashed, key: None, last_area: None }
    }

    /// The model as the wire carries it.
    fn sent(model: &Model) -> Value {
        let value: Value = wire::decode(&wire::encode(model).unwrap()).unwrap();
        value.get("Shot").cloned().unwrap_or_else(|| panic!("the overlay's model is Model::Shot, not {value}"))
    }

    /// [`sent`] without how long ago things started: what stays while they run.
    fn kept(model: &Model) -> Value {
        let mut shot = sent(model);
        for what in ["countdown", "flash"] {
            if let Some(m) = shot.get_mut(what).and_then(Value::as_object_mut) {
                m.remove("ago_ms");
            }
        }
        shot
    }

    #[test]
    fn the_overlay_goes_as_what_it_shows() {
        let t0 = Instant::now();
        let at = ms(t0, 1500);
        let flashed = at - Duration::from_millis(160);
        let shot = sent(&model(&now(at, Some(t0), Some(flashed)), at, &clock(t0)));
        assert_eq!(shot["size"], json!([SIZE.0, SIZE.1]), "the screen's size: {shot}");
        assert_eq!(shot["zone"], rect(ZONE), "its free part");
        let p = &shot["picker"];
        let carried = [
            ("kind", json!("Panel")),
            ("mode", json!("Area")),
            ("area", rect(AREA)),
            ("scale", json!(2.0)),
            ("here", json!(true)),
            ("toolbar", json!(true)),
            ("cursor", json!(true)),
            ("timer", json!(5)),
            ("output_name", json!("HDMI-A-1")),
            ("hint", json!("Выберите окно")),
            ("text", json!(false)),
            ("record", json!(false)),
            ("sound", json!("Off")),
        ];
        for (field, value) in carried {
            assert_eq!(p[field], value, "the picker's {field}: {p}");
        }
        let c = &shot["countdown"];
        assert_eq!((&c["total_ms"], &c["target"]), (&json!(3000), &json!([rect(AREA), 0.0])), "the countdown's delay and what it takes: {c}");
        assert_eq!(c["started"], json!(clock(t0)(t0)), "the countdown's start, as the server numbers its moments: {c}");
        let f = &shot["flash"];
        assert_eq!(f["rect"], rect(AREA), "what the flash lights: {f}");
        assert_eq!(f["started"], json!(clock(t0)(flashed)), "the flash's start, as the server numbers its moments: {f}");
        assert_ne!(c["started"], f["started"], "two moments are two numbers");
    }

    #[test]
    fn the_overlay_goes_once_while_it_runs() {
        // A countdown and a flash running: the model the server gathers at
        // one frame is the one of the next, so it goes once and the client
        // moves them on its own clock.
        let t0 = Instant::now();
        let early = model(&now(ms(t0, 100), Some(t0), Some(t0)), ms(t0, 100), &clock(t0));
        let later = model(&now(ms(t0, 250), Some(t0), Some(t0)), ms(t0, 250), &clock(t0));
        assert_eq!(kept(&early), kept(&later), "the same countdown and flash, frames apart");
        assert_eq!(early, later, "the same model: nothing new to send");

        // Another countdown is news.
        let again = model(&now(ms(t0, 1600), Some(ms(t0, 1500)), None), ms(t0, 1600), &clock(t0));
        assert_ne!(sent(&again)["countdown"]["started"], sent(&early)["countdown"]["started"], "a new countdown starts on the client too");
        assert_ne!(again, early, "a new countdown is news");
    }

    #[test]
    fn the_overlay_goes_without_what_it_does_not_show() {
        let t0 = Instant::now();
        let view = ShotView { flash: Some((AREA, 0.6)), ..Default::default() };
        let shown = ShotNow { view, size: SIZE, zone: ZONE, scale: 1.0, countdown: None, flash: Some(t0), key: None, last_area: None };
        let shot = sent(&model(&shown, ms(t0, 16), &clock(t0)));
        assert_eq!((&shot["picker"], &shot["countdown"]), (&Value::Null, &Value::Null), "only the flash: {shot}");
        assert_eq!(shot["flash"]["rect"], rect(AREA));
    }

    #[test]
    fn the_overlay_goes_with_how_long_ago_its_countdown_and_its_flash_started() {
        // A client that comes in 6 s into a countdown (a reconnect) goes on
        // from there: the model says how long ago it started, in ms.
        let t0 = Instant::now();
        let at = ms(t0, 6000);
        let shot = sent(&model(&now(at, Some(t0), Some(ms(t0, 5840))), at, &clock(t0)));
        assert_eq!(shot["countdown"]["ago_ms"], json!(6000), "the countdown started 6 s ago: {shot}");
        assert_eq!(shot["flash"]["ago_ms"], json!(160), "the flash went off 160 ms ago: {shot}");
        // Gathered as it starts: no time went by.
        let shot = sent(&model(&now(t0, Some(t0), Some(t0)), t0, &clock(t0)));
        assert_eq!((&shot["countdown"]["ago_ms"], &shot["flash"]["ago_ms"]), (&json!(0), &json!(0)), "just started: {shot}");
    }

    /// The screen's local parts with the overlay of `shown` gathered at `at`.
    fn local(shown: &ShotNow<'_>, at: Instant, t0: Instant) -> LocalNow<'static> {
        let part = PartNow { span: 40..40, model: model(shown, at, &clock(t0)), pictures: Vec::new() };
        LocalNow { draws: Draws::ALL, parts: vec![part], ..LocalNow::default() }
    }

    /// The overlay's models among what goes to the client.
    fn shots(models: &[Model]) -> Vec<Value> {
        models.iter().filter(|m| matches!(m, Model::Shot(_))).map(sent).collect()
    }

    #[test]
    fn a_session_hears_how_long_ago_once_and_a_new_session_again() {
        // The first model a session gets says how far the countdown went;
        // a frame later the same countdown is not sent again, though more
        // time went by; a new session (a reconnect) hears it anew.
        let t0 = Instant::now();
        let blob = &mut |_: &nova_paint::Bitmap| BlobId::of(&[]);
        let mut kept_by_session = Kept::default();
        let first = parts(&local(&now(ms(t0, 6000), Some(t0), None), ms(t0, 6000), t0), &kept_by_session, blob);
        let told = shots(&first.models);
        assert_eq!(told.len(), 1, "the session gets the overlay");
        assert_eq!(told[0]["countdown"]["ago_ms"], json!(6000), "with how long ago its countdown started: {}", told[0]);
        first.keep(&mut kept_by_session);
        let next = parts(&local(&now(ms(t0, 6016), Some(t0), None), ms(t0, 6016), t0), &kept_by_session, blob);
        assert_eq!(shots(&next.models), Vec::<Value>::new(), "a frame later: nothing new to send");
        let again = parts(&local(&now(ms(t0, 7000), Some(t0), None), ms(t0, 7000), t0), &Kept::default(), blob);
        let told = shots(&again.models);
        assert_eq!(told.len(), 1, "a new session gets the overlay");
        assert_eq!(told[0]["countdown"]["ago_ms"], json!(7000), "with how far it went by now: {}", told[0]);
    }

    #[test]
    fn the_panels_button_held_by_a_key_goes_with_when_the_key_went_down() {
        // Enter holds «Снять», Esc the close button (screen/shot/press.rs
        // `press_key`): the client presses the same button from the middle.
        let t0 = Instant::now();
        let at = ms(t0, 900);
        for (hit, button) in [(ShotHit::Capture, "Capture"), (ShotHit::Close, "Close")] {
            let shown = ShotNow { key: Some((hit, ms(t0, 50))), ..now(at, None, None) };
            let shot = sent(&model(&shown, at, &clock(t0)));
            assert_eq!(shot["picker"]["key"], json!({ "button": button, "since": clock(t0)(ms(t0, 50)) }), "{button} held: {shot}");
        }
        let shot = sent(&model(&now(at, None, None), at, &clock(t0)));
        assert_eq!(shot["picker"]["key"], Value::Null, "no key holds a button: {shot}");
        // Only the glass buttons are held by a key.
        let shown = ShotNow { key: Some((ShotHit::Timer, ms(t0, 50))), ..now(at, None, None) };
        assert_eq!(sent(&model(&shown, at, &clock(t0)))["picker"]["key"], Value::Null, "the timer is no glass button");
        // Another press of the key is another moment.
        let one = ShotNow { key: Some((ShotHit::Capture, ms(t0, 50))), ..now(at, None, None) };
        let two = ShotNow { key: Some((ShotHit::Capture, ms(t0, 400))), ..now(at, None, None) };
        assert_ne!(model(&one, at, &clock(t0)), model(&two, at, &clock(t0)), "a second press is news");
    }

    #[test]
    fn the_last_area_taken_goes_with_the_picker() {
        // A sliver dragged out on the panel gives way to the last area taken
        // on this screen (screen/shot/pointer.rs `shot_release`): the client
        // that leads the selection needs it.
        let t0 = Instant::now();
        let last = RectF::new(500.0, 300.0, 200.0, 150.0);
        let shown = ShotNow { last_area: Some(last), ..now(t0, None, None) };
        assert_eq!(sent(&model(&shown, t0, &clock(t0)))["picker"]["last_area"], rect(last), "the last area taken here");
        assert_eq!(sent(&model(&now(t0, None, None), t0, &clock(t0)))["picker"]["last_area"], Value::Null, "none taken here");
    }
}
