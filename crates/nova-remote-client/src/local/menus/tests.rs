// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_anim::RectF;
use nova_core::WindowId;
use nova_remote_protocol::scene::local::menus::{AgentsModel, MenuWindow, PopModel, PowerModel, TrayModel, WindowModel};
use nova_remote_protocol::scene::BitmapRef;
use nova_shell_ui::{Appear, TrayIcon};
use nova_theme::{Mode, Theme};
use std::time::Duration;

use crate::local::testkit::Mono;

fn theme() -> Theme {
    Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
}

const SCREEN: (f32, f32) = (1280.0, 800.0);
const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

fn look() -> Look {
    Look { theme: theme(), mode: Mode::Dark, blur: true, solid: false, motion: true, recolor: None }
}

fn no_bitmaps(_: &BitmapRef) -> Option<Bitmap> {
    None
}

fn tray_menu() -> nova_tray::Menu {
    let item = |id: i32, label: &str| nova_tray::MenuItem { id, label: label.into(), enabled: true, ..Default::default() };
    let more = nova_tray::MenuItem { submenu: true, children: vec![item(5, "Вложенный")], ..item(4, "Ещё") };
    nova_tray::Menu { revision: 1, items: vec![item(1, "Открыть"), more, item(10, "Выход")] }
}

fn system() -> nova_system::SystemState {
    let net = |ssid: &str, connected| nova_system::Network { ssid: ssid.into(), signal: 70, secure: true, connected, ..Default::default() };
    let wifi = nova_system::Wifi { on: true, network: Some("Nova".into()), networks: vec![net("Nova", true), net("Гость", false)], ..Default::default() };
    nova_system::SystemState { wifi: nova_system::Part::Ready(wifi), ..Default::default() }
}

/// The tray icon's place in the server's top bar.
fn anchor() -> RectF {
    let t = theme();
    let icons = [TrayIcon { id: 3, icon: None, name: "Nova Test".into() }];
    let scene = nova_shell_ui::build(&ShellInput { tray: &icons, layout: "RU", ..ShellInput::bare(SCREEN, ZONE, &t, Mode::Dark, false) }, &mut Mono);
    scene.hits.iter().find(|h| h.action == Action::Tray(3)).expect("the icon").rect
}

/// Each menu as the server sends it.
fn model(kind: wire::MenuKind) -> MenuModel {
    match kind {
        wire::MenuKind::Power => MenuModel::Power(PowerModel {
            name: "владелец".into(),
            account: "s@nova".into(),
            can_restart: true,
            confirm: Some(PowerPick::Reboot),
            reopen: vec!["foot".into()],
            ..PowerModel::default()
        }),
        wire::MenuKind::Window => MenuModel::Window(WindowModel {
            window: Some(MenuWindow { id: WindowId(1), title: "~/projects".into(), app_id: "foot".into(), maximized: true }),
            looks: Vec::new(),
            tile_keys: "⊞ T".into(),
            ask_keys: String::new(),
            layout: "columns".into(),
            tiled: false,
            pinned: true,
            workspaces: 3,
            active_workspace: 1,
        }),
        wire::MenuKind::Pop => MenuModel::Pop(Box::new(PopModel {
            which: PopWhich::Wifi,
            system: system(),
            agents: AgentsModel::default(),
            music: None,
            ring: None,
            sliding: false,
            layout: "RU".into(),
        })),
        wire::MenuKind::Tray => MenuModel::Tray(TrayModel { item: 3, pin: None, menu: tray_menu(), open: vec![4], anchor: Some(anchor()) }),
    }
}

/// The menus' model with `kinds` open.
fn models(kinds: &[wire::MenuKind]) -> Model {
    Model::Menus(MenusModel { size: SCREEN, zone: ZONE, open: kinds.iter().map(|&k| model(k)).collect() })
}

/// A client's menus with `kinds` open, as the server said.
fn with(kinds: &[wire::MenuKind]) -> LocalMenus {
    let mut menus = LocalMenus::default();
    menus.model(models(kinds), Instant::now());
    menus
}

