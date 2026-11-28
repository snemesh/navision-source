// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The top bar, for a client that draws it itself: where the shell put it
//! in a screen's scene and what it shows, turned from the shell's own
//! views ([`BarNow`]) into the wire's; the pointer's light and the agents'
//! ring are the client's. Its pictures (app icons, tray, pins, covers) go
//! as blobs ([`PartNow::pictures`]).

use super::port::{owned, BarNow, Shell};
use super::PartNow;
use nova_core::OutputId;
use nova_paint::Bitmap;
use nova_remote_protocol::scene::local::bar::{Agents, BarModel, Lit, Music, Pin, TrayIcon};
use nova_remote_protocol::scene::local::{AppLook, Model};
use nova_shell_ui::{AgentsService, Away, BarLit, PinDrop, PopKind, Scene};

/// The bar of `output`'s `scene`, while it is drawn there.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let span = scene.parts.bar.clone()?;
    let (screen, zone) = shell.place(output);
    // The ring's run and time, the agents' popover's too; with less motion none.
    let (model, pictures) = model(&shell.bar(output), shell.spinning(), screen, zone, scene.parts.bar_lit);
    Some(PartNow { span, model: Model::Bar(Box::new(model)), pictures })
}

/// Whether a client that has `kept` has `now` too: the bar told again in
/// the same run of its ring is the same to it, however long the ring has
/// turned by now, as it turns it on its own clock (`menus::same`).
pub(super) fn same(kept: &BarModel, now: &BarModel) -> bool {
    let (k, n) = (&kept.agents, &now.agents);
    if n.spin_event == k.spin_event && n.spinning_ms.is_some() && k.spinning_ms.is_some() {
        let mut now = now.clone();
        now.agents.spinning_ms = k.spinning_ms;
        return now == *kept;
    }
    now == kept
}

