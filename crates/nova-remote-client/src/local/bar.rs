// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The top bar, drawn by the client: what it shows comes from the server
//! ([`BarModel`]); how it answers the pointer is this side's, as the
//! compositor's own bar does — the light behind the button under the
//! pointer ([`nova_shell_ui::highlights`]) and the agents' ring turning
//! while they work (24° at 15 frames a second, as `agent/service`, by the
//! number they share: [`nova_shell_live::spin`]), and, from a server that
//! names where the bar heads ([`BarModel::away_to`]), its pills drawing in
//! to the clock and back on the compositor's own spring
//! ([`nova_shell_live::shift::BAR`]). It is laid out with the
//! shell's own code ([`build_bar`]), what the menus over it light said
//! outright ([`BarLit`]). Its buttons stay where they are,
//! and none is a glass button that goes in ([`nova_shell_ui::pressable`]:
//! those are in the menus and popovers), so a press goes to the server
//! where it was made, and the server's bar acts on it.

use super::dock::BitmapOf;
use super::parts::{told, Drawn, Ring};
use nova_anim::RectF;
use nova_core::WindowId;
use nova_paint::{Measure, Prim};
use nova_remote_protocol::scene::local::{bar::BarModel, Look, Model};
use nova_shell_ui::{
    build_bar, highlights, AgentsService, AgentsView, AppLook, Away, BarLit, GameView, Hit, MusicView, PinDrop, PinView, PopKind, Scene,
    ShellInput, TrayIcon, WinInfo,
};
use nova_shell_live::shift::{self, Shift};
#[cfg(test)]
use nova_shell_live::spin::SPIN;
use std::time::Instant;

#[derive(Debug, Default)]
pub struct LocalBar {
    model: Option<BarModel>,
    /// The pointer on the bar; none off it.
    pointer: Option<(f32, f32)>,
    motion: bool,
    /// The agents' ring, the agents' popover's too: it turns while they
    /// work or the service restarts, from the server's start once the bar
    /// or the popover told it.
    ring: Ring,
    /// On its way in or out, where the server's bar rests; none from a
    /// server that sends where its bar is on each frame.
    away: Option<Shift>,
    /// The last layout: where the pointer lights it.
    laid: Scene,
}

impl LocalBar {
    fn hovered(&self) -> Option<Hit> {
        let (x, y) = self.pointer?;
        self.laid.top_hit(x, y).filter(|h| highlights(&h.action)).cloned()
    }
}

impl Drawn for LocalBar {
    fn ring(&mut self, ring: &Ring) {
        self.ring = ring.clone();
    }

    fn told_motion(&mut self, motion: bool) {
        self.motion = motion;
    }

