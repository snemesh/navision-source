// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The toast over the dock, drawn by the client: the server says a toast
//! came and what it says ([`ToastModel`]); this slides it in, keeps it its
//! while and lets it go on this side's clock with the compositor's own
//! state ([`nova_shell_live::Toast`]), and lays it out with the shell's own
//! code ([`nova_shell_ui::build_toast`]), as the server would.

use super::dock::BitmapOf;
use super::parts::Drawn;
use nova_paint::{Measure, Prim};
use nova_remote_protocol::scene::local::{toast::ToastModel, Look, Model};
use nova_shell_live::{Live, Toast};
use nova_shell_ui::{build_toast, ShellInput};
use std::time::Instant;

#[derive(Debug, Default)]
pub struct LocalToast {
    model: Option<ToastModel>,
    toast: Option<Toast>,
    /// The model came and its toast is not made yet: made with the look's motion.
    fresh: bool,
}

impl Drawn for LocalToast {
    fn model(&mut self, model: Model, _now: Instant) {
        let Model::Toast(model) = model else { return };
        self.fresh = self.model.as_ref().is_none_or(|m| m.serial != model.serial);
        self.model = Some(model);
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        let Some(model) = &self.model else { return Vec::new() };
        if std::mem::take(&mut self.fresh) {
            self.toast = Some(Toast::new(model.text.clone(), self.toast.take(), now, look.motion));
        }
        let Some((text, shown)) = self.toast.as_ref().and_then(|t| t.view(now)) else { return Vec::new() };
        let size = (model.zone.x + model.zone.w, model.zone.y + model.zone.h);
        let input = ShellInput { toast: Some((text, shown)), blur: look.blur, ..ShellInput::bare(size, model.zone, &look.theme, look.mode, look.solid) };
        build_toast(&input, m).prims
    }

    fn step(&mut self, now: Instant) -> bool {
        self.fresh || self.toast.as_mut().is_some_and(|t| t.step(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::parts::Drawing;
    use nova_anim::RectF;
    use crate::local::testkit::Mono;
    use nova_remote_protocol::scene::local::{Part, Slot};
    use nova_theme::{Mode, Theme};
    use std::time::Duration;

    fn look(motion: bool) -> Look {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Dark, blur: true, solid: false, motion, recolor: None }
    }

    fn model(serial: u64) -> Model {
        Model::Toast(ToastModel { serial, text: "Редактор: появится в следующих версиях".into(), zone: RectF::new(0.0, 32.0, 1280.0, 768.0) })
    }

    /// The server's toast: the whole shell built with it, its span cut out.
    fn servers(look: &Look, shown: f32) -> Vec<Prim> {
        let zone = RectF::new(0.0, 32.0, 1280.0, 768.0);
        let input = ShellInput {
            toast: Some(("Редактор: появится в следующих версиях", shown)),
            blur: look.blur,
            ..ShellInput::bare((1280.0, 800.0), zone, &look.theme, look.mode, look.solid)
        };
        let scene = nova_shell_ui::build(&input, &mut Mono);
        scene.prims[scene.parts.toast.clone().expect("the toast's span")].to_vec()
    }

    #[test]
    fn the_clients_toast_is_the_servers_as_it_slides_in_and_at_rest() {
        let (look, t0) = (look(true), Instant::now());
        let mut drawing = Drawing::default();
        drawing.look(look.clone());
        drawing.frame(vec![model(1)], &[Slot { part: Part::Toast, at: 0 }], t0);
        let first = drawing.prims(&mut Mono, &mut |_| None, t0);
        assert_eq!(first, [(Part::Toast, servers(&look, 0.0))], "it comes in from below, as the server's does");
        assert!(drawing.step(t0 + Duration::from_millis(16)), "it slides: frames are due");
        let mut t = t0;
        while drawing.step(t) {
            t += Duration::from_millis(16);
        }
        assert!(t < t0 + Duration::from_millis(800), "it rests long before it goes");
        assert_eq!(drawing.prims(&mut Mono, &mut |_| None, t), [(Part::Toast, servers(&look, 1.0))], "at rest: the server's at rest");
        drawing.frame(vec![], &[Slot { part: Part::Toast, at: 0 }], t);
        assert!(!drawing.step(t + Duration::from_millis(16)), "the same toast again: it does not slide in again");
        let gone = t0 + nova_shell_live::toast::SHOWN;
        assert_eq!(drawing.prims(&mut Mono, &mut |_| None, gone), [(Part::Toast, vec![])], "its while is over");
    }

    #[test]
    fn with_less_motion_it_is_simply_there() {
        let (look, t0) = (look(false), Instant::now());
        let mut drawing = Drawing::default();
        drawing.look(look.clone());
        drawing.frame(vec![model(1)], &[Slot { part: Part::Toast, at: 0 }], t0);
        assert_eq!(drawing.prims(&mut Mono, &mut |_| None, t0), [(Part::Toast, servers(&look, 1.0))]);
        assert!(!drawing.step(t0 + Duration::from_millis(16)), "nothing moves");
    }
}