/// The wire's bar of `now`, and the pixels of its pictures in order;
/// `spinning`: which run of the agents' ring this is and how long it has
/// turned, for a client that turns it on its own clock (`Draws::spin`).
fn model(
    now: &BarNow,
    spinning: Option<(u32, std::time::Duration)>,
    screen: nova_anim::RectF,
    zone: nova_anim::RectF,
    lit: BarLit,
) -> (BarModel, Vec<Option<Bitmap>>) {
    let mut pictures: Vec<Option<Bitmap>> = now.looks.iter().map(|l| l.icon.clone()).collect();
    pictures.extend(now.tray.iter().map(|t| t.icon.clone()));
    pictures.extend(now.pins.iter().map(|p| p.icon.clone()));
    if let Some(m) = &now.music {
        pictures.push(owned(m.cover));
        pictures.push(owned(m.thumb));
    }
    let a = now.agents;
    let model = BarModel {
        output: (screen.w, screen.h),
        zone: nova_anim::RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h),
        workspaces: now.workspaces as u32,
        active_workspace: now.active_workspace as u32,
        own_desks: now.own_desks.iter().map(|(k, app)| (*k as u32, app.clone())).collect(),
        game: (now.game.installed, now.game.on, now.game.shown),
        focused: now.windows.iter().rev().find(|w| w.focused).map(|w| (w.app_id.clone(), w.title.clone())),
        looks: now.looks.iter().map(|l| AppLook { app_id: l.app_id.clone(), name: l.name.clone(), icon: None }).collect(),
        clock: now.clock.clone(),
        date: now.date.clone(),
        layout: now.layout.to_string(),
        agents: Agents {
            count: a.count as u32,
            busy: a.busy,
            service: match a.service {
                AgentsService::Running => 0,
                AgentsService::Down => 1,
                AgentsService::Restarting => 2,
            },
            sessions: a.sessions as u32,
            working: a.working as u32,
            waiting: a.waiting as u32,
            spinning_ms: spinning.map(|(_, d)| u32::try_from(d.as_millis()).unwrap_or(u32::MAX)),
            spin_event: spinning.map_or(0, |(run, _)| run),
        },
        tray: now.tray.iter().map(|t| TrayIcon { id: t.id, name: t.name.clone(), icon: None }).collect(),
        pins: now.pins.iter().map(|p| Pin { name: p.name.clone(), desk: p.desk as u32, live: p.live, icon: None }).collect(),
        pin_drop: match now.pin_drop {
            PinDrop::None => 0,
            PinDrop::Offered => 1,
            PinDrop::Over => 2,
        },
        music: now.music.as_ref().map(|m| Music {
            player: m.player.clone(),
            players: m.players.to_vec(),
            volume: m.volume,
            cover: None,
            thumb: None,
            open: m.open,
        }),
        lit: Lit {
            pop: lit.pop.map(|k| match k {
                PopKind::Agents => 0,
                PopKind::Wifi => 1,
                PopKind::Sound => 2,
                PopKind::Music => 3,
            }),
            power: lit.power,
            window_menu: lit.window_menu,
            control: lit.control,
            command: lit.command,
            tray: lit.tray,
            pin: lit.pin.map(|p| p as u32),
        },
        dev_build: now.dev_build,
        recording: now.recording,
        away: (now.away.way, now.away.alpha),
        // At rest it names where it is: a client that draws it in itself
        // goes there on its own clock (`chrome/dock_bar` settles ours for it).
        away_to: [(Away::HOME, false), (Away::GONE, true)].into_iter().find(|(at, _)| *at == now.away).map(|(_, gone)| gone),
        focus: now.focus,
    };
    (model, pictures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;
    use nova_shell_ui::{AgentsView, Away, GameView, PinView, TrayIcon as ShellTray};

    #[test]
    fn the_bar_goes_as_the_shell_has_it_its_pictures_named_in_order() {
        let icon = Bitmap::new(1, 1, vec![9, 9, 9, 9]);
        let now = BarNow {
            windows: vec![],
            workspaces: 4,
            active_workspace: 2,
            own_desks: vec![(3, "nova-monitor".into())],
            game: GameView { installed: true, on: true, shown: true },
            looks: &[],
            clock: "14:20".into(),
            date: "вс 1 нояб.".into(),
            layout: "EN",
            agents: AgentsView { count: 3, busy: true, spin: 48, service: AgentsService::Restarting, sessions: 3, working: 1, waiting: 2, lent: 0 },
            tray: vec![ShellTray { id: 5, icon: Some(icon.clone()), name: "Telegram".into() }],
            pins: vec![PinView { icon: None, name: "Chrome".into(), desk: 1, live: false }],
            pin_drop: PinDrop::Over,
            music: None,
            dev_build: false,
            recording: Some(12),
            away: Away::HOME,
            focus: Some(nova_shell_ui::FocusMode::Work),
        };
        let screen = RectF::new(1280.0, 0.0, 1280.0, 800.0);
        let lit = BarLit { pop: Some(PopKind::Sound), pin: Some(0), ..BarLit::default() };
        let (m, pictures) = model(&now, None, screen, RectF::new(1280.0, 32.0, 1280.0, 768.0), lit);
        assert_eq!(m.zone, RectF::new(0.0, 32.0, 1280.0, 768.0), "in the screen's own points");
        assert_eq!((m.workspaces, m.active_workspace, m.game, m.pin_drop, m.recording), (4, 2, (true, true, true), 2, Some(12)));
        assert_eq!(m.own_desks, [(3, "nova-monitor".to_owned())], "the desktop named by its app");
        assert_eq!(m.focus, Some(nova_shell_ui::FocusMode::Work), "Фокус goes to the client's bar");
        assert_eq!(m.agents, Agents { count: 3, busy: true, service: 2, sessions: 3, working: 1, waiting: 2, ..Agents::default() }, "no spin: the client turns it");
        assert_eq!((m.lit.pop, m.lit.pin), (Some(2), Some(0)));
        assert_eq!(pictures, vec![Some(icon), None], "the tray's icon, then the pin's (none)");
    }

    // T28 (inventory 5): for a client that draws the bar in itself
    // (`Draws::bar_shift`) the compositor settles its bar where it heads
    // (`chrome/dock_bar`); the model says where that is (`away_to`) and
    // stays the same while the client draws it in on its own clock.

    /// The bar's views with nothing in it but where it is on its way.
    fn bar_now(away: Away) -> BarNow<'static> {
        BarNow {
            windows: vec![],
            workspaces: 2,
            active_workspace: 0,
            own_desks: vec![],
            game: GameView::default(),
            looks: &[],
            clock: "14:20".into(),
            date: "вс 1 нояб.".into(),
            layout: "EN",
            agents: AgentsView::default(),
            tray: vec![],
            pins: vec![],
            pin_drop: PinDrop::None,
            music: None,
            dev_build: false,
            recording: None,
            away,
            focus: None,
        }
    }

    #[test]
    fn bar_model_sends_target_once() {
        use nova_shell_live::shift::{Shift, BAR};
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let screen = RectF::new(0.0, 0.0, 1280.0, 800.0);
        let zone = RectF::new(0.0, 32.0, 1280.0, 768.0);
        for gone in [true, false] {
            // The compositor's bar for such a client: set where it heads, settled.
            let mut bar = Shift::new(!gone);
            bar.set(gone, &BAR, t0, true);
            bar.settle();
            let models: Vec<BarModel> = (0..20u32)
                .map(|i| {
                    bar.tick(t0 + Duration::from_millis(16) * i);
                    model(&bar_now(bar.away()), None, screen, zone, BarLit::default()).0
                })
                .collect();
            let there = if gone { Away::GONE } else { Away::HOME };
            assert_eq!(models[0].away, (there.way, there.alpha), "gone {gone}: where it heads, there already");
            assert_eq!(models[0].away_to, Some(gone), "gone {gone}: the model says where the bar heads (BarModel::away_to)");
            assert!(models.windows(2).all(|w| w[0] == w[1]), "gone {gone}: the same model on every frame: it goes once");
        }
    }

    // T28c: the bar names the run of the agents' ring and how long it has
    // turned, as the agents' popover does (`menus::agents`), so that the
    // client's ring turns from ours before the popover opens.

    #[test]
    fn t28c_the_bar_names_the_run_of_its_ring() {
        use std::time::Duration;
        let screen = RectF::new(0.0, 0.0, 1280.0, 800.0);
        let zone = RectF::new(0.0, 32.0, 1280.0, 768.0);
        let now = BarNow { agents: AgentsView { count: 2, busy: true, spin: 48, sessions: 2, working: 1, ..AgentsView::default() }, ..bar_now(Away::HOME) };
        let told = model(&now, Some((3, Duration::from_millis(1_250))), screen, zone, BarLit::default()).0;
        assert_eq!((told.agents.spin_event, told.agents.spinning_ms), (3, Some(1_250)), "bar::Agents: the run, and the ms its ring has turned");
        assert_eq!((told.agents.count, told.agents.busy, told.agents.working), (2, true, 1), "and the agents as before");
        let still = model(&now, None, screen, zone, BarLit::default()).0;
        assert_eq!((still.agents.spin_event, still.agents.spinning_ms), (0, None), "a ring the client does not turn: no run, no time");
        let long = model(&now, Some((1, Duration::from_secs(10_000_000))), screen, zone, BarLit::default()).0;
        assert_eq!(long.agents.spinning_ms, Some(u32::MAX), "turned longer than the wire says: the most it says");
    }

    // T28d: the bar reads its ring from the one place the popover reads it
    // too (`Shell::spinning`), and does not build the menus' whole model
    // (power, layouts, system, music, tray, windows) on every frame for it.

    /// A shell with a bar and a ring, that counts what asks for the menus.
    struct Ringing {
        ring: Option<(u32, std::time::Duration)>,
        menus: std::cell::Cell<usize>,
    }

    impl Shell for Ringing {
        fn place(&self, _: OutputId) -> (RectF, RectF) {
            (RectF::new(0.0, 0.0, 1280.0, 800.0), RectF::new(0.0, 32.0, 1280.0, 768.0))
        }
        fn toast(&self) -> Option<&nova_shell_live::Toast> {
            unimplemented!("the bar reads no toast")
        }
        fn bar(&self, _: OutputId) -> BarNow<'_> {
            BarNow { agents: AgentsView { count: 2, busy: true, spin: 48, sessions: 2, working: 1, ..AgentsView::default() }, ..bar_now(Away::HOME) }
        }
        fn menus(&self, _: OutputId) -> super::super::port::MenusNow<'_> {
            self.menus.set(self.menus.get() + 1);
            panic!("the bar built the menus' model");
        }
        fn spinning(&self) -> Option<(u32, std::time::Duration)> {
            self.ring
        }
        fn control(&self, _: OutputId) -> Option<super::super::port::ControlNow<'_>> {
            unimplemented!("the bar reads no control centre")
        }
        fn command(&self, _: OutputId) -> super::super::port::CommandNow<'_> {
            unimplemented!("the bar reads no command bar")
        }
        fn hud(&self, _: OutputId) -> Option<super::super::port::HudNow> {
            unimplemented!("the bar reads no indicator")
        }
        fn windows(&self, _: OutputId) -> Option<super::super::port::WindowsNow> {
            unimplemented!("the bar reads no windows' part")
        }
        fn notice(&self, _: OutputId) -> Option<super::super::port::NoticeNow> {
            unimplemented!("the bar reads no banner")
        }
        fn shot(&self, _: OutputId, _: &mut dyn FnMut(&super::super::port::ShotNow<'_>)) {
            unimplemented!("the bar reads no screenshot")
        }
        fn password(&self) -> Option<super::super::port::PasswordNow<'_>> {
            unimplemented!("the bar reads no password window")
        }
        fn lock(&self, _: OutputId, _: &mut dyn FnMut(&super::super::port::LockNow<'_>)) {
            unimplemented!("the bar reads no lock screen")
        }
        fn orb(&self, _: OutputId) -> super::super::port::OrbNow<'_> {
            unimplemented!("the bar reads no orb")
        }
    }

    #[test]
    fn t28d_the_bar_takes_its_ring_from_spinning_not_the_menus() {
        use std::time::Duration;
        let scene = Scene { parts: nova_shell_ui::Parts { bar: Some(0..0), ..nova_shell_ui::Parts::default() }, ..Scene::default() };
        for ring in [Some((3, Duration::from_millis(1_250))), None] {
            let shell = Ringing { ring, menus: std::cell::Cell::new(0) };
            let told = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gather(&shell, OutputId(1), &scene)));
            assert_eq!(shell.menus.get(), 0, "ring {ring:?}: bar::gather built the menus' whole model for its ring; it reads Shell::spinning");
            let part = told.expect("the bar gathered").expect("the scene draws the bar");
            let Model::Bar(m) = part.model else { panic!("the bar's part is a bar") };
            let want = ring.map_or((0, None), |(run, d)| (run, Some(d.as_millis() as u32)));
            assert_eq!((m.agents.spin_event, m.agents.spinning_ms), want, "the run and time of the ring are Shell::spinning's");
            assert_eq!((m.agents.count, m.agents.busy, m.agents.working), (2, true, 1), "and the agents as the bar has them");
        }
    }
}