    fn model(&mut self, model: Model, now: Instant) {
        let Model::Bar(model) = model else { return };
        let a = model.agents;
        match a.spinning_ms {
            Some(ms) => told(&self.ring, a.spin_event, ms, now),
            // As the compositor's (`Agents::turning`): while busy or restarting.
            None => {
                let mut ring = self.ring.get();
                ring.spin.run(a.busy || a.service == 2, now);
                if !ring.spin.turning() {
                    (ring.run, ring.standing) = (None, None);
                }
                self.ring.set(ring);
            }
        }
        // The server's bar rests where it heads; this one goes there,
        // unless it is the first word on it.
        self.away = match (model.away_to, self.away) {
            (Some(gone), Some(mut away)) => {
                away.set(gone, &shift::BAR, now, self.motion);
                Some(away)
            }
            (Some(gone), None) => Some(Shift::new(gone)),
            (None, _) => None,
        };
        self.model = Some(*model);
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, bitmap_of: &mut BitmapOf, _now: Instant) -> Vec<Prim> {
        self.motion = look.motion;
        let Some(model) = &self.model else { return Vec::new() };
        let mut pic = |r: &Option<nova_remote_protocol::scene::BitmapRef>| r.as_ref().and_then(&mut *bitmap_of);
        let looks: Vec<AppLook> = model.looks.iter().map(|l| AppLook { app_id: l.app_id.clone(), name: l.name.clone(), icon: pic(&l.icon) }).collect();
        let tray: Vec<TrayIcon> = model.tray.iter().map(|t| TrayIcon { id: t.id, name: t.name.clone(), icon: pic(&t.icon) }).collect();
        let pins: Vec<PinView> = model.pins.iter().map(|p| PinView { icon: pic(&p.icon), name: p.name.clone(), desk: p.desk as usize, live: p.live }).collect();
        let covers = model.music.as_ref().map(|m| (pic(&m.cover), pic(&m.thumb)));
        let windows: Vec<WinInfo> = model.focused.iter().map(|(app, title)| focused(app, title)).collect();
        let music = model.music.as_ref().zip(covers.as_ref()).map(|(m, (cover, thumb))| MusicView {
            player: &m.player,
            players: &m.players,
            position: m.player.position,
            volume: m.volume,
            cover: cover.as_ref(),
            thumb: thumb.as_ref(),
            open: m.open,
        });
        let a = model.agents;
        let agents = AgentsView {
            count: a.count as usize,
            busy: a.busy,
            // With less motion it stands where the popover's rings do.
            spin: self.ring.get().standing.filter(|_| !self.motion).unwrap_or(self.ring.get().spin.angle()),
            service: [AgentsService::Running, AgentsService::Down, AgentsService::Restarting][usize::from(a.service.min(2))],
            sessions: a.sessions as usize,
            working: a.working as usize,
            waiting: a.waiting as usize,
            // The remote model does not carry the lease mark yet: the Mac client shows none.
            lent: 0,
        };
        let l = model.lit;
        let lit = BarLit {
            pop: l.pop.map(|k| [PopKind::Agents, PopKind::Wifi, PopKind::Sound, PopKind::Music][usize::from(k.min(3))]),
            power: l.power,
            window_menu: l.window_menu,
            control: l.control,
            command: l.command,
            tray: l.tray,
            pin: l.pin.map(|p| p as usize),
        };
        let own_desks: Vec<(usize, &str)> = model.own_desks.iter().map(|(k, app)| (*k as usize, app.as_str())).collect();
        let hover = self.hovered();
        let input = ShellInput {
            workspaces: model.workspaces as usize,
            active_workspace: model.active_workspace as usize,
            own_desks: &own_desks,
            game: GameView { installed: model.game.0, on: model.game.1, shown: model.game.2 },
            windows: &windows,
            bar_away: self.away.map_or(Away { way: model.away.0, alpha: model.away.1 }, |a| a.away()),
            looks: &looks,
            clock: &model.clock,
            date: &model.date,
            layout: &model.layout,
            agents,
            blur: look.blur,
            tray: &tray,
            pins: &pins,
            pin_drop: [PinDrop::None, PinDrop::Offered, PinDrop::Over][usize::from(model.pin_drop.min(2))],
            music,
            hover: hover.as_ref(),
            pointer: self.pointer.unwrap_or((0.0, 0.0)),
            dev_build: model.dev_build,
            recording: model.recording,
            focus: model.focus,
            bar_lit: Some(lit),
            ..ShellInput::bare(model.output, model.zone, &look.theme, look.mode, look.solid)
        };
        self.laid = build_bar(&input, m);
        self.laid.prims.clone()
    }

    fn step(&mut self, now: Instant) -> bool {
        // The ring turns while agents work, a step at a time: the frame
        // being made shows the step due now, and `next` names the next one.
        // Between its steps nothing of it moves, so it asks for no frame.
        let mut ring = self.ring.get();
        if self.motion && ring.spin.turning() {
            ring.spin.step(now);
            self.ring.set(ring);
        }
        self.away.as_mut().is_some_and(|a| a.tick(now))
    }

    fn next(&self, _now: Instant) -> Option<Instant> {
        let ring = self.ring.get();
        self.motion.then(|| ring.spin.next()).flatten()
    }

    fn takes_pointer(&self, (x, y): (f32, f32)) -> bool {
        self.laid.top_hit(x, y).is_some()
    }

    fn pointer(&mut self, at: Option<(f32, f32)>, _now: Instant) -> bool {
        let before = self.hovered();
        self.pointer = at;
        self.hovered() != before
    }

    #[cfg(test)]
    fn laid(&self) -> &Scene {
        &self.laid
    }
}

