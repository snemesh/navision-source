// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::local::testkit::Mono;
use nova_remote_protocol::scene::local::control::FocusMode;
use nova_shell_ui::control_rect;
use nova_theme::{Mode, Theme};
use std::time::Duration;

fn theme() -> Theme {
    Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
}

const SCREEN: (f32, f32) = (1280.0, 800.0);
const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };
const PILL: RectF = RectF { x: 1030.0, y: 8.0, w: 240.0, h: 34.0 };

fn look() -> Look {
    Look { theme: theme(), mode: Mode::Dark, blur: true, solid: false, motion: true, recolor: None }
}

fn system() -> SystemState {
    use nova_system::{Brightness, Network, Sound, Wifi};
    let net = Network { ssid: "Nova Studio".into(), signal: 80, connected: true, ..Default::default() };
    SystemState {
        wifi: Part::Ready(Wifi { on: true, network: Some("Nova Studio".into()), networks: vec![net], ..Default::default() }),
        sound: Part::Ready(Sound { volume: 40, output: "Динамики".into(), ..Default::default() }),
        brightness: Part::Ready(Brightness { percent: 70, displays: vec!["Экран".into()] }),
        ..SystemState::default()
    }
}

/// What a server with that system sends.
fn model() -> ControlModel {
    let panel = control_rect(ZONE, &theme().shell);
    let (focus, night) = (Some(FocusMode::Work), true);
    ControlModel { open: true, zone: ZONE, screen: SCREEN, panel, pill: PILL, motion: true, system: system(), focus, night, ..ControlModel::default() }
}

/// What the server's own shell draws for `model`, its control centre at
/// `live`'s pose, the pointer lighting `hover` up.
fn server(model: &ControlModel, live: &ControlLive, hover: Option<&Hit>) -> Vec<Prim> {
    let t = theme();
    let mut v = view(model, &model.system, None);
    v.pose = Some(live.motion().pose());
    let input = ShellInput { control: Some(v), blur: true, hover, ..ShellInput::bare(SCREEN, ZONE, &t, Mode::Dark, false) };
    let scene = nova_shell_ui::build(&input, &mut Mono);
    scene.prims[scene.parts.control.clone()].to_vec()
}

fn step(t: Instant, ms: u64) -> Instant {
    t + Duration::from_millis(ms)
}

/// The client ticked as a 60 Hz screen does over `ms`.
fn run(client: &mut LocalControl, t0: Instant, ms: std::ops::Range<u64>) {
    for ms in ms.step_by(16) {
        client.step(step(t0, ms));
    }
}

/// The server's control centre open and at rest.
fn at_rest(l: &Look) -> ControlLive {
    let t0 = Instant::now();
    let mut rest = ControlLive::opening(PILL, control_rect(ZONE, &l.theme.shell), true);
    for ms in (0..2000).step_by(16) {
        rest.tick(step(t0, ms), (None, None));
    }
    rest
}

#[test]
fn it_opens_as_the_servers_does_prim_for_prim() {
    let (l, t0) = (look(), Instant::now());
    let mut client = LocalControl::default();
    client.model(Model::Control(Box::new(model())), t0);
    let mut server_live = ControlLive::opening(PILL, control_rect(ZONE, &l.theme.shell), true);
    for ms in (0..2000).step_by(16) {
        let now = step(t0, ms);
        let moving = client.step(now);
        server_live.tick(now, control_targets(control_rect(ZONE, &l.theme.shell), &view(&model(), &model().system, None)));
        let drawn = client.prims(&l, &mut Mono, &mut |_| None, t0);
        assert!(!drawn.is_empty());
        assert_eq!(drawn, server(&model(), &server_live, None), "{ms} ms in");
        if ms >= 1984 {
            assert!(!moving, "at rest nothing ticks");
        }
    }
}

#[test]
fn it_closes_on_its_own_clock_and_goes() {
    let (l, t0) = (look(), Instant::now());
    let mut client = LocalControl::default();
    client.model(Model::Control(Box::new(model())), t0);
    run(&mut client, t0, 0..2000);
    client.model(Model::Control(Box::new(ControlModel::closed())), step(t0, 2000));
    client.step(step(t0, 2010));
    assert!(!client.prims(&l, &mut Mono, &mut |_| None, t0).is_empty(), "drawn on its way out");
    run(&mut client, t0, 2016..4000);
    assert!(client.prims(&l, &mut Mono, &mut |_| None, t0).is_empty(), "gone");
    assert!(!client.step(step(t0, 4100)));
}

#[test]
fn the_control_under_the_pointer_lights_up_as_on_the_server() {
    let (l, t0) = (look(), Instant::now());
    let mut client = LocalControl::default();
    client.model(Model::Control(Box::new(model())), t0);
    run(&mut client, t0, 0..2000);
    client.prims(&l, &mut Mono, &mut |_| None, t0);
    let lit = client.laid.hits.iter().find(|h| matches!(h.action, Action::Round(_))).cloned().expect("a round button");
    let at = (lit.rect.x + lit.rect.w / 2.0, lit.rect.y + lit.rect.h / 2.0);
    assert!(client.pointer(Some(at), t0), "the light moves to it");
    let drawn = client.prims(&l, &mut Mono, &mut |_| None, t0);
    let rest = at_rest(&l);
    let hover = client.laid.top_hit(at.0, at.1).cloned();
    assert_eq!(drawn, server(&model(), &rest, hover.as_ref()));
    assert_ne!(drawn, server(&model(), &rest, None), "lit, not as without the pointer");
}

