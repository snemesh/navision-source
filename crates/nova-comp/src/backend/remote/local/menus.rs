// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menus and popovers a client draws itself (`Part::Menus`,
//! `nova_remote_protocol::scene::local::menus`): where the shell drew them
//! in a screen's scene, from where closed ones fade to the end of the last
//! open one, and what each open one shows, turned from the shell's views
//! of them (what `render.rs` lays the menus out from) into the wire's
//! owned models.

use super::port::Shell;
use super::PartNow;
use nova_anim::RectF;
use nova_apps::{base_app_id, DockEntry};
use nova_core::OutputId;
use nova_paint::Bitmap;
use nova_remote_protocol::scene::local::menus::{
    AgentsModel, AgentsState, MenuModel, MenuWindow, MenusModel, MusicModel, PopModel, PopWhich, PowerModel, PowerPick, TrayModel, WindowModel,
};
use nova_remote_protocol::scene::local::{AppLook, Model};
use nova_shell_ui::{
    AgentsPop, AgentsService, MenuDrawn, MenuKind, MusicView, PopKind, PopView, PowerAction, PowerView, Scene, TrayMenuView, WinInfo, WindowMenuView,
};

/// What an open menu shows, and the pixels of its pictures in the order
/// [`MenusModel::pictures_mut`] names them.
type Shows<'a> = (MenuModel, Vec<Option<&'a Bitmap>>);

/// The menus of `output`'s `scene`, from the views the scene was laid out with.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let (screen, zone) = shell.place(output);
    let zone = RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h);
    let size = (screen.w, screen.h);
    let now = shell.menus(output);
    let model = |kind: MenuKind| -> Option<Shows> {
        Some(match kind {
            MenuKind::Power => (power(now.power.as_ref()?), Vec::new()),
            MenuKind::Window => {
                let view = now.window_menu.as_ref()?;
                let window = view.window.and_then(|id| now.windows.iter().find(|w| w.id == id));
                window_menu(view, window, (now.workspaces, now.active_workspace), now.looks)
            }
            MenuKind::Pop => {
                let (kind, ring) = now.pop?;
                let music = now.music;
                let view = PopView { kind, system: &now.system, agents: now.agents, music, ring, sliding: now.sliding };
                (pop(&view, now.layout, now.spinning), music_pictures(music.as_ref()))
            }
            MenuKind::Tray => {
                let view = now.tray.as_ref()?;
                let at = view.pin.map_or(nova_shell_ui::Action::Tray(view.item), nova_shell_ui::Action::Pin);
                let anchor = scene.hits.iter().find(|h| h.action == at).map(|h| h.rect);
                (tray_menu(view, anchor), Vec::new())
            }
        })
    };
    let leaving_at = scene.parts.leaving.unwrap_or(scene.prims.len());
    Some(menus(leaving_at, (size, zone), &scene.menus, model))
}

/// The menus one after another from `leaving_at`, where closed ones fade,
/// as the shell draws them, each with what `model` says it shows. One
/// after a panel between (the control centre over a popover) stays in the
/// frame, as does one `model` knows nothing of. With none open the span
/// is empty and still comes: the client lets the last one go there.
fn menus<'a>(leaving_at: usize, (size, zone): ((f32, f32), RectF), drawn: &[MenuDrawn], model: impl Fn(MenuKind) -> Option<Shows<'a>>) -> PartNow {
    let mut open = Vec::new();
    let mut pictures = Vec::new();
    let mut end = leaving_at;
    for d in drawn {
        let Some((shows, pixels)) = model(d.kind).filter(|_| d.prims.start == end) else { break };
        end = d.prims.end;
        open.push(shows);
        pictures.extend(pixels.into_iter().map(|p| p.cloned()));
    }
    PartNow { span: leaving_at..end, model: Model::Menus(MenusModel { size, zone, open }), pictures }
}

/// The power menu's model.
fn power(v: &PowerView) -> MenuModel {
    MenuModel::Power(PowerModel {
        name: v.name.into(),
        account: v.account.into(),
        can_restart: v.can_restart,
        confirm: v.confirm.map(|a| match a {
            PowerAction::RestartShell => PowerPick::RestartShell,
            PowerAction::RestartWhenIdle => PowerPick::RestartWhenIdle,
            PowerAction::ExitToConsole => PowerPick::ExitToConsole,
            PowerAction::Reboot => PowerPick::Reboot,
            PowerAction::PowerOff => PowerPick::PowerOff,
        }),
        error: v.error.into(),
        pending: v.pending.map(|n| n as u32),
        working: v.working as u32,
        local_claude: v.local_claude as u32,
        reopen: v.reopen.to_vec(),
    })
}