fn lay(menus: &mut LocalMenus) -> Laid {
    menus.lay_out(&look(), &mut Mono, &mut no_bitmaps)
}

/// What the server's own shell draws for the same menus: each open one's
/// prims, and those that closed.
struct Server {
    open: Vec<Vec<Prim>>,
    /// Each open one as it would fade out once closed.
    drawn: Vec<nova_shell_ui::Leaving>,
    leaving: Vec<Prim>,
}

fn server(
    kinds: &[wire::MenuKind],
    poses: &[(MenuKind, Appear)],
    leaving: &[nova_shell_ui::Leaving],
    hover: Option<&Hit>,
    pointer: (f32, f32),
    pressed: &[Pressed],
) -> Server {
    let t = theme();
    let system = system();
    let tray = tray_menu();
    let windows = [menu_window(&MenuWindow { id: WindowId(1), title: "~/projects".into(), app_id: "foot".into(), maximized: true })];
    let icons = [TrayIcon { id: 3, icon: None, name: "Nova Test".into() }];
    let has = |k| kinds.contains(&k);
    let input = ShellInput {
        workspaces: 3,
        active_workspace: 1,
        windows: &windows,
        layout: "RU",
        blur: true,
        menus: poses,
        leaving,
        hover,
        pointer,
        pressed,
        tray: &icons,
        power: has(wire::MenuKind::Power).then(|| PowerView {
            name: "владелец",
            account: "s@nova",
            can_restart: true,
            confirm: Some(PowerAction::Reboot),
            reopen: &[],
            quit_restarts: true,
            ..PowerView::default()
        }),
        window_menu: has(wire::MenuKind::Window).then_some(WindowMenuView {
            window: Some(WindowId(1)),
            tile_keys: "⊞ T",
            ask_keys: "",
            layout: "columns",
            tiled: false,
            pinned: true,
        }),
        pop: has(wire::MenuKind::Pop).then(|| {
            let agents = AgentsPop::default();
            PopView { kind: PopKind::Wifi, system: &system, agents, music: None, ring: None, sliding: false }
        }),
        tray_menu: has(wire::MenuKind::Tray).then_some(TrayMenuView { item: 3, pin: None, menu: &tray, open: &[4] }),
        ..ShellInput::bare(SCREEN, ZONE, &t, Mode::Dark, false)
    };
    let reopen = ["foot".to_string()];
    let input = ShellInput { power: input.power.map(|p| PowerView { reopen: &reopen, ..p }), ..input };
    let scene = nova_shell_ui::build(&input, &mut Mono);
    let open = scene.menus.iter().map(|d| scene.prims[d.prims.clone()].to_vec()).collect();
    let drawn = scene.menus.iter().map(|d| d.leaving(&scene)).collect();
    let at = scene.parts.leaving.unwrap();
    let leaving = nova_shell_ui::build_leaving(&input);
    assert_eq!(scene.prims[at..at + leaving.len()], leaving[..]);
    Server { open, drawn, leaving }
}

const ALL: [wire::MenuKind; 4] = [wire::MenuKind::Power, wire::MenuKind::Window, wire::MenuKind::Pop, wire::MenuKind::Tray];

#[test]
fn each_menu_at_rest_is_the_servers_prim_for_prim() {
    for kind in ALL {
        let mut menus = with(&[kind]);
        menus.ways.rest(&[super::kind(kind)]);
        let drawn = lay(&mut menus);
        let server = server(&[kind], &[], &[], None, (0.0, 0.0), &[]);
        assert_eq!(drawn.open.len(), 1);
        assert_eq!(drawn.open[0], server.open[0], "{kind:?}");
        assert!(drawn.leaving.is_empty());
        assert_eq!(menus.prims(&look(), &mut Mono, &mut no_bitmaps, Instant::now()), server.open[0], "its slot's prims: the menu alone");
    }
}

