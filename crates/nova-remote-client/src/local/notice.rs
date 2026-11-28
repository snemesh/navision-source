// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's banner at the top right, drawn by the client: the server
//! says what it says and when it came ([`NoticeModel`]); this slides it in
//! on this side's clock with the compositor's own state
//! ([`nova_shell_live::notice::Slide`]) under this side's indicator of a key
//! ([`Drawn::under`]), and lays it out with the shell's own code
//! ([`nova_shell_ui::build_notice`]), as the server would. A click on it
//! goes to the server, whose banner rests in place.

use super::dock::BitmapOf;
use super::parts::Drawn;
use nova_paint::{Measure, Prim};
use nova_remote_protocol::scene::local::notice::{NoticeHead as Head, NoticeModel};
use nova_remote_protocol::scene::local::{Look, Model};
use nova_shell_live::{notice::Slide, Live};
use nova_shell_ui::{build_notice, NoticeHead, NoticeView, ShellInput};
use std::time::Instant;

#[derive(Debug, Default)]
pub struct LocalNotice {
    model: Option<NoticeModel>,
    slide: Option<Slide>,
    /// The model came with a banner that is not sliding yet: made with the look's motion.
    fresh: bool,
    /// How far in the indicator of a key above it shows, if one does.
    hud: Option<f32>,
}

impl Drawn for LocalNotice {
    fn model(&mut self, model: Model, _now: Instant) {
        let Model::Notice(model) = model else { return };
        self.fresh |= self.model.as_ref().is_none_or(|m| m.came != model.came);
        self.model = Some(model);
    }

    fn under(&mut self, hud: Option<f32>) {
        self.hud = hud;
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        let Some(model) = &self.model else { return Vec::new() };
        if std::mem::take(&mut self.fresh) {
            self.slide = Some(Slide::new(now, look.motion));
        }
        let Some(slide) = &mut self.slide else { return Vec::new() };
        slide.step(now);
        let head = match model.head {
            Head::Finished => NoticeHead::Finished,
            Head::Failed => NoticeHead::Failed,
            Head::Approval => NoticeHead::Approval,
        };
        let view = NoticeView { head, title: &model.title, task: model.task, text: &model.text, more: model.more, shown: slide.shown(), top: Some(model.top) };
        let zone = model.zone;
        let size = (zone.x + zone.w, zone.y + zone.h);
        let input = ShellInput { notice: Some(view), blur: look.blur, ..ShellInput::bare(size, zone, &look.theme, look.mode, look.solid) };
        build_notice(&input, self.hud, m).prims
    }

