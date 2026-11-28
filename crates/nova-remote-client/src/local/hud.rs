// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The indicator of a key that changed the system, drawn by the client:
//! the server says what it says and when the last key came ([`HudModel`]);
//! this brings it in, runs its bar to each level, keeps it its while and
//! fades it on this side's clock with the compositor's own state
//! ([`nova_shell_live::Hud`]), and lays it out with the shell's own code
//! ([`nova_shell_ui::build_hud`]), as the server would.

use super::dock::BitmapOf;
use super::parts::Drawn;
use nova_paint::{Measure, Prim};
use nova_remote_protocol::scene::local::{hud::HudModel, Look, Model};
use nova_shell_live::{Hud, Live};
use nova_shell_ui::{build_hud, HudView, ShellInput};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

#[derive(Debug, Default)]
pub struct LocalHud {
    model: Option<HudModel>,
    /// What a key changed, as its name's hash.
    hud: Option<Hud<u64>>,
    /// The last key it showed.
    touched: Option<u64>,
    /// A model came and its indicator does not follow it yet: done with the look's motion.
    fresh: bool,
}

/// What a key changed, by its name.
fn kind(name: &str) -> u64 {
    let mut h = DefaultHasher::new();
    name.hash(&mut h);
    h.finish()
}

impl LocalHud {
    /// The indicator follows the model that came: a new one comes in, a
    /// new key keeps it (or brings a fading one back), a new level runs its bar.
    fn follow(&mut self, motion: bool, now: Instant) {
        let Some(model) = &self.model else { return };
        let kind = kind(&model.kind);
        match &mut self.hud {
            Some(hud) if !hud.gone() && hud.shown() > 0.0 => {
                if self.touched != Some(model.touched) {
                    hud.poke(kind, now);
                }
            }
            _ => self.hud = Some(Hud::new(kind, now, motion)),
        }
        self.touched = Some(model.touched);
        if let Some(hud) = &mut self.hud {
            hud.known(model.level, now);
        }
    }
}

impl Drawn for LocalHud {
    fn model(&mut self, model: Model, _now: Instant) {
        let Model::Hud(model) = model else { return };
        self.model = Some(model);
        self.fresh = true;
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        if std::mem::take(&mut self.fresh) {
            self.follow(look.motion, now);
        }
        let (Some(model), Some(hud)) = (&self.model, &mut self.hud) else { return Vec::new() };
        Hud::step(hud, now);
        let view = HudView {
            icon: model.icon,
            label: &model.label,
            detail: &model.detail,
            value: &model.value,
            level: model.level.map(|_| hud.bar()),
            faint: model.faint,
            shown: hud.shown(),
            top: Some(model.top),
        };
        let zone = model.zone;
        let size = (zone.x + zone.w, zone.y + zone.h);
        let input = ShellInput { hud: Some(view), blur: look.blur, ..ShellInput::bare(size, zone, &look.theme, look.mode, look.solid) };
        build_hud(&input, m).prims
    }

    fn corner(&self) -> Option<f32> {
        self.hud.as_ref().map(Hud::shown).filter(|shown| *shown > 0.0)
    }

    fn step(&mut self, now: Instant) -> bool {
        self.fresh || self.hud.as_mut().is_some_and(|h| Live::step(h, now))
    }

