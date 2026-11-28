// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dictation orb (`Part::Orb`), for a client that draws it itself: its
//! phase, what it says, whether it is Settings' preview and the
//! microphone's level as the orb shows it (told at most 30 times a second,
//! [`nova_shell_live::orb::Orb::told`]), with when the phase was shown and
//! the level came. Not the envelope: the client moves the shell's orb on
//! its own clock, so the model does not change while the orb turns.

use super::port::Shell;
use super::{serial, PartNow};
use nova_core::OutputId;
use nova_remote_protocol::scene::local::orb::{OrbModel, OrbMoment};
use nova_remote_protocol::scene::local::Model;
use nova_shell_ui::Scene;
use std::time::Instant;

/// The orb of `output`'s `scene`, while it shows there.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    scene.parts.orb.as_ref()?;
    Some(part(&shell.orb(output), scene, Instant::now(), &serial))
}

/// What the compositor has of a screen's orb: the shell's orb as it moves
/// it (`nova_shell_live::orb::Orb`), the zone the shell is laid out in (in
/// the screen's points), and whether the caption names a Mac's keys.
pub(in crate::backend::remote) struct OrbNow<'a> {
    pub orb: &'a nova_shell_live::orb::Orb,
    pub zone: nova_anim::RectF,
    pub mac_keys: bool,
}

/// The wire's orb of `now`, gathered at `at`, its moments as `moment`
/// numbers them.
pub(super) fn model(now: &OrbNow<'_>, at: Instant, moment: &dyn Fn(Instant) -> u64) -> Model {
    let told = |then: Instant| OrbMoment { started: moment(then), ago_ms: at.saturating_duration_since(then).as_millis() as u64 };
    let orb = now.orb;
    let level = orb.told();
    Model::Orb(Box::new(OrbModel {
        zone: now.zone,
        mac_keys: now.mac_keys,
        phase: orb.phase(),
        caption: orb.caption().to_owned(),
        preview: orb.is_preview(),
        level: level.map_or(0.0, |(level, _)| level),
        shown: told(orb.shown().unwrap_or(at)),
        heard: level.map(|(_, then)| told(then)),
    }))
}

/// The orb of `scene` as the part the client draws: its orb and caption.
pub(super) fn part(now: &OrbNow<'_>, scene: &Scene, at: Instant, moment: &dyn Fn(Instant) -> u64) -> PartNow {
    PartNow { span: scene.parts.orb.clone().unwrap_or(0..0), model: model(now, at, moment), pictures: Vec::new() }
}

#[cfg(test)]
mod tests {
    // T54: for a client that draws the dictation orb itself, the server
    // sends its phase, what it says and the microphone's level as the orb
    // shows it, at most 30 times a second, with when the phase was shown
    // and when the level came (a moment it numbers, `started`, and how long
    // before `at`, `ago_ms`), not the orb's envelope: the Mac moves it on
    // its own clock with the shell's orb (`nova_shell_live::orb::Orb`), and
    // the model does not change while the orb turns. The orb's prims leave
    // the frame for that client; an older client gets them as before.
    //
    // The model is read as the wire carries it (by its names), so that a
    // field the protocol names otherwise fails the tests. The fields T54
    // adds to the protocol (`Model::Orb(OrbModel)`): `zone: RectF`,
    // `mac_keys: bool`, `phase` (as `nova_paint::OrbPhase` names it),
    // `caption: String`, `preview: bool`, `level: f32` (as the orb shows
    // it, after the gain), `shown: {started: u64, ago_ms: u64}` (when the
    // phase was shown) and `heard: Option<{started, ago_ms}>` (when that
    // level came; `null` before any); a moment's equality leaves out
    // `ago_ms`. No `channels`, `time` or `opacity`: the Mac's own.

    use super::super::{parts, Kept, LocalNow};
    use super::*;
    use nova_anim::RectF;
    use nova_paint::{Measure, OrbPhase, Prim, TextStyle};
    use nova_remote_protocol::blob::BlobId;
    use nova_remote_protocol::scene::local::{Draws, Model, Part};
    use nova_shell_live::orb::Orb;
    use nova_shell_ui::{PasswordFor, PasswordView, ShellInput};
    use nova_theme::{Mode, Theme};
    use serde_json::{json, Value};
    use std::time::{Duration, Instant};

    const SIZE: (f32, f32) = (1280.0, 800.0);
    const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