#[test]
fn a_menu_grows_in_and_fades_out_on_the_clients_clock_as_on_the_server() {
    let t0 = Instant::now();
    for kind in ALL {
        let shell = super::kind(kind);
        let mut menus = with(&[kind]);
        // The server's own springs, stepped at the same times.
        let mut ways = Menus::<()>::default();
        let mut gone = None;
        for ms in [0u64, 16, 48, 120] {
            let now = t0 + Duration::from_millis(ms);
            assert!(menus.step(now), "{kind:?} comes in at {ms} ms");
            ways.step(&[shell], |_| None, now, true);
            let drawn = lay(&mut menus);
            let server = server(&[kind], ways.poses(), &[], None, (0.0, 0.0), &[]);
            assert_eq!(drawn.open[0], server.open[0], "{kind:?} at {ms} ms");
            gone = server.drawn.into_iter().next();
        }
        // Closed: the next model has no menu; it fades out from as it was drawn.
        menus.model(models(&[]), t0);
        let now = t0 + Duration::from_millis(140);
        assert!(menus.step(now), "{kind:?} goes");
        ways.step(&[], |_| gone.clone().map(|g| ((), g)), now, true);
        let drawn = lay(&mut menus);
        let server = server(&[], &[], &ways.leaving(()), None, (0.0, 0.0), &[]);
        assert!(drawn.open.is_empty());
        assert!(matches!(drawn.leaving.first(), Some(Prim::Opacity(a)) if *a < 1.0), "{kind:?} fades");
        assert_eq!(drawn.leaving, server.leaving, "{kind:?} fades as on the server");
        assert!(!menus.takes_pointer((1.0, 1.0)), "a menu that goes takes no pointer");
        // Long after, it is gone, and nothing moves.
        let later = t0 + Duration::from_secs(2);
        menus.step(later);
        assert!(!menus.step(later + Duration::from_millis(16)));
        assert!(lay(&mut menus).leaving.is_empty(), "{kind:?} let go");
    }
}

#[test]
fn the_line_under_the_pointer_lights_up_here_as_on_the_server() {
    for kind in ALL {
        let mut menus = with(&[kind]);
        menus.ways.rest(&[super::kind(kind)]);
        let now = Instant::now();
        lay(&mut menus);
        let laid = &menus.laid[0].1;
        let line = laid.hits.iter().find(|h| highlights(&h.action) && h.rect.w < 1000.0).cloned().unwrap_or_else(|| panic!("{kind:?}: a line"));
        let at = (line.rect.x + line.rect.w / 3.0, line.rect.y + line.rect.h / 2.0);
        assert!(menus.pointer(Some(at), now), "{kind:?}: it looks different at once");
        assert!(menus.takes_pointer(at), "nothing under an open menu lights up");
        let drawn = lay(&mut menus);
        let server = server(&[kind], &[], &[], Some(&line), at, &[]);
        assert_eq!(drawn.open[0], server.open[0], "{kind:?} lit");
        assert!(!menus.pointer(Some(at), now), "the same place: nothing new");
    }
}

#[test]
fn a_glass_button_held_down_glows_here_at_once() {
    let kind = wire::MenuKind::Power;
    let mut menus = with(&[kind]);
    menus.ways.rest(&[MenuKind::Power]);
    let t0 = Instant::now();
    lay(&mut menus);
    let button = menus.laid[0].1.hits.iter().find(|h| h.action == Action::ConfirmPower).cloned().expect("«Перезагрузить»");
    let at = (button.rect.x + 10.0, button.rect.y + 10.0);
    menus.pointer(Some(at), t0);
    assert_eq!(menus.click(at, t0), None, "the press lands on the server where it is made");
    let mid = t0 + Duration::from_millis(40);
    assert!(menus.step(mid), "it goes in");
    let drawn = lay(&mut menus);
    let press = menus.glows.look(&Action::ConfirmPower).expect("held");
    assert!(press.depth > 0.0);
    let pressed = [Pressed { action: Action::ConfirmPower, press, by_key: false }];
    let server = server(&[kind], &[], &[], Some(&button), at, &pressed);
    assert_eq!(drawn.open[0], server.open[0], "glowing as the server's would");
    assert!(menus.release(mid), "let go");
    let rest = t0 + Duration::from_secs(2);
    menus.step(rest);
    assert!(!menus.step(rest + Duration::from_millis(16)), "back at rest, nothing moves");
}