/// The window menu's model, with the window it is about (`window`), the
/// desktops, and the running apps' looks its head may wear the icon of;
/// the looks' pictures, in their order.
fn window_menu<'a>(
    v: &WindowMenuView,
    window: Option<&WinInfo>,
    desks: (usize, usize),
    looks: &'a [nova_shell_ui::AppLook],
) -> Shows<'a> {
    let app = window.map(|w| w.app_id.as_str());
    let entry = app.and_then(|id| DockEntry::ALL.into_iter().find(|e| e.claims(id)));
    let wears = |l: &&nova_shell_ui::AppLook| {
        app.is_some_and(|id| l.app_id == id || l.app_id == base_app_id(id)) || entry.is_some_and(|e| e.app_ids().contains(&l.app_id.as_str()))
    };
    let looks: Vec<&nova_shell_ui::AppLook> = looks.iter().filter(wears).collect();
    let model = WindowModel {
        window: window.map(|w| MenuWindow { id: w.id, title: w.title.clone(), app_id: w.app_id.clone(), maximized: w.maximized }),
        looks: looks.iter().map(|l| AppLook { app_id: l.app_id.clone(), name: l.name.clone(), icon: None }).collect(),
        tile_keys: v.tile_keys.into(),
        ask_keys: v.ask_keys.into(),
        layout: v.layout.into(),
        tiled: v.tiled,
        pinned: v.pinned,
        workspaces: desks.0 as u32,
        active_workspace: desks.1 as u32,
    };
    (MenuModel::Window(model), looks.iter().map(|l| l.icon.as_ref()).collect())
}

/// A popover's model, with the keyboard layout the bar shows (the music's
/// popover lies after it) and how long the agents' rings have turned
/// and which run of the agents' rings this is and how long they have
/// turned (`spinning`, the agents' popover's only); its pictures are [`music_pictures`].
fn pop(v: &PopView, layout: &str, spinning: Option<(u32, std::time::Duration)>) -> MenuModel {
    let which = match v.kind {
        PopKind::Agents => PopWhich::Agents,
        PopKind::Wifi => PopWhich::Wifi,
        PopKind::Sound => PopWhich::Sound,
        PopKind::Music => PopWhich::Music,
    };
    // Only what a popover shows of the system: a battery's charge must not send it anew.
    let system = nova_system::SystemState { wifi: v.system.wifi.clone(), sound: v.system.sound.clone(), ..Default::default() };
    MenuModel::Pop(Box::new(PopModel {
        which,
        system,
        agents: agents(&v.agents, spinning.filter(|_| which == PopWhich::Agents)),
        music: v.music.as_ref().map(music),
        ring: v.ring.map(|r| r as u32),
        sliding: v.sliding,
        layout: layout.into(),
    }))
}

/// Whether a client that has `kept` has `now` too: the agents' popover
/// told again in the same run of its rings is the same to it, however long
/// they have turned by now and whatever our angle, as it turns them on its
/// own clock.
pub(super) fn same(kept: &Model, now: &Model) -> bool {
    let (Model::Menus(k), Model::Menus(n)) = (kept, now) else { return kept == now };
    let mut n = n.clone();
    for (n, k) in n.open.iter_mut().zip(&k.open) {
        if let (MenuModel::Pop(n), MenuModel::Pop(k)) = (n, k) {
            let (n, k) = (&mut n.agents, &k.agents);
            if n.spin_event == k.spin_event && n.spinning_ms.is_some() && k.spinning_ms.is_some() {
                (n.spinning_ms, n.spin) = (k.spinning_ms, k.spin);
            }
        }
    }
    n == *k
}

/// The pictures of a popover with `music`.
fn music_pictures<'a>(music: Option<&MusicView<'a>>) -> Vec<Option<&'a Bitmap>> {
    music.map_or(Vec::new(), |m| vec![m.cover, m.thumb])
}

/// The agents' popover's model; `spinning`: which run of its rings this is
/// and how long they have turned, for a client that turns them on its own
/// clock (`Draws::spin`).
fn agents(a: &AgentsPop, spinning: Option<(u32, std::time::Duration)>) -> AgentsModel {
    let v = a.view;
    AgentsModel {
        count: v.count as u32,
        busy: v.busy,
        spin: v.spin,
        service: match v.service {
            AgentsService::Running => AgentsState::Running,
            AgentsService::Down => AgentsState::Down,
            AgentsService::Restarting => AgentsState::Restarting,
        },
        sessions: v.sessions as u32,
        working: v.working as u32,
        waiting: v.waiting as u32,
        confirm: a.confirm,
        error: a.error.into(),
        spinning_ms: spinning.map(|(_, d)| u32::try_from(d.as_millis()).unwrap_or(u32::MAX)),
        spin_event: spinning.map_or(0, |(run, _)| run),
    }
}

fn music(m: &MusicView) -> MusicModel {
    MusicModel { player: m.player.clone(), players: m.players.to_vec(), position: m.position, volume: m.volume, cover: None, thumb: None, open: m.open }
}