#[test]
fn a_slider_held_follows_the_pointer_until_the_server_says() {
    let (l, t0) = (look(), Instant::now());
    let mut client = LocalControl::default();
    client.model(Model::Control(Box::new(model())), t0);
    run(&mut client, t0, 0..2000);
    client.prims(&l, &mut Mono, &mut |_| None, t0);
    let track = client
        .laid
        .hits
        .iter()
        .find_map(|h| match h.action {
            Action::Slide(SliderKey::Volume, track) => Some(track),
            _ => None,
        })
        .expect("the volume's slider");
    let y = track.y + track.h / 2.0;
    assert_eq!(client.click((track.x + track.w * 0.9, y), t0), None, "the press goes to the server where it is");
    let drawn = client.prims(&l, &mut Mono, &mut |_| None, t0);
    let mut louder = model();
    if let Part::Ready(s) = &mut louder.system.sound {
        s.volume = 90;
    }
    louder.sliding = Some(Slider::Volume);
    let rest = at_rest(&l);
    assert_eq!(drawn, server(&louder, &rest, None), "at the pointer's value at once, with its tip");
    client.pointer(Some((track.x + track.w * 0.3, y)), t0);
    assert!(client.release(t0));
    let mut quieter = model();
    if let Part::Ready(s) = &mut quieter.system.sound {
        s.volume = 30;
    }
    assert_eq!(client.prims(&l, &mut Mono, &mut |_| None, t0), server(&quieter, &rest, None), "let go, the value stays");
    let mut said = model();
    if let Part::Ready(s) = &mut said.system.sound {
        s.volume = 31;
    }
    client.model(Model::Control(Box::new(said.clone())), t0);
    assert_eq!(client.prims(&l, &mut Mono, &mut |_| None, t0), server(&said, &rest, None), "the server's value takes over");
}

#[test]
fn a_sheet_grows_out_of_its_tile_as_on_the_server() {
    let (l, t0) = (look(), Instant::now());
    let panel = control_rect(ZONE, &l.theme.shell);
    let mut client = LocalControl::default();
    client.model(Model::Control(Box::new(model())), t0);
    let mut server_live = ControlLive::opening(PILL, panel, true);
    for ms in (0..1000).step_by(16) {
        client.step(step(t0, ms));
        server_live.tick(step(t0, ms), (None, None));
    }
    let with_sheet = ControlModel { sheet: Some(Sheet { kind: SheetKind::Wifi, ring: None }), ..model() };
    client.model(Model::Control(Box::new(with_sheet.clone())), step(t0, 1000));
    let v = view(&with_sheet, &with_sheet.system, None);
    let kind = ControlSheet::Wifi;
    server_live.open_sheet(kind, ControlLayout::new(panel).tile(kind.tile()), sheet_rect(panel, kind, &v), true);
    for ms in (1008..3000).step_by(16) {
        client.step(step(t0, ms));
        server_live.tick(step(t0, ms), control_targets(panel, &v));
        assert_eq!(client.prims(&l, &mut Mono, &mut |_| None, t0), server(&with_sheet, &server_live, None), "{ms} ms in");
    }
}

#[test]
fn a_segment_plate_slides_to_the_servers_new_choice_as_on_the_server() {
    use nova_paint::Slides;
    let (l, t0) = (look(), Instant::now());
    let mut client = LocalControl::default();
    client.model(Model::Control(Box::new(model())), t0);
    run(&mut client, t0, 0..2000);
    let rest = at_rest(&l);
    // The server's plates, aimed as the compositor aims them once a scene is drawn.
    let mut plates: Slides<String> = Slides::default();
    let server_scene = |model: &ControlModel, plates: &mut Slides<String>, now: Instant| {
        let t = theme();
        let slides = plates.view();
        let mut v = view(model, &model.system, None);
        v.pose = Some(rest.motion().pose());
        let input = ShellInput { control: Some(v), blur: true, slides: &slides, ..ShellInput::bare(SCREEN, ZONE, &t, Mode::Dark, false) };
        let scene = nova_shell_ui::build(&input, &mut Mono);
        for (id, chosen) in &scene.slides {
            plates.aim(id.clone(), *chosen, now, true);
        }
        scene.prims[scene.parts.control.clone()].to_vec()
    };
    assert_eq!(client.prims(&l, &mut Mono, &mut |_| None, step(t0, 2000)), server_scene(&model(), &mut plates, step(t0, 2000)));
    // Помощник set to «Автономно» (by a click the server took): its plate slides over.
    let autonomous = ControlModel { autonomy: 1, ..model() };
    client.model(Model::Control(Box::new(autonomous.clone())), step(t0, 2016));
    let mut moved = false;
    for ms in (2016..3000).step_by(16) {
        let now = step(t0, ms);
        moved |= client.step(now);
        plates.tick(now);
        assert_eq!(client.prims(&l, &mut Mono, &mut |_| None, now), server_scene(&autonomous, &mut plates, now), "{ms} ms in");
    }
    assert!(moved, "the plate moved on this clock");
    assert!(!client.step(step(t0, 3100)), "at rest nothing ticks");
}
