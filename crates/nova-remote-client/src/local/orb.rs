// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dictation orb, drawn by the client (`Part::Orb`): the shell's own
//! orb (`nova_shell_live::orb::Orb`) moved on the Mac's clock with what the
//! server tells of it (the phase, its words, the level as the orb shows it
//! and when each came), laid out with the shell's own code
//! (`nova_shell_ui::build`'s orb and caption).

use super::dock::BitmapOf;
use super::parts::Drawn;
use nova_paint::{Measure, OrbPhase, Prim};
use nova_remote_protocol::scene::local::orb::{OrbModel, OrbMoment};
use nova_remote_protocol::scene::local::{Look, Model};
use nova_shell_live::orb::Orb;
use nova_shell_ui::ShellInput;
use std::time::Instant;

#[derive(Debug, Default)]
pub struct LocalOrb {
    /// The last model the server sent.
    model: Option<Box<OrbModel>>,
    orb: Orb,
    /// «Меньше движения» is off, as the look last said (told before the
    /// first step, [`Drawn::told_motion`]).
    motion: bool,
}

/// The Mac's moment of `moment`, told `now`.
fn at(moment: &OrbMoment, now: Instant) -> Instant {
    now.checked_sub(moment.ago()).unwrap_or(now)
}

impl Drawn for LocalOrb {
    fn model(&mut self, model: Model, now: Instant) {
        let Model::Orb(m) = model else { return };
        let old = self.model.as_deref();
        // The same moment told again (a new level, a reconnect) is no new phase.
        if old.is_none_or(|o| o.shown != m.shown) {
            if m.preview {
                self.orb.preview(m.phase, at(&m.shown, now));
            } else {
                self.orb.show(m.phase, &m.caption, at(&m.shown, now));
            }
        }
        let fresh = old.is_none_or(|o| o.shown != m.shown || o.heard != m.heard);
        if let Some(heard) = m.heard.filter(|_| fresh) {
            self.orb.heard(m.level, at(&heard, now));
        }
        self.model = Some(m);
    }

    fn told_motion(&mut self, motion: bool) {
        self.motion = motion;
    }

    /// The server hid its orb (a quiet cancel sends no `Hidden`): the next
    /// dictation shows from Hidden, from a zero envelope, as there. The
    /// server sends the model again when the slot comes back.
    fn gone(&mut self, _now: Instant) {
        self.orb = Orb::default();
        self.model = None;
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        self.motion = look.motion;
        let Some(model) = &self.model else { return Vec::new() };
        if self.orb.phase() == OrbPhase::Hidden {
            return Vec::new();
        }
        let z = model.zone;
        let input = ShellInput {
            blur: look.blur,
            voice_orb: self.orb.view(now, self.motion),
            voice_caption: self.orb.caption(),
            mac_keys: model.mac_keys,
            ..ShellInput::bare((z.w, z.h), z, &look.theme, look.mode, look.solid)
        };
        nova_shell_ui::build_orb(&input, m).prims
    }

    fn step(&mut self, now: Instant) -> bool {
        self.model.is_some() && self.orb.tick(now, self.motion)
    }
}

#[cfg(test)]
mod tests {
    // T54: the Mac draws the dictation orb with the shell's own layout
    // (`nova_shell_ui::build`'s orb and caption) and moves it on its own
    // clock with the shell's own orb (`nova_shell_live::orb::Orb`): the
    // server sends the phase, what it says, the microphone's level as the
    // orb shows it (at most 30 times a second) and when the phase and the
    // level came, not the orb's envelope. What the Mac draws at the start,
    // in the middle and at the end of a phase is what the server draws then.
    //
    // The model is read as the wire carries it (by its names), so that a
    // field the protocol names otherwise fails the tests. The fields T54
    // adds to the protocol (`Model::Orb(OrbModel)`): `zone: RectF`,
    // `mac_keys: bool` (the caption names the Mac's keys), `phase` (as
    // `nova_paint::OrbPhase` names it: `Hidden`, `Connecting`, `Recording`,
    // `Processing`, `Success`, `Error`, `Notice`), `caption: String` (an
    // error's or a notice's words), `preview: bool` (Settings' preview: it
    // keeps its level and does not hide), `level: f32` (the level as the
    // orb shows it, after the gain), `shown: {started: u64, ago_ms: u64}`
    // (when the phase was shown) and `heard: Option<{started, ago_ms}>`
    // (when that level came; `null` before any). A moment's equality leaves
    // out `ago_ms`: the same moment told again is no news. The model has no
    // `channels`, `time` or `opacity`: the Mac works them out itself.
    //
    // The server here is the shell's orb stepped at the same moments as
    // the Mac's, laid out with `nova_shell_ui::build`. The orb's `time` is
    // the compositor's age, which nothing draws (`nova-raster`'s orb
    // worker clears it): it is left out of the comparison.