    fn step(&mut self, now: Instant) -> bool {
        self.fresh || self.slide.as_mut().is_some_and(|s| s.step(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::parts::Drawing;
    use crate::local::testkit::Mono;
    use nova_anim::RectF;
    use nova_paint::Icon;
    use nova_remote_protocol::scene::local::{hud::HudModel, Part, Slot};
    use nova_shell_ui::HudView;
    use nova_theme::{Mode, Theme};
    use std::time::Duration;

    const ZONE: RectF = RectF { x: 0.0, y: 32.0, w: 1280.0, h: 768.0 };
    const TEXT: &str = "$ sudo apt install ripgrep";

    fn look(motion: bool) -> Look {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Dark, blur: true, solid: false, motion, recolor: None }
    }

    fn model(came: u64, more: usize) -> Model {
        Model::Notice(NoticeModel { came, head: Head::Approval, title: "тесты NovaOS".into(), task: true, text: TEXT.into(), more, top: false, zone: ZONE })
    }

    fn hud_model() -> Model {
        Model::Hud(HudModel {
            kind: "Volume".into(),
            touched: 1,
            icon: Icon::Volume,
            label: "HyperX QuadCast".into(),
            detail: String::new(),
            value: "50".into(),
            level: Some(0.5),
            faint: false,
            top: false,
            zone: ZONE,
        })
    }

    /// The server's banner: the whole shell built with it (and the
    /// indicator `hud` far in, if any), its span cut out.
    fn servers(look: &Look, shown: f32, more: usize, hud: Option<f32>) -> Vec<Prim> {
        let view = NoticeView { head: NoticeHead::Approval, title: "тесты NovaOS", task: true, text: TEXT, more, shown, top: None };
        let hud = hud.map(|shown| HudView { icon: Icon::Volume, label: "HyperX QuadCast", detail: "", value: "50", level: Some(0.5), faint: false, shown, top: None });
        let input = ShellInput { notice: Some(view), hud, blur: look.blur, ..ShellInput::bare((1280.0, 800.0), ZONE, &look.theme, look.mode, look.solid) };
        let scene = nova_shell_ui::build(&input, &mut Mono);
        scene.prims[scene.parts.notice.clone().expect("the banner's span")].to_vec()
    }

    fn notice(drawing: &mut Drawing, t: Instant) -> Vec<Prim> {
        drawing.prims(&mut Mono, &mut |_| None, t).into_iter().find(|(p, _)| *p == Part::Notice).map(|(_, prims)| prims).unwrap_or_default()
    }

    /// Frames every 16 ms while anything moves, up to `to`; when it came to rest.
    fn settle(drawing: &mut Drawing, mut t: Instant, to: Instant) -> Instant {
        while drawing.step(t) && t < to {
            drawing.prims(&mut Mono, &mut |_| None, t);
            t += Duration::from_millis(16);
        }
        t
    }

    const SLOT: [Slot; 1] = [Slot { part: Part::Notice, at: 0 }];

    #[test]
    fn the_clients_banner_is_the_servers_as_it_slides_in_and_at_rest() {
        let (look, t0) = (look(true), Instant::now());
        let mut drawing = Drawing::default();
        drawing.look(look.clone());
        drawing.frame(vec![model(1, 0)], &SLOT, t0);
        assert_eq!(notice(&mut drawing, t0), [], "it starts out of sight");
        assert!(drawing.step(t0 + Duration::from_millis(16)), "it slides in: frames are due");
        let half = notice(&mut drawing, t0 + Duration::from_millis(64));
        assert!(!half.is_empty() && half != servers(&look, 1.0, 0, None), "on its way in");
        let t = settle(&mut drawing, t0 + Duration::from_millis(64), t0 + Duration::from_secs(2));
        assert!(t < t0 + Duration::from_secs(1), "it comes to rest");
        assert_eq!(notice(&mut drawing, t), servers(&look, 1.0, 0, None), "at rest: the server's at rest");
        drawing.frame(vec![model(1, 2)], &SLOT, t);
        assert!(!drawing.step(t + Duration::from_millis(16)), "news joining it does not slide it in again");
        assert_eq!(notice(&mut drawing, t), servers(&look, 1.0, 2, None), "a line more");
        drawing.frame(vec![model(9, 0)], &SLOT, t);
        assert!(drawing.step(t + Duration::from_millis(16)), "a banner that came again slides in again");
    }

    #[test]
    fn it_stands_under_this_sides_indicator_of_a_key() {
        let (look, t0) = (look(false), Instant::now());
        let mut drawing = Drawing::default();
        drawing.look(look.clone());
        let both = [Slot { part: Part::Hud, at: 0 }, Slot { part: Part::Notice, at: 0 }];
        drawing.frame(vec![hud_model(), model(1, 0)], &both, t0);
        assert_eq!(notice(&mut drawing, t0), servers(&look, 1.0, 0, Some(1.0)), "under the indicator, as on the server");
        drawing.frame(vec![], &SLOT, t0);
        assert_eq!(notice(&mut drawing, t0), servers(&look, 1.0, 0, None), "the indicator gone: it stands at the top again");
    }

    #[test]
    fn with_less_motion_it_is_simply_there() {
        let (look, t0) = (look(false), Instant::now());
        let mut drawing = Drawing::default();
        drawing.look(look.clone());
        drawing.frame(vec![model(1, 0)], &SLOT, t0);
        assert_eq!(notice(&mut drawing, t0), servers(&look, 1.0, 0, None));
        assert!(!drawing.step(t0 + Duration::from_millis(16)), "nothing moves");
    }
}