#[test]
fn several_menus_go_one_over_another_and_the_top_one_takes_the_pointer() {
    let kinds = [wire::MenuKind::Pop, wire::MenuKind::Tray];
    let mut menus = with(&kinds);
    menus.ways.rest(&[MenuKind::Pop, MenuKind::Tray]);
    let drawn = lay(&mut menus);
    let server = server(&kinds, &[], &[], None, (0.0, 0.0), &[]);
    assert_eq!(drawn.open, server.open);
    assert_eq!(menus.prims(&look(), &mut Mono, &mut no_bitmaps, Instant::now()), server.open.concat(), "in order, in one slot");
    // A Wi‑Fi line of the popover under the tray menu's «click beside it» does not light up.
    let pop = &menus.laid[0].1;
    let line = pop.hits.iter().find(|h| highlights(&h.action) && h.rect.w < 1000.0).cloned().unwrap();
    menus.pointer(Some((line.rect.x + 4.0, line.rect.y + 4.0)), Instant::now());
    assert_eq!(menus.hover(), None, "the tray menu over it takes the click beside it, as on the server");
}

#[test]
fn before_the_server_says_nothing_is_drawn_and_the_last_model_stays() {
    let mut menus = LocalMenus::default();
    assert_eq!(lay(&mut menus), Laid::default(), "no model yet: nothing");
    assert!(!menus.step(Instant::now()), "and nothing comes in");
    assert!(!menus.takes_pointer((1.0, 1.0)));
    menus.model(models(&[wire::MenuKind::Power]), Instant::now());
    menus.ways.rest(&[MenuKind::Power]);
    assert_eq!(lay(&mut menus).open.len(), 1);
    assert_eq!(lay(&mut menus).open.len(), 1, "a frame that brings no model keeps the last");
}

#[test]
fn the_menus_are_a_part_on_the_one_path() {
    use crate::local::parts::Drawing;
    use nova_remote_protocol::scene::local::{Part, Slot};
    let mut drawing = Drawing::default();
    drawing.look(look());
    let t0 = Instant::now();
    drawing.frame(vec![models(&[wire::MenuKind::Power])], &[Slot { part: Part::Menus, at: 4 }], t0);
    let rest = t0 + Duration::from_secs(2);
    drawing.step(t0);
    drawing.step(rest);
    let laid = drawing.prims(&mut Mono, &mut no_bitmaps, rest);
    let server = server(&[wire::MenuKind::Power], &[], &[], None, (0.0, 0.0), &[]);
    assert_eq!(laid, [(Part::Menus, server.open[0].clone())], "grown in, as the server's at rest");
    assert!(drawing.takes_pointer((5.0, 700.0)), "an open menu keeps the dock from growing under it");
}

// T28 (inventory 7): the agents' popover rings the service while it
// restarts. A server whose client asks for `Draws::spin` does not step its
// ring and says only how long it has turned (`AgentsModel::spinning_ms`);
// this side turns it on its own clock with the shell's shared ring
// (`nova_shell_live::spin`), as the compositor's `agent/service` turns its own.

/// The agents' popover as the server sends it.
fn agents_pop(spin: u16, spinning_ms: Option<u32>, service: wire::AgentsState) -> Model {
    let agents = AgentsModel { count: 2, busy: false, spin, service, sessions: 2, spinning_ms, ..AgentsModel::default() };
    let pop = PopModel { which: PopWhich::Agents, system: system(), agents, music: None, ring: None, sliding: false, layout: "RU".into() };
    Model::Menus(MenusModel { size: SCREEN, zone: ZONE, open: vec![MenuModel::Pop(Box::new(pop))] })
}