    fn next(&self, now: Instant) -> Option<Instant> {
        self.hud.as_ref().filter(|h| !h.gone()).and_then(|h| h.next(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::parts::Drawing;
    use crate::local::testkit::Mono;
    use nova_anim::RectF;
    use nova_paint::Icon;
    use nova_remote_protocol::scene::local::{Part, Slot};
    use nova_theme::{Mode, Theme};
    use std::time::Duration;

    const ZONE: RectF = RectF { x: 0.0, y: 32.0, w: 1280.0, h: 768.0 };

    fn look(motion: bool) -> Look {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Dark, blur: true, solid: false, motion, recolor: None }
    }

    fn model(touched: u64, level: f32) -> Model {
        Model::Hud(HudModel {
            kind: "Volume".into(),
            touched,
            icon: Icon::Volume,
            label: "HyperX QuadCast".into(),
            detail: String::new(),
            value: format!("{}", (level * 100.0).round()),
            level: Some(level),
            faint: false,
            top: false,
            zone: ZONE,
        })
    }

    /// The server's indicator: the whole shell built with it, its span cut out.
    fn servers(look: &Look, level: f32, bar: f32, shown: f32) -> Vec<Prim> {
        let value = format!("{}", (level * 100.0).round());
        let view = HudView { icon: Icon::Volume, label: "HyperX QuadCast", detail: "", value: &value, level: Some(bar), faint: false, shown, top: None };
        let input = ShellInput { hud: Some(view), blur: look.blur, ..ShellInput::bare((1280.0, 800.0), ZONE, &look.theme, look.mode, look.solid) };
        let scene = nova_shell_ui::build(&input, &mut Mono);
        scene.prims[scene.parts.hud.clone().expect("the indicator's span")].to_vec()
    }

    const SLOT: [Slot; 1] = [Slot { part: Part::Hud, at: 0 }];

    /// Frames every 16 ms up to `to`; when it came to rest, if it did.
    fn settle(drawing: &mut Drawing, mut t: Instant, to: Instant) -> Instant {
        while drawing.step(t) && t < to {
            drawing.prims(&mut Mono, &mut |_| None, t);
            t += Duration::from_millis(16);
        }
        t
    }

    /// As the app does: frames while it moves, and at rest a wake at the
    /// moment it said it moves again; when nothing more is due.
    fn live(drawing: &mut Drawing, mut t: Instant, to: Instant) -> Instant {
        loop {
            t = settle(drawing, t, to);
            match drawing.next(t) {
                Some(at) if at < to => t = at.max(t),
                _ => return t,
            }
        }
    }

    #[test]
    fn the_clients_indicator_is_the_servers_as_it_comes_in_and_at_rest() {
        let (look, t0) = (look(true), Instant::now());
        let mut drawing = Drawing::default();
        drawing.look(look.clone());
        drawing.frame(vec![model(1, 0.4)], &SLOT, t0);
        assert_eq!(drawing.prims(&mut Mono, &mut |_| None, t0), [(Part::Hud, vec![])], "it starts out of sight");
        assert!(drawing.step(t0 + Duration::from_millis(16)), "it comes in: frames are due");
        let t = settle(&mut drawing, t0, t0 + Duration::from_secs(1));
        assert!(t < t0 + Duration::from_millis(1000), "in long before it fades");
        assert_eq!(drawing.prims(&mut Mono, &mut |_| None, t), [(Part::Hud, servers(&look, 0.4, 0.4, 1.0))], "at rest: the server's at rest");
    }

    #[test]
    fn a_new_level_runs_its_bar_and_a_new_key_keeps_it() {
        let (look, t0) = (look(true), Instant::now());
        let mut drawing = Drawing::default();
        drawing.look(look.clone());
        drawing.frame(vec![model(1, 0.4)], &SLOT, t0);
        let t1 = settle(&mut drawing, t0, t0 + Duration::from_secs(1));
        drawing.frame(vec![model(2, 0.5)], &SLOT, t1);
        drawing.prims(&mut Mono, &mut |_| None, t1);
        assert!(drawing.step(t1 + Duration::from_millis(16)), "the bar runs");
        let t2 = settle(&mut drawing, t1, t1 + Duration::from_secs(1));
        assert_eq!(drawing.prims(&mut Mono, &mut |_| None, t2), [(Part::Hud, servers(&look, 0.5, 0.5, 1.0))], "it ran to the new level");
        let stay = nova_shell_live::hud::STAY;
        assert!(t2 < t1 + stay, "the second key keeps it in");
        assert_eq!(drawing.next(t2), Some(t1 + stay), "at rest through its stay: one wake, when it starts to fade");
        let late = t1 + stay + Duration::from_secs(2);
        let gone = live(&mut drawing, t2, late);
        assert!(gone < late, "it fades on this side's clock and rests");
        assert_eq!(drawing.next(gone), None, "faded: nothing more to wake for");
        assert_eq!(drawing.prims(&mut Mono, &mut |_| None, gone), [(Part::Hud, vec![])], "faded out");
    }

    #[test]
    fn with_less_motion_it_is_simply_there() {
        let (look, t0) = (look(false), Instant::now());
        let mut drawing = Drawing::default();
        drawing.look(look.clone());
        drawing.frame(vec![model(1, 0.4)], &SLOT, t0);
        assert_eq!(drawing.prims(&mut Mono, &mut |_| None, t0), [(Part::Hud, servers(&look, 0.4, 0.4, 1.0))]);
        assert!(!drawing.step(t0 + Duration::from_millis(16)), "nothing moves");
    }
}