/// A tray menu's model, hanging from `anchor`, the icon's (or pin's) place in the bar.
fn tray_menu(v: &TrayMenuView, anchor: Option<RectF>) -> MenuModel {
    MenuModel::Tray(TrayModel { item: v.item, pin: v.pin.map(|p| p as u32), menu: v.menu.clone(), open: v.open.to_vec(), anchor })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn power_model(error: &str) -> MenuModel {
        power(&PowerView { name: "владелец", error, confirm: Some(PowerAction::Reboot), ..PowerView::default() })
    }

    fn drawn(kind: MenuKind, prims: std::ops::Range<usize>) -> MenuDrawn {
        MenuDrawn { kind, prims, origin: (0.0, 0.0) }
    }

    #[test]
    fn the_menus_after_one_another_from_where_closed_ones_fade_are_the_part() {
        let zone = ((800.0, 600.0), RectF::new(0.0, 0.0, 800.0, 600.0));
        let shown = |kind| match kind {
            MenuKind::Power => Some((power_model(""), Vec::new())),
            MenuKind::Tray => None,
            _ => Some((power_model("другое"), Vec::new())),
        };
        let part = menus(12, zone, &[drawn(MenuKind::Power, 12..40), drawn(MenuKind::Pop, 40..55)], shown);
        assert_eq!(part.span, 12..55);
        let Model::Menus(m) = &part.model else { panic!("the menus") };
        assert_eq!(m.open.len(), 2);
        assert!(matches!(&m.open[0], MenuModel::Power(p) if p.confirm == Some(PowerPick::Reboot)));
        let apart = menus(12, zone, &[drawn(MenuKind::Power, 12..40), drawn(MenuKind::Pop, 44..55)], shown);
        assert_eq!(apart.span, 12..40, "one after a panel between stays in the frame");
        let unknown = menus(12, zone, &[drawn(MenuKind::Tray, 12..20), drawn(MenuKind::Power, 20..30)], shown);
        assert_eq!(unknown.span, 12..12, "one with no view stays in the frame, and those over it");
        let none = menus(70, zone, &[], shown);
        assert_eq!(none.span, 70..70, "none open: an empty span, for the client to let the last one go");
        assert!(matches!(none.model, Model::Menus(MenusModel { ref open, .. }) if open.is_empty()));
    }

    #[test]
    fn a_window_menus_head_wears_its_apps_icon() {
        let looks = [nova_shell_ui::AppLook { app_id: "org.example.Tool".into(), name: "Tool".into(), icon: Some(Bitmap::new(1, 1, vec![1, 2, 3, 4])) }];
        let none = RectF::new(0.0, 0.0, 0.0, 0.0);
        let w = WinInfo {
            id: nova_core::WindowId(5),
            frame: none,
            title: "Окно".into(),
            app_id: "org.example.Tool".into(),
            focused: true,
            maximized: false,
            fullscreen: false,
            decorated: true,
            strip: None,
            clear: false,
            shadow: true,
            input: none,
            dialog: false,
            alpha: 1.0,
            shade: 0.0,
            scale: 1.0,
            lit: 1.0,
            picture: false,
            spark: None,
            tabs: Vec::new(),
            tab_drop: None,
        };
        let view = WindowMenuView { window: Some(w.id), tile_keys: "", ask_keys: "", layout: "columns", tiled: false, pinned: false };
        let part = menus(3, ((1.0, 1.0), none), &[drawn(MenuKind::Window, 3..9)], |_| Some(window_menu(&view, Some(&w), (2, 0), &looks)));
        let Model::Menus(m) = &part.model else { panic!("the menus") };
        let MenuModel::Window(wm) = &m.open[0] else { panic!("a window menu") };
        assert_eq!(wm.looks.len(), 1, "the app's look");
        assert_eq!(part.pictures, [looks[0].icon.clone()], "its icon's pixels, for the server to name");
    }

    // T28 (inventory 7): a client that turns the popover's rings itself
    // (`Draws::spin`) is told how long they have turned, not the angle.
    #[test]
    fn the_agents_popover_says_how_long_its_rings_turned() {
        use nova_shell_ui::AgentsView;
        use std::time::Duration;
        let pop = AgentsPop { view: AgentsView { service: AgentsService::Restarting, spin: 48, ..AgentsView::default() }, ..AgentsPop::default() };
        let told = agents(&pop, Some((1, Duration::from_millis(1_250))));
        assert_eq!(told.spinning_ms, Some(1_250), "AgentsModel::spinning_ms: ms its rings have turned");
        assert_eq!(told.service, AgentsState::Restarting);
        let still = agents(&pop, None);
        assert_eq!((still.spinning_ms, still.spin), (None, 48), "a client that turns no ring of its own: the angle only, as before");
    }

    // T28b (obs-w4-c): the popover names the run of its rings beside how
    // long they have turned, so that sent again in the same run it is the
    // same model (`local/mod.rs` sends it once a run).
    #[test]
    fn t28b_the_agents_popover_names_the_run_of_its_rings() {
        use nova_shell_ui::AgentsView;
        use std::time::Duration;
        let pop = AgentsPop { view: AgentsView { busy: true, working: 1, spin: 48, ..AgentsView::default() }, ..AgentsPop::default() };
        let told = agents(&pop, Some((3, Duration::from_millis(1_250))));
        assert_eq!((told.spin_event, told.spinning_ms), (3, Some(1_250)), "AgentsModel::spin_event: the run, and how long it has turned");
        let still = agents(&pop, None);
        assert_eq!((still.spin_event, still.spinning_ms, still.spin), (0, None, 48), "a ring the client does not turn: no run, the angle");
    }
}