/// The focused window as the bar sees it: its app and title.
fn focused(app_id: &str, title: &str) -> WinInfo {
    let none = RectF::new(0.0, 0.0, 0.0, 0.0);
    WinInfo {
        id: WindowId(0),
        frame: none,
        title: title.into(),
        app_id: app_id.into(),
        focused: true,
        maximized: false,
        fullscreen: false,
        decorated: false,
        strip: None,
        clear: false,
        shadow: false,
        input: none,
        dialog: false,
        alpha: 1.0,
        shade: 0.0,
        scale: 1.0,
        lit: 0.0,
        picture: false,
        spark: None,
        tabs: Vec::new(),
        tab_drop: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::parts::Drawing;
    use nova_shell_ui::Action;
    use crate::local::testkit::Mono;
    use nova_remote_protocol::scene::local::bar::{Agents, Lit, Pin, TrayIcon as WireTray};
    use nova_remote_protocol::scene::local::{Part, Slot};
    use nova_theme::{Mode, Theme};
    use std::time::Duration;

    const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

    fn look() -> Look {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Light, blur: true, solid: false, motion: true, recolor: None }
    }

    fn model(lit: Lit, busy: bool) -> BarModel {
        BarModel {
            output: (1280.0, 800.0),
            zone: ZONE,
            workspaces: 3,
            active_workspace: 1,
            own_desks: vec![(2, "nova-monitor".into())],
            game: (true, false, false),
            focused: Some(("foot".into(), "~/projects".into())),
            looks: vec![],
            clock: "14:20".into(),
            date: "вс 1 нояб.".into(),
            layout: "RU".into(),
            agents: Agents { count: 2, busy, service: 0, sessions: 2, working: u32::from(busy), waiting: 0, ..Agents::default() },
            tray: vec![WireTray { id: 7, name: "Telegram".into(), icon: None }],
            pins: vec![Pin { name: "Chrome".into(), desk: 0, live: true, icon: None }],
            pin_drop: 0,
            music: None,
            lit,
            dev_build: true,
            recording: None,
            away: (0.0, 1.0),
            away_to: None,
            focus: None,
        }
    }

    /// The server's bar for the same model: the whole shell built, the bar's span cut out.
    fn servers(look: &Look, model: &BarModel, hover: Option<&Hit>, spin: u16) -> Vec<Prim> {
        let scene = servers_scene(look, model, hover, spin);
        scene.prims[scene.parts.bar.clone().expect("the bar's span")].to_vec()
    }

    /// The server's whole shell for the same model.
    fn servers_scene(look: &Look, model: &BarModel, hover: Option<&Hit>, spin: u16) -> nova_shell_ui::Scene {
        servers_scene_away(look, model, hover, spin, Away::HOME)
    }

    /// The server's bar for the same model, on its way by `away`.
    fn servers_away(look: &Look, model: &BarModel, away: Away) -> Vec<Prim> {
        let scene = servers_scene_away(look, model, None, 0, away);
        scene.prims[scene.parts.bar.clone().expect("the bar's span")].to_vec()
    }

    /// The server's whole shell for the same model, its bar on its way by `away`.
    fn servers_scene_away(look: &Look, model: &BarModel, hover: Option<&Hit>, spin: u16, away: Away) -> nova_shell_ui::Scene {
        let windows = vec![focused("foot", "~/projects")];
        let tray = [TrayIcon { id: 7, name: "Telegram".into(), icon: None }];
        let pins = [PinView { icon: None, name: "Chrome".into(), desk: 0, live: true }];
        let a = model.agents;
        let input = ShellInput {
            workspaces: 3,
            active_workspace: 1,
            own_desks: &[(2, "nova-monitor")],
            game: GameView { installed: true, on: false, shown: false },
            windows: &windows,
            clock: "14:20",
            date: "вс 1 нояб.",
            layout: "RU",
            agents: AgentsView { count: 2, busy: a.busy, spin, service: service(a.service), sessions: 2, working: a.working as usize, waiting: 0, lent: 0 },
            blur: look.blur,
            tray: &tray,
            pins: &pins,
            hover,
            dev_build: true,
            bar_lit: Some(BarLit { power: model.lit.power, pop: model.lit.pop.map(|_| PopKind::Wifi), ..BarLit::default() }),
            bar_away: away,
            ..ShellInput::bare((1280.0, 800.0), ZONE, &look.theme, look.mode, look.solid)
        };
        nova_shell_ui::build(&input, &mut Mono)
    }

    /// The service as the wire names it.
    fn service(wire: u8) -> AgentsService {
        [AgentsService::Running, AgentsService::Down, AgentsService::Restarting][usize::from(wire.min(2))]
    }

    fn drawing(model: BarModel, now: Instant) -> Drawing {
        let mut d = Drawing::default();
        d.look(look());
        d.frame(vec![Model::Bar(Box::new(model))], &[Slot { part: Part::Bar, at: 0 }], now);
        d
    }

    fn bar(d: &mut Drawing, now: Instant) -> Vec<Prim> {
        d.prims(&mut Mono, &mut |_| None, now).into_iter().find(|(p, _)| *p == Part::Bar).map(|(_, prims)| prims).unwrap()
    }

    #[test]
    fn the_clients_bar_is_the_servers_at_rest_lit_and_hovered() {
        let (look, now) = (look(), Instant::now());
        let lit = Lit { power: true, pop: Some(1), ..Lit::default() };
        let m = model(lit, false);
        let mut d = drawing(m.clone(), now);
        assert_eq!(bar(&mut d, now), servers(&look, &m, None, 0), "at rest, the power menu and Wi‑Fi's popover lighting it");
        // The pointer on the clock: it lights here at once, as the server's would.
        let clock = d.parts_laid(Part::Bar).hits.iter().find(|h| h.action == Action::ToggleControl).cloned().expect("the clock's hit");
        let at = (clock.rect.x + clock.rect.w / 2.0, clock.rect.y + clock.rect.h / 2.0);
        assert!(d.takes_pointer(at), "the bar takes the pointer on its buttons");
        assert!(d.pointer(Some(at), now), "it looks different under the pointer");
        let served = servers(&look, &m, Some(&clock), 0);
        assert_eq!(bar(&mut d, now), served, "the clock lit as the server lights it");
        assert!(d.pointer(None, now), "and goes out when the pointer leaves");
    }

    #[test]
    fn a_press_on_the_bar_goes_where_it_was_made() {
        let now = Instant::now();
        let mut d = drawing(model(Lit::default(), false), now);
        let rest = bar(&mut d, now);
        let power = d.parts_laid(Part::Bar).hits.iter().find(|h| h.action == Action::OpenPower).cloned().expect("the power button");
        let at = (power.rect.x + power.rect.w / 2.0, power.rect.y + power.rect.h / 2.0);
        d.pointer(Some(at), now);
        assert_eq!(d.click(at, now), None, "to the server, where its bar acts on it");
        assert!(!d.step(now + Duration::from_millis(16)) && !d.release(now), "nothing of the bar goes in");
        d.pointer(None, now);
        assert_eq!(bar(&mut d, now), rest);
    }

    #[test]
    fn the_desktops_buttons_stand_where_the_servers_do_with_one_of_its_own() {
        let (look, now) = (look(), Instant::now());
        let m = model(Lit::default(), false);
        let mut d = drawing(m.clone(), now);
        bar(&mut d, now);
        let desks = |hits: &[Hit]| -> Vec<(Action, RectF)> {
            hits.iter().filter(|h| matches!(h.action, Action::SwitchWorkspace(_))).map(|h| (h.action.clone(), h.rect)).collect()
        };
        let here = desks(&d.parts_laid(Part::Bar).hits);
        assert_eq!(here.len(), 3, "three desktops, the last named by its app");
        assert_eq!(here, desks(&servers_scene(&look, &m, None, 0).hits), "a press on desktop 1 is desktop 1 on the server too");
    }

    #[test]
    fn the_agents_ring_turns_on_this_clock_while_they_work() {
        let (look, t0) = (look(), Instant::now());
        let m = model(Lit::default(), true);
        let mut d = drawing(m.clone(), t0);
        bar(&mut d, t0);
        assert!(!d.step(t0), "between its steps the ring asks for no frame");
        assert!(d.next(t0).is_some_and(|at| at > t0 && at <= t0 + SPIN.1), "a frame at each step while it turns");
        let later = t0 + SPIN.1 * 3;
        d.step(later);
        assert_eq!(bar(&mut d, later), servers(&look, &m, None, (3 * SPIN.0) as u16), "three steps on, as the server's ring");
        d.frame(vec![Model::Bar(Box::new(model(Lit::default(), false)))], &[Slot { part: Part::Bar, at: 0 }], later);
        assert!(!d.step(later + SPIN.1), "idle agents: nothing moves");
        assert_eq!(d.next(later + SPIN.1), None, "and nothing to wake for");
    }

    // T28 (inventory 5): a server whose client asks for `Draws::bar_shift`
    // puts its top bar where it heads at once and says so once
    // (`BarModel::away_to`, `away` there already); the client draws it in
    // to its clock and back with the shell's own `Shift` by `shift::BAR`,
    // on its own clock, frame for frame as the compositor's bar moves.

    const SLOTS: [Slot; 1] = [Slot { part: Part::Bar, at: 0 }];

    /// The bar as a server that settles it sends it: where it heads, there.
    fn heading(gone: bool) -> BarModel {
        let away = if gone { Away::GONE } else { Away::HOME };
        BarModel { away: (away.way, away.alpha), away_to: Some(gone), ..model(Lit::default(), false) }
    }

    /// Whether `away` is on the way, neither home nor gone.
    fn midway(away: Away) -> bool {
        away != Away::HOME && away != Away::GONE
    }

    #[test]
    fn bar_draws_in_like_the_server() {
        use nova_shell_live::shift::{Shift, BAR};
        for motion in [true, false] {
            let look = Look { motion, ..look() };
            let t0 = Instant::now();
            let mut d = Drawing::default();
            d.look(Look { motion, ..self::look() });
            d.frame(vec![Model::Bar(Box::new(heading(false)))], &SLOTS, t0);
            assert_eq!(bar(&mut d, t0), servers_away(&look, &heading(false), Away::HOME), "motion {motion}: home, at rest");
            assert!(!d.step(t0), "motion {motion}: at rest nothing moves");

            // The compositor's own bar, as it moved before: its `Shift` set
            // where it heads and stepped at the instants this side steps.
            let mut server = Shift::new(false);
            server.set(true, &BAR, t0, motion);
            d.frame(vec![Model::Bar(Box::new(heading(true)))], &SLOTS, t0);
            let mut seen_midway = false;
            for ms in [0u64, 16, 48, 96, 160, 400, 1500] {
                let now = t0 + Duration::from_millis(ms);
                let moving = server.tick(now);
                let here = d.step(now);
                let away = server.away();
                seen_midway |= midway(away);
                if midway(away) {
                    assert!(here, "motion {motion}: frames go on while it draws in ({ms} ms)");
                }
                assert_eq!(bar(&mut d, now), servers_away(&look, &heading(true), away), "motion {motion}: drawn in as the server's at {ms} ms ({away:?})");
                if ms == 1500 {
                    assert!(!moving && away == Away::GONE, "the reference rests by then");
                    assert!(!here, "motion {motion}: drawn in, nothing moves");
                }
            }
            assert!(seen_midway, "motion {motion}: the check saw the bar on its way, not only its ends");

            // And back out, from where it is.
            let t1 = t0 + Duration::from_millis(2000);
            server.set(false, &BAR, t1, motion);
            d.frame(vec![Model::Bar(Box::new(heading(false)))], &SLOTS, t1);
            for ms in [0u64, 48, 120, 1500] {
                let now = t1 + Duration::from_millis(ms);
                server.tick(now);
                d.step(now);
                let away = server.away();
                assert_eq!(bar(&mut d, now), servers_away(&look, &heading(false), away), "motion {motion}: back out at {ms} ms ({away:?})");
            }
            assert_eq!(server.away(), Away::HOME);
        }
    }

    #[test]
    fn a_bar_first_heard_drawn_in_is_there_at_once() {
        // A client that comes while the bar is in: nothing to draw in.
        let (look, t0) = (look(), Instant::now());
        let mut d = drawing(heading(true), t0);
        assert_eq!(bar(&mut d, t0), servers_away(&look, &heading(true), Away::GONE));
        assert!(!d.step(t0 + Duration::from_millis(16)), "nothing moves");
        assert_eq!(bar(&mut d, t0 + Duration::from_millis(16)), servers_away(&look, &heading(true), Away::GONE));
    }

    #[test]
    fn an_older_servers_bar_stands_where_its_model_says() {
        // A server that names no target sends the bar where it is on each frame.
        let (look, t0) = (look(), Instant::now());
        let m = BarModel { away: (0.4, 0.6), away_to: None, ..model(Lit::default(), false) };
        let mut d = drawing(m.clone(), t0);
        let away = Away { way: 0.4, alpha: 0.6 };
        assert_eq!(bar(&mut d, t0), servers_away(&look, &m, away), "as it came");
        assert!(!d.step(t0 + Duration::from_millis(16)), "nothing of its own moves");
        assert_eq!(bar(&mut d, t0 + Duration::from_millis(16)), servers_away(&look, &m, away));
    }

    // T28b (obs-w4-c): in NovaOS the bar's ring and the agents' popover's
    // are one ring (`Agents`' one step), so they show one angle. Here too:
    // one `Spin` for both, turning from the server's start once the
    // popover has told it (`spin_event`, `spinning_ms`), and on through
    // the popover closing. The ring turns while the service restarts too,
    // as the compositor's (`Agents::turning`: busy or restarting).

    /// The agents' popover as the server sends it: its rings in run `run`, turned `ms`.
    fn agents_popover(m: &BarModel, run: u32, ms: u32) -> Model {
        use nova_remote_protocol::scene::local::menus::{AgentsModel, AgentsState, MenuModel, MenusModel, PopModel, PopWhich};
        let a = m.agents;
        let service = [AgentsState::Running, AgentsState::Down, AgentsState::Restarting][usize::from(a.service.min(2))];
        let agents = AgentsModel { count: a.count, busy: a.busy, service, sessions: a.sessions, working: a.working, spinning_ms: Some(ms), spin_event: run, ..AgentsModel::default() };
        let pop = PopModel { which: PopWhich::Agents, system: Default::default(), agents, music: None, ring: None, sliding: false, layout: "RU".into() };
        Model::Menus(MenusModel { size: m.output, zone: ZONE, open: vec![MenuModel::Pop(Box::new(pop))] })
    }

    /// The server's own agents' popover for `m`, its rings at `spin`.
    fn servers_popover(look: &Look, m: &BarModel, spin: u16) -> Vec<Prim> {
        let (a, system) = (m.agents, nova_system::SystemState::default());
        let view = AgentsView { count: 2, busy: a.busy, spin, service: service(a.service), sessions: 2, working: a.working as usize, waiting: 0, lent: 0 };
        let pop = nova_shell_ui::PopView { kind: PopKind::Agents, system: &system, agents: nova_shell_ui::AgentsPop { view, confirm: false, error: "" }, music: None, ring: None, sliding: false };
        let scene = nova_shell_ui::build(&ShellInput { layout: "RU", blur: look.blur, pop: Some(pop), ..ShellInput::bare(m.output, ZONE, &look.theme, look.mode, look.solid) }, &mut Mono);
        scene.prims[scene.menus.first().expect("the popover").prims.clone()].to_vec()
    }

    const BOTH: [Slot; 2] = [Slot { part: Part::Bar, at: 0 }, Slot { part: Part::Menus, at: 0 }];

    #[test]
    fn t28b_the_bars_ring_and_the_popovers_show_one_angle() {
        use nova_shell_live::spin::Spin;
        let (look, t0) = (look(), Instant::now());
        let m = model(Lit::default(), true);
        let mut d = drawing(m.clone(), t0);
        bar(&mut d, t0);
        d.step(t0 + Duration::from_millis(100));
        // The popover opens 400 ms on; the server's rings had turned 900 ms
        // by then: here the bar had turned 400, about eight steps behind.
        let t1 = t0 + Duration::from_millis(400);
        d.frame(vec![agents_popover(&m, 1, 900)], &BOTH, t1);
        let server = |now: Instant| {
            let mut s = Spin::turned_ms(900, t1);
            s.step(now);
            s.angle()
        };
        for ms in [0u64, 500, 1000] {
            d.step(t1 + Duration::from_millis(ms));
            d.prims(&mut Mono, &mut |_| None, t1 + Duration::from_millis(ms));
        }
        for ms in [2000u64, 2016, 2050, 2100, 2233, 2500, 3000] {
            let now = t1 + Duration::from_millis(ms);
            assert!(!d.step(now), "between its steps the ring asks for no frame");
            assert!(d.next(now).is_some_and(|at| at > now && at <= now + SPIN.1), "a frame at each step while the rings turn ({ms} ms)");
            let angle = server(now);
            let laid = d.prims(&mut Mono, &mut |_| None, now);
            let of = |part| laid.iter().find(|(p, _)| *p == part).map(|(_, prims)| prims.clone()).unwrap();
            assert_eq!(of(Part::Menus), servers_popover(&look, &m, angle), "{ms} ms after it opened: the popover's rings at the server's step, {angle}°");
            assert_eq!(of(Part::Bar), servers(&look, &m, None, angle), "{ms} ms after it opened: the bar's ring at the popover's angle, {angle}°");
        }
        // The popover closes: the bar's ring goes on, with no jump.
        let t2 = t1 + Duration::from_millis(3000);
        d.frame(vec![Model::Menus(Default::default())], &SLOTS, t2);
        for ms in [16u64, 200, 900] {
            let now = t2 + Duration::from_millis(ms);
            d.step(now);
            assert_eq!(bar(&mut d, now), servers(&look, &m, None, server(now)), "{ms} ms after it closed: on from the same start");
        }
    }

    #[test]
    fn t28b_the_bars_ring_turns_while_the_service_restarts() {
        let (look, t0) = (look(), Instant::now());
        let m = BarModel { agents: Agents { busy: false, service: 2, working: 0, ..model(Lit::default(), false).agents }, ..model(Lit::default(), false) };
        let mut d = drawing(m.clone(), t0);
        assert_eq!(bar(&mut d, t0), servers(&look, &m, None, 0), "restarting, from its first step");
        assert!(!d.step(t0), "between its steps the ring asks for no frame");
        assert!(d.next(t0).is_some_and(|at| at > t0 && at <= t0 + SPIN.1), "a frame at each step while it restarts");
        let later = t0 + SPIN.1 * 3;
        d.step(later);
        assert_eq!(bar(&mut d, later), servers(&look, &m, None, (3 * SPIN.0) as u16), "three steps on, as the server's ring");
        let back = BarModel { agents: Agents { service: 0, ..m.agents }, ..m.clone() };
        d.frame(vec![Model::Bar(Box::new(back))], &SLOTS, later);
        assert!(!d.step(later + SPIN.1), "back: nothing moves");
    }

    // T28c: the bar names the run of its ring and how long it has turned
    // (`bar::Agents::spin_event`, `spinning_ms`), as the agents' popover
    // does: its ring turns from the server's start before the popover
    // opens, keeps that start while the run goes on (told again, opened
    // over), and a new run turns from its own. With less motion the server
    // tells no time, its popover the angle its ring stands at, and the
    // bar's ring stands there too, as NovaOS's one ring does.

    /// The bar of a server that names the run of its ring: agents at work, run `run`, turned `ms`.
    fn told(run: u32, ms: u32) -> BarModel {
        let m = model(Lit::default(), true);
        BarModel { agents: Agents { spin_event: run, spinning_ms: Some(ms), ..m.agents }, ..m }
    }

    /// The angle at `now` of the server's ring that had turned `ms` when told at `at`.
    fn servers_ring(ms: u32, at: Instant, now: Instant) -> u16 {
        let mut s = nova_shell_live::spin::Spin::turned_ms(ms, at);
        s.step(now);
        s.angle()
    }

    /// The agents' popover of a server whose ring the client does not turn: its angle only.
    fn standing_popover(m: &BarModel, spin: u16) -> Model {
        let Model::Menus(mut menus) = agents_popover(m, 0, 0) else { unreachable!() };
        if let Some(nova_remote_protocol::scene::local::menus::MenuModel::Pop(p)) = menus.open.first_mut() {
            (p.agents.spin, p.agents.spinning_ms, p.agents.spin_event) = (spin, None, 0);
        }
        Model::Menus(menus)
    }

    /// The bar's and the menus' prims laid out at `now`.
    fn both(d: &mut Drawing, now: Instant) -> (Vec<Prim>, Vec<Prim>) {
        let laid = d.prims(&mut Mono, &mut |_| None, now);
        let of = |part| laid.iter().find(|(p, _)| *p == part).map(|(_, prims)| prims.clone()).expect("the part laid out");
        (of(Part::Bar), of(Part::Menus))
    }

    #[test]
    fn t28c_the_bars_ring_turns_from_the_servers_start_before_the_popover_opens() {
        let (look, t0) = (look(), Instant::now());
        let m = told(1, 900);
        let mut d = drawing(m.clone(), t0);
        let first = servers_ring(900, t0, t0);
        assert_ne!(first, 0, "the check starts off the ring's first step");
        assert_eq!(bar(&mut d, t0), servers(&look, &m, None, first), "at once at the server's step, 900 ms on: {first}°");
        for ms in [16u64, 50, 100, 233, 500, 1000, 2000] {
            let now = t0 + Duration::from_millis(ms);
            assert!(!d.step(now), "between its steps the ring asks for no frame");
            assert!(d.next(now).is_some_and(|at| at > now && at <= now + SPIN.1), "a frame at each step while it turns ({ms} ms)");
            let angle = servers_ring(900, t0, now);
            assert_eq!(bar(&mut d, now), servers(&look, &m, None, angle), "{ms} ms after it was told: the server's step, {angle}°");
        }
    }

    #[test]
    fn t28c_the_bar_told_again_in_its_run_does_not_jump_and_a_new_run_turns_from_its_start() {
        let (look, t0) = (look(), Instant::now());
        let mut d = drawing(told(1, 900), t0);
        bar(&mut d, t0);
        // 500 ms on the power menu lights the bar: it comes again in the
        // same run, its time 40 ms off what this clock has it by then.
        let t1 = t0 + Duration::from_millis(500);
        d.step(t1);
        let again = BarModel { lit: Lit { power: true, ..Lit::default() }, ..told(1, 1_440) };
        d.frame(vec![Model::Bar(Box::new(again.clone()))], &SLOTS, t1);
        let mut apart = false;
        for ms in (0..400u64).step_by(16) {
            let now = t1 + Duration::from_millis(ms);
            d.step(now);
            let angle = servers_ring(900, t0, now);
            apart |= angle != servers_ring(1_440, t1, now);
            assert_eq!(bar(&mut d, now), servers(&look, &again, None, angle), "{ms} ms after it came again: on from the run's start, {angle}°");
        }
        assert!(apart, "the check saw a step where a ring started anew shows another angle");
        // The ring started again on the server: a new run, from its own start.
        let t2 = t1 + Duration::from_millis(1_000);
        let new = told(2, 30);
        d.frame(vec![Model::Bar(Box::new(new.clone()))], &SLOTS, t2);
        for ms in [0u64, 16, 50, 100, 300] {
            let now = t2 + Duration::from_millis(ms);
            d.step(now);
            let angle = servers_ring(30, t2, now);
            assert_eq!(bar(&mut d, now), servers(&look, &new, None, angle), "{ms} ms into the new run: {angle}°");
        }
        let t3 = t2 + Duration::from_millis(400);
        d.frame(vec![Model::Bar(Box::new(model(Lit::default(), false)))], &SLOTS, t3);
        assert!(!d.step(t3 + SPIN.1), "idle agents: nothing moves");
    }

    #[test]
    fn t28c_the_popover_opening_in_the_bars_run_keeps_the_rings_start() {
        let (look, t0) = (look(), Instant::now());
        let m = told(1, 900);
        let mut d = drawing(m.clone(), t0);
        bar(&mut d, t0);
        // The popover opens 400 ms on, in the same run, its time 40 ms off
        // what the bar's start has by then.
        let t1 = t0 + Duration::from_millis(400);
        d.step(t1);
        d.frame(vec![agents_popover(&m, 1, 1_340)], &BOTH, t1);
        // It opens on its spring; looked at once it rests.
        for ms in [0u64, 500, 1000, 1500] {
            d.step(t1 + Duration::from_millis(ms));
            both(&mut d, t1 + Duration::from_millis(ms));
        }
        let mut apart = false;
        for ms in (2000..2600u64).step_by(16) {
            let now = t1 + Duration::from_millis(ms);
            d.step(now);
            let angle = servers_ring(900, t0, now);
            apart |= angle != servers_ring(1_340, t1, now);
            let (bar, menus) = both(&mut d, now);
            assert_eq!(bar, servers(&look, &m, None, angle), "{ms} ms after it opened: the bar's ring on from the run's start, {angle}°");
            assert_eq!(menus, servers_popover(&look, &m, angle), "{ms} ms after it opened: the popover's rings at the bar's angle, {angle}°");
        }
        assert!(apart, "the check saw a step where a ring started anew shows another angle");
    }

    #[test]
    fn t28c_with_less_motion_the_bars_ring_stands_at_the_popovers_angle() {
        let look = Look { motion: false, ..look() };
        let t0 = Instant::now();
        let m = model(Lit::default(), true);
        let mut d = Drawing::default();
        d.look(Look { motion: false, ..self::look() });
        d.frame(vec![Model::Bar(Box::new(m.clone()))], &SLOTS, t0);
        bar(&mut d, t0);
        let t1 = t0 + Duration::from_millis(700);
        d.step(t1);
        d.frame(vec![standing_popover(&m, 120)], &BOTH, t1);
        // It opens, a dissolve with less motion.
        for ms in [0u64, 16, 100, 300] {
            d.step(t1 + Duration::from_millis(ms));
            both(&mut d, t1 + Duration::from_millis(ms));
        }
        for ms in [500u64, 516, 1000, 1500, 3000] {
            let now = t1 + Duration::from_millis(ms);
            d.step(now);
            let (bar, menus) = both(&mut d, now);
            assert_eq!(menus, servers_popover(&look, &m, 120), "{ms} ms after it opened: the popover's rings where the server's stand");
            assert_eq!(bar, servers(&look, &m, None, 120), "{ms} ms after it opened: the bar's ring at the popover's angle");
        }
    }

    // Audit 6 of «Remote Navision» (as T54b for the orb): the Mac steps its
    // parts before it draws them, so the bar learns that «Меньше движения»
    // is off from the look the server sent, not from its first layout:
    // before the bar is first drawn, its ring turns while the agents work
    // and it moves where the server's heads, as NovaOS's do.
    #[test]
    fn before_it_is_first_drawn_the_bar_moves_as_the_look_says() {
        let t0 = Instant::now();
        let mut d = Drawing::default();
        d.look(look());
        d.frame(vec![Model::Bar(Box::new(model(Lit::default(), true)))], &SLOTS, t0);
        assert!(!d.step(t0 + Duration::from_millis(16)), "between its steps the ring asks for no frame");
        assert!(d.next(t0 + Duration::from_millis(16)).is_some_and(|at| at > t0 + Duration::from_millis(16) && at <= t0 + Duration::from_millis(16) + SPIN.1), "the agents work: its ring turns from the first step, a frame at each");

        let mut d = Drawing::default();
        d.look(look());
        d.frame(vec![Model::Bar(Box::new(heading(false)))], &SLOTS, t0);
        d.frame(vec![Model::Bar(Box::new(heading(true)))], &SLOTS, t0);
        assert!(d.step(t0 + Duration::from_millis(16)), "it draws in, not jumps there: frames are asked for");
    }
}