/// The server's own agents' popover, its rings at `spin` degrees.
fn servers_agents_pop(spin: u16, service: AgentsService) -> Vec<Prim> {
    let t = theme();
    let system = system();
    let view = AgentsView { count: 2, busy: false, spin, service, sessions: 2, working: 0, waiting: 0, lent: 0 };
    let agents = AgentsPop { view, confirm: false, error: "" };
    let pop = PopView { kind: PopKind::Agents, system: &system, agents, music: None, ring: None, sliding: false };
    let input = ShellInput { layout: "RU", blur: true, pop: Some(pop), ..ShellInput::bare(SCREEN, ZONE, &t, Mode::Dark, false) };
    let scene = nova_shell_ui::build(&input, &mut Mono);
    let drawn = scene.menus.first().expect("the popover");
    scene.prims[drawn.prims.clone()].to_vec()
}

/// The angle the server's ring shows `elapsed` after it started, as
/// `agent/service` steps it: `SPIN.0` degrees each `SPIN.1`, round the circle.
fn angle_after(elapsed: Duration) -> u16 {
    let (degrees, every) = nova_shell_live::spin::SPIN;
    (((elapsed.as_millis() / every.as_millis()) as u32 * degrees) % 360) as u16
}

#[test]
fn popover_rings_spin_locally() {
    use wire::AgentsState::{Restarting, Running};
    let t0 = Instant::now();
    // The server's ring has turned five steps and a bit when it says so.
    let told = Duration::from_millis(5 * 66 + 10);
    assert_ne!(servers_agents_pop(angle_after(told), AgentsService::Restarting), servers_agents_pop(0, AgentsService::Restarting), "the ring shows its angle");
    let mut menus = LocalMenus::default();
    menus.model(agents_pop(0, Some(told.as_millis() as u32), Restarting), t0);
    menus.ways.rest(&[MenuKind::Pop]);
    menus.step(t0);
    assert_eq!(lay(&mut menus).open[0], servers_agents_pop(angle_after(told), AgentsService::Restarting), "at the step the server's ring is at");
    for ms in [16u64, 66, 200, 500, 1000] {
        let now = t0 + Duration::from_millis(ms);
        assert!(!menus.step(now), "between their steps the rings ask for no frame ({ms} ms)");
        assert!(menus.next(now).is_some_and(|at| at > now && at <= now + nova_shell_live::spin::SPIN.1), "a frame at each step while the rings turn ({ms} ms)");
        let angle = angle_after(told + Duration::from_millis(ms));
        assert_eq!(lay(&mut menus).open[0], servers_agents_pop(angle, AgentsService::Restarting), "{ms} ms on: {angle}°, as the server's ring");
    }
    // The popover sent again (something else in it changed): the ring goes on, no jump back.
    let now = t0 + Duration::from_millis(1000);
    menus.model(agents_pop(0, Some((told + Duration::from_millis(1000)).as_millis() as u32), Restarting), now);
    menus.step(now);
    let angle = angle_after(told + Duration::from_millis(1000));
    assert_ne!(angle, 0);
    assert_eq!(lay(&mut menus).open[0], servers_agents_pop(angle, AgentsService::Restarting), "sent again, it goes on from where it is");
    // The service is back: its rings stop and nothing moves.
    menus.model(agents_pop(0, None, Running), now);
    let later = now + Duration::from_millis(100);
    assert!(!menus.step(later), "no ring, no frames");
    assert_eq!(lay(&mut menus).open[0], servers_agents_pop(0, AgentsService::Running));
}

#[test]
fn an_older_servers_popover_rings_stand_at_its_angle() {
    // A server that says not how long it turned sends the angle to draw.
    let t0 = Instant::now();
    let mut menus = LocalMenus::default();
    menus.model(agents_pop(48, None, wire::AgentsState::Restarting), t0);
    menus.ways.rest(&[MenuKind::Pop]);
    assert_eq!(lay(&mut menus).open[0], servers_agents_pop(48, AgentsService::Restarting), "at the server's angle");
    assert!(!menus.step(t0 + Duration::from_millis(200)), "nothing of its own turns");
    assert_eq!(lay(&mut menus).open[0], servers_agents_pop(48, AgentsService::Restarting));
}