    /// Text as wide as its letters.
    struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.5
        }
    }

    fn theme() -> Theme {
        Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap()
    }

    /// The tests' clock: a moment as nanoseconds since `t0`, from 1.
    fn clock(t0: Instant) -> impl Fn(Instant) -> u64 {
        move |at| at.saturating_duration_since(t0).as_nanos() as u64 + 1
    }

    fn ms(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    fn now(orb: &Orb) -> OrbNow<'_> {
        OrbNow { orb, zone: ZONE, mac_keys: false }
    }

    /// The model's orb as the wire carries it.
    fn sent(model: &Model) -> Value {
        let value: Value = serde_json::to_value(model).unwrap();
        let orb = value.get("Orb").cloned();
        assert!(orb.is_some(), "the model is the orb's (Model::Orb): {value}");
        orb.unwrap()
    }

    /// The orb's models among what one frame sends.
    fn orbs(models: &[Model]) -> Vec<Value> {
        models.iter().filter(|m| m.part() == Part::Orb).map(sent).collect()
    }

    /// One frame of `orb` at `at` for a client that draws it: the orb's
    /// models it sends, keeping what went.
    fn frame(orb: &Orb, at: Instant, t0: Instant, kept: &mut Kept) -> Vec<Value> {
        let part = PartNow { span: 0..0, model: model(&now(orb), at, &clock(t0)), pictures: Vec::new() };
        let asked = LocalNow { draws: Draws { orb: true, ..Draws::default() }, parts: vec![part], ..LocalNow::default() };
        let out = parts(&asked, kept, &mut |_| BlobId::of(&[]));
        out.keep(kept);
        orbs(&out.models)
    }

    /// A level the microphone gives at its `i`-th update.
    fn raw(i: u64) -> f32 {
        0.3 + 0.6 * (i as f32 * 0.37).sin().abs()
    }

    #[test]
    fn orb_model_carries_phase_caption_and_level() {
        let t0 = Instant::now();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Recording, "", t0);
        orb.level(0.5, ms(t0, 50));
        orb.tick(ms(t0, 150), true);
        let at = ms(t0, 150);
        let o = sent(&model(&now(&orb), at, &clock(t0)));
        assert_eq!(o["zone"], json!({ "x": 0.0, "y": 0.0, "w": 1280.0, "h": 800.0 }), "{o}");
        assert_eq!((&o["phase"], &o["caption"], &o["mac_keys"], &o["preview"]), (&json!("Recording"), &json!(""), &json!(false), &json!(false)), "{o}");
        let level = orb.view(at, true).level;
        assert!(level > 0.0, "the orb hears it");
        assert!(o["level"].as_f64().is_some_and(|l| (l - f64::from(level)).abs() < 1e-6), "the level as the orb shows it ({level}): {o}");
        assert_eq!(o["shown"], json!({ "started": clock(t0)(t0), "ago_ms": 150 }), "recording since 150 ms before it was gathered");
        assert_eq!(o["heard"], json!({ "started": clock(t0)(ms(t0, 50)), "ago_ms": 100 }), "the level came 100 ms before it was gathered");
        for drawn in ["channels", "time", "opacity"] {
            assert!(o.get(drawn).is_none(), "the Mac works {drawn} out on its own clock, the model has none: {o}");
        }
        let mut error = Orb::default();
        error.show(OrbPhase::Error, "Микрофон недоступен", t0);
        let e = sent(&model(&OrbNow { orb: &error, zone: ZONE, mac_keys: true }, ms(t0, 10), &clock(t0)));
        assert_eq!((&e["phase"], &e["caption"], &e["mac_keys"], &e["heard"]), (&json!("Error"), &json!("Микрофон недоступен"), &json!(true), &Value::Null), "{e}");
        let mut preview = Orb::default();
        preview.preview(OrbPhase::Recording, t0);
        let p = sent(&model(&now(&preview), ms(t0, 10), &clock(t0)));
        assert_eq!((&p["phase"], &p["preview"]), (&json!("Recording"), &json!(true)), "Settings' preview: {p}");
    }

    #[test]
    fn levels_at_most_30_per_second() {
        // The microphone gives a level every 10 ms; the server draws a frame
        // every 16 ms for a second. The Mac gets the level at most 30 times
        // in it, and gets it: not once and then no more.
        let t0 = Instant::now();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Recording, "", t0);
        let mut kept = Kept::default();
        assert_eq!(frame(&orb, t0, t0, &mut kept).len(), 1, "the orb's first model goes");
        let (mut sent, mut last, mut heard) = (0, None, 0u64);
        for f in 1..=62u64 {
            let at = ms(t0, 16 * f);
            while (heard + 1) * 10 <= 16 * f {
                heard += 1;
                orb.level(raw(heard), ms(t0, heard * 10));
            }
            orb.tick(at, true);
            let went = frame(&orb, at, t0, &mut kept);
            assert!(went.len() <= 1, "one model of the orb a frame: {went:?}");
            sent += went.len();
            if let Some(o) = went.last() {
                last = o["level"].as_f64();
            }
        }
        assert!(sent <= 30, "{sent} levels in a second: more than 30");
        assert!(sent >= 10, "only {sent} levels in a second: the Mac's orb does not follow the voice");
        assert!(last.is_some_and(|l| l > 0.0), "the last level that went is a voice's: {last:?}");
    }

    #[test]
    fn orb_model_same_while_it_turns() {
        // The server's orb turns from frame to frame; what it sends does not.
        let t0 = Instant::now();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Processing, "", t0);
        let mut kept = Kept::default();
        assert_eq!(frame(&orb, t0, t0, &mut kept).len(), 1, "the first goes");
        for f in 1..=62u64 {
            orb.tick(ms(t0, 16 * f), true);
            assert!(frame(&orb, ms(t0, 16 * f), t0, &mut kept).is_empty(), "frame {f} of recognising is no news");
        }
        orb.show(OrbPhase::Success, "", ms(t0, 1_000));
        assert_eq!(frame(&orb, ms(t0, 1_000), t0, &mut kept).len(), 1, "a new phase goes");
        for f in 1..=40u64 {
            orb.tick(ms(t0, 1_000 + 16 * f), true);
            assert!(frame(&orb, ms(t0, 1_000 + 16 * f), t0, &mut kept).is_empty(), "frame {f} of the success fading is no news");
        }
    }

    #[test]
    fn orb_phase_change_goes_at_once() {
        // A level went 5 ms ago; the dictation ends: the phase does not wait
        // for the levels' next turn.
        let t0 = Instant::now();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Recording, "", t0);
        let mut kept = Kept::default();
        frame(&orb, t0, t0, &mut kept);
        orb.level(0.7, ms(t0, 100));
        orb.tick(ms(t0, 100), true);
        let level = frame(&orb, ms(t0, 100), t0, &mut kept);
        assert_eq!(level.len(), 1, "the first level in 100 ms goes");
        orb.show(OrbPhase::Processing, "", ms(t0, 105));
        orb.tick(ms(t0, 105), true);
        let went = frame(&orb, ms(t0, 105), t0, &mut kept);
        assert_eq!(went.len(), 1, "the new phase goes 5 ms after a level");
        assert_eq!(went[0]["phase"], json!("Processing"), "{went:?}");
    }

    #[test]
    fn orb_client_that_draws_it_gets_no_orb_in_its_frame() {
        let t0 = Instant::now();
        let t = theme();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Recording, "", t0);
        orb.level(0.6, ms(t0, 40));
        orb.tick(ms(t0, 48), true);
        let at = ms(t0, 48);
        // A Wi‑Fi password window under it: the server's frame keeps it.
        let caption = orb.caption();
        let input = |shown: bool| ShellInput {
            password: Some(PasswordView { kind: PasswordFor::Network { ssid: "Дом", wrong: false }, typed: 3 }),
            voice_orb: if shown { orb.view(at, true) } else { Default::default() },
            voice_caption: if shown { caption } else { "" },
            ..ShellInput::bare(SIZE, ZONE, &t, Mode::Dark, false)
        };
        let scene = nova_shell_ui::build(&input(true), &mut Mono);
        let bare = nova_shell_ui::build(&input(false), &mut Mono);
        assert!(scene.prims.iter().any(|p| matches!(p, Prim::Orb { .. })), "the server lays the orb out");
        let gathered = part(&now(&orb), &scene, at, &clock(t0));
        assert_eq!(gathered.model.part(), Part::Orb, "the orb's part");
        let asked = LocalNow { draws: Draws { orb: true, password: true, ..Draws::default() }, parts: vec![gathered.clone()], ..LocalNow::default() };
        let out = parts(&asked, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert_eq!(out.slots.iter().filter(|s| s.part == Part::Orb).count(), 1, "the client's orb goes where the server's was: {:?}", out.slots);
        assert_eq!(orbs(&out.models).len(), 1, "with its model");
        let left: Vec<&Prim> = scene.prims.iter().enumerate().filter(|(i, _)| !out.skips(*i)).map(|(_, p)| p).collect();
        assert!(!left.iter().any(|p| matches!(p, Prim::Orb { .. })), "no orb in the frame");
        assert_eq!(left, bare.prims.iter().collect::<Vec<_>>(), "the frame is the scene with no orb and no caption: what is under it stays");
        // A client that did not ask sees the server's orb, as before.
        let old = LocalNow { draws: Draws::default(), parts: vec![gathered], ..LocalNow::default() };
        let out = parts(&old, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert!(out.slots.is_empty() && out.skips.is_empty() && out.models.is_empty(), "an older client: the server's orb");
    }
}