    use super::*;
    use crate::local::parts::NOT_YET;
    use crate::local::testkit::Mono;
    use nova_anim::RectF;
    use nova_paint::OrbPhase;
    use nova_remote_protocol::scene::local::{Draws, Part};
    use nova_remote_protocol::wire;
    use nova_shell_live::orb::Orb;
    use nova_shell_ui::ShellInput;
    use nova_theme::Mode;
    use serde_json::{json, Value};
    use std::time::Duration;

    const SIZE: (f32, f32) = (1280.0, 800.0);
    const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

    fn ms(t: Instant, n: u64) -> Instant {
        t + Duration::from_millis(n)
    }

    fn look(motion: bool) -> Look {
        let theme = nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Dark, blur: true, solid: false, motion, recolor: None }
    }

    /// A moment the server numbers, `ago` ms before it sent the model.
    fn moment(started: u64, ago: u64) -> Value {
        json!({ "started": started, "ago_ms": ago })
    }

    /// The orb recording, nothing heard yet, shown at moment 1, as the
    /// server sends it, with the fields of `over` in place of these.
    fn sent(over: Value) -> Model {
        let mut orb = json!({
            "zone": { "x": ZONE.x, "y": ZONE.y, "w": ZONE.w, "h": ZONE.h },
            "mac_keys": false,
            "phase": "Recording",
            "caption": "",
            "preview": false,
            "level": 0.0,
            "shown": moment(1, 0),
            "heard": null,
        });
        for (k, v) in over.as_object().unwrap() {
            orb[k] = v.clone();
        }
        let sent = json!({ "Orb": orb });
        let model = wire::decode::<Model>(&wire::encode(&sent).unwrap());
        assert!(model.is_ok(), "this build has no Model::Orb as the wire is to carry it: {:?}; sent {sent}", model.err());
        model.unwrap()
    }

    /// `prims` with the orb's wall time left out (nothing draws it).
    fn drawn(mut prims: Vec<Prim>) -> Vec<Prim> {
        for p in &mut prims {
            if let Prim::Orb { view, .. } = p {
                view.time = 0.0;
            }
        }
        prims
    }

    /// What the server draws of `orb` at `now`: what its orb adds to the
    /// shell's scene, laid out as `render.rs` lays it out.
    fn server(orb: &Orb, now: Instant, motion: bool, mac_keys: bool) -> Vec<Prim> {
        let look = look(motion);
        let bare = || ShellInput { blur: look.blur, ..ShellInput::bare(SIZE, ZONE, &look.theme, look.mode, look.solid) };
        let with = ShellInput { voice_orb: orb.view(now, motion), voice_caption: orb.caption(), mac_keys, ..bare() };
        let with = nova_shell_ui::build(&with, &mut Mono).prims;
        let without = nova_shell_ui::build(&bare(), &mut Mono).prims;
        let head = with.iter().zip(&without).take_while(|(a, b)| a == b).count();
        let tail = with[head..].iter().rev().zip(without[head..].iter().rev()).take_while(|(a, b)| a == b).count();
        assert_eq!(head + tail, without.len(), "the orb only adds to the scene");
        drawn(with[head..with.len() - tail].to_vec())
    }

    fn mac(d: &mut LocalOrb, now: Instant, motion: bool) -> Vec<Prim> {
        drawn(d.prims(&look(motion), &mut Mono, &mut |_| None, now))
    }

    fn orb_of(prims: &[Prim]) -> Option<nova_paint::OrbView> {
        prims.iter().find_map(|p| match p {
            Prim::Orb { view, .. } => Some(*view),
            _ => None,
        })
    }

    fn texts(prims: &[Prim]) -> Vec<String> {
        prims.iter().filter_map(|p| match p { Prim::Text { text, .. } => Some(text.clone()), _ => None }).collect()
    }

    /// A level the microphone gives at frame `f`.
    fn raw(f: u64) -> f32 {
        (f as f32 * 0.37).sin().abs()
    }

    #[test]
    fn orb_is_drawn_here() {
        assert!(!NOT_YET.contains(&Part::Orb), "the Mac draws the orb: it is off NOT_YET");
        assert!(Draws::ALL.asks(Part::Orb), "and this client asks the server to leave it to it (Draws::ALL.orb)");
    }

    #[test]
    fn orb_recording_matches_server_at_start_middle_and_end() {
        // Frames 16 ms apart; the server's level every third (48 ms: under
        // 30 a second), told the Mac as the orb shows it.
        let t0 = Instant::now();
        let mut srv = Orb::default();
        srv.show(OrbPhase::Recording, "", t0);
        let mut d = LocalOrb::default();
        d.model(sent(json!({})), t0);
        let first = mac(&mut d, t0, true);
        assert!(orb_of(&first).is_some(), "the Mac draws the orb: {first:?}");
        assert_eq!(first, server(&srv, t0, true, false), "at the start, as the server");
        assert!(texts(&first).iter().any(|t| t.starts_with("Слушаю")), "with its caption: {:?}", texts(&first));
        for f in 1..=60u64 {
            let at = ms(t0, 16 * f);
            if f % 3 == 0 {
                srv.level(raw(f), at);
                d.model(sent(json!({ "level": srv.view(at, true).level, "heard": moment(100 + f, 0) })), at);
            }
            srv.tick(at, true);
            assert!(d.step(at), "the Mac's orb moves while it records, frame {f}");
            if f == 30 || f == 60 {
                let theirs = server(&srv, at, true, false);
                assert_ne!(orb_of(&theirs).map(|v| v.channels), orb_of(&first).map(|v| v.channels), "the server's orb moved by frame {f}");
                assert_eq!(mac(&mut d, at, true), theirs, "frame {f} ({} ms), as the server", 16 * f);
            }
        }
        // The next phase, from where the envelope is.
        let at = ms(t0, 16 * 61);
        srv.show(OrbPhase::Processing, "", at);
        d.model(sent(json!({ "phase": "Processing", "shown": moment(2, 0) })), at);
        srv.tick(at, true);
        d.step(at);
        assert_eq!(mac(&mut d, at, true), server(&srv, at, true, false), "recognising, as the server");
        for f in 62..=92u64 {
            let at = ms(t0, 16 * f);
            srv.tick(at, true);
            assert!(d.step(at), "it turns while it recognises");
        }
        let at = ms(t0, 16 * 92);
        assert_eq!(mac(&mut d, at, true), server(&srv, at, true, false), "half a second into recognising, as the server");
    }

    #[test]
    fn orb_success_fades_and_hides_as_the_server_does() {
        let t0 = Instant::now();
        let mut srv = Orb::default();
        srv.show(OrbPhase::Processing, "", t0);
        let mut d = LocalOrb::default();
        d.model(sent(json!({ "phase": "Processing" })), t0);
        mac(&mut d, t0, true);
        for f in 1..=10u64 {
            srv.tick(ms(t0, 16 * f), true);
            d.step(ms(t0, 16 * f));
        }
        let t1 = ms(t0, 160);
        srv.show(OrbPhase::Success, "", t1);
        d.model(sent(json!({ "phase": "Success", "shown": moment(2, 0) })), t1);
        let mut at_end = Vec::new();
        for f in 0..=45u64 {
            let at = ms(t1, 16 * f);
            srv.tick(at, true);
            d.step(at);
            if [0, 25, 41, 45].contains(&f) {
                let theirs = server(&srv, at, true, false);
                assert!(orb_of(&theirs).is_some(), "the server shows its success {} ms in", 16 * f);
                assert_eq!(mac(&mut d, at, true), theirs, "{} ms into the success, as the server", 16 * f);
                at_end = theirs;
            }
        }
        let fading = orb_of(&at_end).unwrap().opacity;
        assert!(fading < 0.5, "at 720 ms it is fading: {fading}");
        let after = ms(t1, 810);
        srv.tick(after, true);
        d.step(after);
        assert!(server(&srv, after, true, false).is_empty(), "the server's is gone after 800 ms");
        assert!(mac(&mut d, after, true).is_empty(), "and so is the Mac's");
        assert!(!d.step(ms(t1, 830)), "nothing moves once it is gone");
    }

    #[test]
    fn orb_error_says_its_words_as_the_server_does() {
        let t0 = Instant::now();
        let words = "Микрофон недоступен";
        let mut srv = Orb::default();
        srv.show(OrbPhase::Error, words, t0);
        let mut d = LocalOrb::default();
        d.model(sent(json!({ "phase": "Error", "caption": words })), t0);
        let first = mac(&mut d, t0, true);
        assert!(texts(&first).iter().any(|t| t == words), "the Mac says the error: {:?}", texts(&first));
        assert_eq!(first, server(&srv, t0, true, false), "at the start, as the server");
        // 4 s and 45 ms a letter: 4.855 s.
        for f in 1..=303u64 {
            let at = ms(t0, 16 * f);
            srv.tick(at, true);
            d.step(at);
            if f == 150 || f == 295 {
                assert_eq!(mac(&mut d, at, true), server(&srv, at, true, false), "{} ms into the error, as the server", 16 * f);
            }
        }
        let gone = ms(t0, 16 * 304);
        srv.tick(gone, true);
        d.step(gone);
        assert!(server(&srv, gone, true, false).is_empty() && mac(&mut d, gone, true).is_empty(), "both gone after 4.855 s");
    }

    #[test]
    fn orb_with_less_motion_matches_server() {
        let t0 = Instant::now();
        let mut srv = Orb::default();
        srv.show(OrbPhase::Processing, "", t0);
        let mut d = LocalOrb::default();
        d.model(sent(json!({ "phase": "Processing" })), t0);
        let first = mac(&mut d, t0, false);
        assert!(orb_of(&first).is_some(), "the Mac draws the orb");
        assert_eq!(first, server(&srv, t0, false, false), "at rest in its phase's pose, as the server");
        assert!(!d.step(ms(t0, 16)), "nothing moves with «Меньше движения»");
        srv.tick(ms(t0, 500), false);
        assert_eq!(mac(&mut d, ms(t0, 500), false), server(&srv, ms(t0, 500), false, false));
    }

    #[test]
    fn orb_caption_names_the_macs_keys_when_the_server_says_so() {
        let t0 = Instant::now();
        let mut srv = Orb::default();
        srv.show(OrbPhase::Recording, "", t0);
        let mut d = LocalOrb::default();
        d.model(sent(json!({ "mac_keys": true })), t0);
        let theirs = server(&srv, t0, true, true);
        assert_ne!(texts(&theirs), texts(&server(&srv, t0, true, false)), "the server's caption names other keys on a Mac");
        assert_eq!(mac(&mut d, t0, true), theirs, "as the server's");
    }

    #[test]
    fn orb_joined_midway_fades_on_the_servers_time() {
        // A session that comes in 300 ms into a success: it fades from
        // 500 ms and is gone at 800 ms, as on the server. Its envelope is
        // the Mac's own (the model does not carry it): only how see-through
        // it is and when it hides are the server's.
        let t0 = Instant::now();
        let mut srv = Orb::default();
        srv.show(OrbPhase::Success, "", t0 - Duration::from_millis(300));
        let mut d = LocalOrb::default();
        d.model(sent(json!({ "phase": "Success", "shown": moment(4, 300) })), t0);
        let first = mac(&mut d, t0, true);
        assert!(orb_of(&first).is_some(), "the Mac draws the orb");
        let at = ms(t0, 350);
        srv.tick(at, true);
        d.step(at);
        let (mine, theirs) = (orb_of(&mac(&mut d, at, true)), orb_of(&server(&srv, at, true, false)));
        assert!(mine.is_some(), "still there 650 ms into it");
        assert!((mine.unwrap().opacity - theirs.unwrap().opacity).abs() < 1e-3, "as see-through as the server's: {mine:?} vs {theirs:?}");
        let gone = ms(t0, 510);
        d.step(gone);
        assert!(mac(&mut d, gone, true).is_empty(), "gone 800 ms after it showed on the server");
    }

    #[test]
    fn orb_model_sent_again_keeps_the_macs_moment() {
        // The same `shown` 300 ms later is the same success (a new level, a
        // reconnect): it does not show again from the start.
        let t0 = Instant::now();
        let mut d = LocalOrb::default();
        d.model(sent(json!({ "phase": "Success", "shown": moment(5, 0) })), t0);
        assert!(orb_of(&mac(&mut d, t0, true)).is_some(), "the Mac draws the orb");
        d.model(sent(json!({ "phase": "Success", "shown": moment(5, 300) })), ms(t0, 300));
        d.step(ms(t0, 790));
        assert!(orb_of(&mac(&mut d, ms(t0, 790), true)).is_some(), "still there at 790 ms");
        d.step(ms(t0, 810));
        assert!(mac(&mut d, ms(t0, 810), true).is_empty(), "gone 800 ms after the first, not the second");
        // Another moment is another phase shown.
        d.model(sent(json!({ "phase": "Success", "shown": moment(6, 0) })), ms(t0, 900));
        d.step(ms(t0, 1_000));
        assert!(orb_of(&mac(&mut d, ms(t0, 1_000), true)).is_some(), "a new success shows");
    }

    #[test]
    fn orb_frames_only_while_it_moves() {
        let t0 = Instant::now();
        let mut none = LocalOrb::default();
        assert!(mac(&mut none, t0, true).is_empty() && !none.step(ms(t0, 16)), "no model: nothing drawn, nothing moves");
        let mut d = LocalOrb::default();
        d.model(sent(json!({ "phase": "Connecting" })), t0);
        mac(&mut d, t0, true);
        assert!(d.step(ms(t0, 16)), "a frame each vblank while it connects");
        assert!(d.step(ms(t0, 10_000)), "and on, for as long as it does");
        d.model(sent(json!({ "phase": "Hidden", "shown": moment(2, 0) })), ms(t0, 10_000));
        assert!(mac(&mut d, ms(t0, 10_016), true).is_empty(), "hidden: nothing drawn");
        assert!(!d.step(ms(t0, 10_032)), "and nothing moves");
    }

    // T54b: the Mac steps its parts before it draws them (nova-remote-app's
    // app.rs: `live.tick`, then `session_prims`), so the orb goes through
    // the screen's parts here (`Drawing`) in that order: the look, a frame
    // with the orb's model and its slot, then each vblank a step and then
    // the prims. How the orb learns «Меньше движения» before its first step
    // is left to the code; the tests only see what the Mac draws and
    // whether it asks for frames.

    use crate::local::Drawing;
    use nova_remote_protocol::scene::local::Slot;

    const SLOT: Slot = Slot { part: Part::Orb, at: 0 };

    /// What `parts` draw of the orb at `now`, its wall time left out.
    fn orb_drawn(parts: &mut Drawing, now: Instant) -> Vec<Prim> {
        let all = parts.prims(&mut Mono, &mut |_| None, now);
        drawn(all.into_iter().find(|(p, _)| *p == Part::Orb).map(|(_, prims)| prims).unwrap_or_default())
    }

    /// A Mac's vblank at `at`: the step, then what it draws of the orb.
    fn vblank(parts: &mut Drawing, at: Instant) -> (bool, Vec<Prim>) {
        let moving = parts.step(at);
        (moving, orb_drawn(parts, at))
    }

    /// Recognising from `t0` on fresh `parts` without «Меньше движения»:
    /// stepped before it is drawn, from moment 0 on, it turns and asks for
    /// frames while no new model comes, and draws what the server does.
    fn recognises_as_the_server(parts: &mut Drawing, t0: Instant, screen: &str) {
        let mut srv = Orb::default();
        srv.show(OrbPhase::Processing, "", t0);
        parts.look(look(true));
        parts.frame(vec![sent(json!({ "phase": "Processing" }))], &[SLOT], t0);
        srv.tick(t0, true);
        let (moving, first) = vblank(parts, t0);
        assert!(orb_of(&first).is_some(), "{screen}: the Mac draws the orb");
        assert_eq!(first, server(&srv, t0, true, false), "{screen}: at moment 0, as the server");
        assert!(moving, "{screen}: its first step already turns it and asks for the next frame");
        for f in 1..=30u64 {
            let at = ms(t0, 16 * f);
            srv.tick(at, true);
            let (moving, mine) = vblank(parts, at);
            assert!(moving, "{screen}: it turns while it recognises, frame {f}, with no new model");
            if f == 1 || f == 30 {
                let theirs = server(&srv, at, true, false);
                assert_eq!(mine, theirs, "{screen}: frame {f} ({} ms) of recognising, as the server", 16 * f);
            }
        }
        let late = server(&srv, ms(t0, 480), true, false);
        assert_ne!(orb_of(&late).map(|v| v.channels), orb_of(&first).map(|v| v.channels), "{screen}: the server's orb turned by 480 ms");
    }

    #[test]
    fn fresh_orb_moves_from_its_first_step_while_it_recognises() {
        // A new connection (`Drawing::clear` makes the parts anew).
        let mut parts = Drawing::default();
        recognises_as_the_server(&mut parts, Instant::now(), "after connecting");
    }

    #[test]
    fn orb_on_another_screen_moves_from_its_first_step_while_it_recognises() {
        // The client's second screen has an orb of its own, shown already
        // recognising.
        let first = Drawing::default();
        let mut second = first.other_screen();
        recognises_as_the_server(&mut second, Instant::now(), "on the second screen");
    }

    #[test]
    fn orb_turns_again_when_less_motion_goes_off_while_it_recognises() {
        // «Меньше движения» off in the middle of recognising: the next step
        // already turns it, with no new model of the orb.
        let t0 = Instant::now();
        let mut parts = Drawing::default();
        parts.look(look(false));
        parts.frame(vec![sent(json!({ "phase": "Processing" }))], &[SLOT], t0);
        let (moving, still) = vblank(&mut parts, t0);
        assert!(orb_of(&still).is_some() && !moving, "with «Меньше движения» it rests in its phase's pose");
        let at = ms(t0, 500);
        parts.look(look(true));
        let (moving, mine) = vblank(&mut parts, at);
        assert!(orb_of(&mine).is_some(), "the Mac draws the orb");
        assert!(moving, "with it off, the orb turns again from the next step and asks for frames");
        assert!(parts.step(ms(at, 16)), "and on");
    }

    #[test]
    fn orb_gone_from_the_frame_starts_the_next_dictation_from_zero() {
        // A quiet cancel (Esc while recording) hides the server's orb at
        // once: it sends no `Hidden`, the orb's slot just leaves the frame.
        // The next dictation shows from Hidden there, from a zero envelope;
        // the Mac's starts from it too, not puffed up in the last
        // recording's pose.
        let t0 = Instant::now();
        let mut srv = Orb::default();
        srv.show(OrbPhase::Recording, "", t0);
        let mut parts = Drawing::default();
        parts.look(look(true));
        parts.frame(vec![sent(json!({}))], &[SLOT], t0);
        // Drawn before its first step, so that this test sees only what
        // the slot leaving does (the first step's look is the tests above).
        assert!(orb_of(&orb_drawn(&mut parts, t0)).is_some(), "the Mac draws the recording");
        for f in 1..=40u64 {
            let at = ms(t0, 16 * f);
            if f % 3 == 0 {
                srv.level(raw(f) * 0.6 + 0.4, at);
                let level = srv.view(at, true).level;
                parts.frame(vec![sent(json!({ "level": level, "heard": moment(100 + f, 0) }))], &[SLOT], at);
            }
            srv.tick(at, true);
            assert!(parts.step(at), "it records, frame {f}");
        }
        let puffed = orb_of(&orb_drawn(&mut parts, ms(t0, 640))).expect("the Mac draws the recording");
        assert_eq!(Some(puffed.channels), orb_of(&server(&srv, ms(t0, 640), true, false)).map(|v| v.channels), "recording, as the server");

        // Esc: the server hides its orb; the frame has no slot for it.
        let cancel = ms(t0, 660);
        srv.show(OrbPhase::Hidden, "", cancel);
        parts.frame(Vec::new(), &[], cancel);
        assert!(!parts.shown().contains(&Part::Orb), "the orb's slot left the frame");
        assert!(orb_drawn(&mut parts, ms(cancel, 16)).is_empty(), "nothing of the orb is drawn");

        // The next dictation: a new model and the slot again.
        let t2 = ms(cancel, 2_000);
        srv.show(OrbPhase::Connecting, "", t2);
        parts.frame(vec![sent(json!({ "phase": "Connecting", "shown": moment(2, 0) }))], &[SLOT], t2);
        srv.tick(t2, true);
        let (_, mine) = vblank(&mut parts, t2);
        let theirs = server(&srv, t2, true, false);
        assert_ne!(orb_of(&theirs).map(|v| v.channels), Some(puffed.channels), "the server starts from zero, not from the last recording");
        assert_eq!(mine, theirs, "at moment 0 of the next dictation, as the server");
        for f in 1..=20u64 {
            let at = ms(t2, 16 * f);
            srv.tick(at, true);
            let (moving, mine) = vblank(&mut parts, at);
            assert!(moving, "it moves while it connects, frame {f}");
            if f == 1 || f == 20 {
                assert_eq!(mine, server(&srv, at, true, false), "frame {f} ({} ms) of connecting, as the server", 16 * f);
            }
        }
    }
}