#[test]
fn with_less_motion_the_popover_rings_do_not_turn() {
    // «Меньше движения»: the compositor does not step its ring either.
    let still = Look { motion: false, ..look() };
    let t0 = Instant::now();
    let mut menus = LocalMenus::default();
    menus.model(agents_pop(0, Some(5 * 66 + 10), wire::AgentsState::Restarting), t0);
    menus.ways.rest(&[MenuKind::Pop]);
    let first = menus.lay_out(&still, &mut Mono, &mut no_bitmaps).open;
    assert!(!menus.step(t0 + Duration::from_millis(200)), "no frames for the ring");
    let later = menus.lay_out(&still, &mut Mono, &mut no_bitmaps).open;
    assert_eq!(later, first, "the ring stands");
}

// T28b (obs-w4-c): the server names the run of the rings (`spin_event`).
// Told again in the same run, however late, they go on as they turn; a
// run the server started anew (they stopped and started between models
// this side heard) turns from its own start.

/// The agents' popover of the rings' run `run`, turned `ms`.
fn agents_run(run: u32, ms: u32) -> Model {
    let Model::Menus(mut menus) = agents_pop(0, Some(ms), wire::AgentsState::Restarting) else { unreachable!() };
    if let Some(MenuModel::Pop(pop)) = menus.open.first_mut() {
        pop.agents.spin_event = run;
    }
    Model::Menus(menus)
}

#[test]
fn t28b_a_new_run_of_the_rings_turns_from_its_own_start() {
    let restarting = |angle| servers_agents_pop(angle, AgentsService::Restarting);
    let t0 = Instant::now();
    let mut menus = LocalMenus::default();
    menus.model(agents_run(1, 3_000), t0);
    menus.ways.rest(&[MenuKind::Pop]);
    let t1 = t0 + Duration::from_millis(500);
    menus.step(t1);
    assert_eq!(lay(&mut menus).open[0], restarting(angle_after(Duration::from_millis(3_500))), "run 1, half a second on");
    // The next run, told 70 ms in.
    menus.model(agents_run(2, 70), t1);
    menus.step(t1);
    assert_ne!(angle_after(Duration::from_millis(70)), angle_after(Duration::from_millis(3_500)), "the check tells them apart");
    assert_eq!(lay(&mut menus).open[0], restarting(angle_after(Duration::from_millis(70))), "the new run's step, not the old one's");
    // The same run told again, its time a little off (the network): no jump.
    let t2 = t1 + Duration::from_millis(400);
    menus.model(agents_run(2, 70 + 400 + 140), t2);
    for ms in [0u64, 66, 300] {
        let now = t2 + Duration::from_millis(ms);
        menus.step(now);
        let angle = angle_after(Duration::from_millis(70 + 400 + ms));
        assert_eq!(lay(&mut menus).open[0], restarting(angle), "{ms} ms after it was told again: on from its start, {angle}°");
    }
}

// Audit 6 of «Remote Navision» (as T54b for the orb): the Mac steps its
// parts before it draws them, so the menus learn «Меньше движения» from
// the look the server sent, not from their first layout. With less motion
// the first menu after connecting does not grow in: it dissolves in at its
// full size from its first step, as NovaOS's (`Role::go` snaps the scale).
#[test]
fn with_less_motion_the_first_menu_dissolves_in_as_on_the_server() {
    use crate::local::parts::Drawing;
    use nova_remote_protocol::scene::local::{Part, Slot};
    let mut drawing = Drawing::default();
    drawing.look(Look { motion: false, ..look() });
    let t0 = Instant::now();
    let kind = wire::MenuKind::Power;
    drawing.frame(vec![models(&[kind])], &[Slot { part: Part::Menus, at: 4 }], t0);
    // The server's own springs with less motion, stepped at the same times.
    let mut ways = Menus::<()>::default();
    for ms in [0u64, 16, 48] {
        let now = t0 + Duration::from_millis(ms);
        drawing.step(now);
        ways.step(&[super::kind(kind)], |_| None, now, false);
        let laid = drawing.prims(&mut Mono, &mut no_bitmaps, now);
        let server = server(&[kind], ways.poses(), &[], None, (0.0, 0.0), &[]);
        assert_eq!(laid, [(Part::Menus, server.open[0].clone())], "{ms} ms after it opened: as the server's with less motion");
    }
}
