// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's menus and popovers, drawn by the client ([`super::Part::Menus`]):
//! the power menu, the window menu under the app's name, the left pill's
//! popovers and a tray icon's menu. The server keeps what they show (their
//! items, what is checked, the networks, the music) and sends it as a
//! model when it changes; the client lays each out with the shell's own
//! code (`nova_shell_ui::build_menu`), lights its lines under its own
//! pointer and lets it come in and go on its own clock (`Role::POPOVER`,
//! `Role::PANEL_CLOSE`), as the compositor's `chrome/menus.rs` does. The
//! server's own menus stay at rest meanwhile, where its clicks land.
//!
//! Their slot is where the shell draws menus that closed as they fade,
//! under the open ones: the client puts there those it lets go, then the
//! open ones in order. A slot with no menu open still comes, so the client
//! can let the last one go.

use crate::scene::local::AppLook;
use crate::scene::BitmapRef;
use nova_anim::RectF;
use nova_core::WindowId;
use serde::{Deserialize, Serialize};

/// The open menus of a screen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenusModel {
    /// The screen's size and the part of it they are laid out in (logical points of the screen).
    pub size: (f32, f32),
    pub zone: RectF,
    /// What each open one shows, in the order they are drawn.
    pub open: Vec<MenuModel>,
}

impl MenusModel {
    /// The pictures they show, in order: the icons a window menu's head may
    /// wear, the music's cover and thumbnail.
    pub fn pictures_mut(&mut self) -> Vec<&mut Option<BitmapRef>> {
        let mut out = Vec::new();
        for menu in &mut self.open {
            match menu {
                MenuModel::Window(w) => out.extend(w.looks.iter_mut().map(|l| &mut l.icon)),
                MenuModel::Pop(p) => {
                    if let Some(music) = &mut p.music {
                        out.push(&mut music.cover);
                        out.push(&mut music.thumb);
                    }
                }
                MenuModel::Power(_) | MenuModel::Tray(_) => {}
            }
        }
        out
    }
}

/// Which menu (`nova_shell_ui::MenuKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MenuKind {
    Pop,
    Power,
    Window,
    Tray,
}

impl MenuKind {
    pub const ALL: [MenuKind; 4] = [MenuKind::Pop, MenuKind::Power, MenuKind::Window, MenuKind::Tray];
}

/// What a menu shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MenuModel {
    Power(PowerModel),
    Window(WindowModel),
    Pop(Box<PopModel>),
    Tray(TrayModel),
}

impl MenuModel {
    pub fn kind(&self) -> MenuKind {
        match self {
            MenuModel::Power(_) => MenuKind::Power,
            MenuModel::Window(_) => MenuKind::Window,
            MenuModel::Pop(_) => MenuKind::Pop,
            MenuModel::Tray(_) => MenuKind::Tray,
        }
    }
}

/// The power menu (`nova_shell_ui::PowerView`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerModel {
    pub name: String,
    pub account: String,
    pub can_restart: bool,
    /// The action waiting for confirmation.
    pub confirm: Option<PowerPick>,
    pub error: String,
    pub pending: Option<u32>,
    pub working: u32,
    pub local_claude: u32,
    pub reopen: Vec<String>,
}

/// An action of the power menu (`nova_shell_ui::PowerAction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerPick {
    RestartShell,
    RestartWhenIdle,
    ExitToConsole,
    Reboot,
    PowerOff,
}

/// The window menu (`nova_shell_ui::WindowMenuView`), with what of the
/// rest of the shell its head shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowModel {
    /// The window it is about; none when the desktop has no window.
    pub window: Option<MenuWindow>,
    /// Names and icons of running apps the head may wear the icon of (the
    /// window's app's, as the dock shows it).
    pub looks: Vec<AppLook>,
    pub tile_keys: String,
    pub ask_keys: String,
    pub layout: String,
    pub tiled: bool,
    pub pinned: bool,
    /// The desktops it can send the window to, and the one shown.
    pub workspaces: u32,
    pub active_workspace: u32,
}

/// The window a window menu is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MenuWindow {
    pub id: WindowId,
    pub title: String,
    pub app_id: String,
    /// «Вернуть размер» instead of «Развернуть».
    #[serde(default)]
    pub maximized: bool,
}

/// A popover under the left pill (`nova_shell_ui::PopView`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PopModel {
    pub which: PopWhich,
    /// What of the system it shows: Wi‑Fi and sound (the rest is left out).
    pub system: nova_system::SystemState,
    pub agents: AgentsModel,
    #[serde(default)]
    pub music: Option<MusicModel>,
    #[serde(default)]
    pub ring: Option<u32>,
    #[serde(default)]
    pub sliding: bool,
    /// The keyboard layout's label in the bar: the music's popover lies
    /// under its capsule, after the left pill this label widens.
    #[serde(default)]
    pub layout: String,
}

/// Which popover (`nova_shell_ui::PopKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PopWhich {
    Agents,
    Wifi,
    Sound,
    Music,
}

/// The System Brain service's popover (`nova_shell_ui::AgentsPop`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentsModel {
    pub count: u32,
    pub busy: bool,
    pub spin: u16,
    pub service: AgentsState,
    pub sessions: u32,
    pub working: u32,
    pub waiting: u32,
    pub confirm: bool,
    pub error: String,
    /// How long its rings have turned when sent, ms; none from an older server.
    pub spinning_ms: Option<u32>,
    /// Which run of the rings that is: a new number each time they start
    /// (from 1); 0 from an older server. Sent again in the same run, the
    /// popover is the same to its client, however long they have turned.
    pub spin_event: u32,
}

/// The service's state (`nova_shell_ui::AgentsService`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentsState {
    #[default]
    Running,
    Down,
    Restarting,
}

/// The music's popover (`nova_shell_ui::MusicView`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MusicModel {
    pub player: nova_media::Player,
    #[serde(default)]
    pub players: Vec<nova_media::Player>,
    /// Where the track is, µs.
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub volume: Option<f32>,
    #[serde(default)]
    pub cover: Option<BitmapRef>,
    #[serde(default)]
    pub thumb: Option<BitmapRef>,
    #[serde(default)]
    pub open: bool,
}

/// A tray icon's menu (`nova_shell_ui::TrayMenuView`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrayModel {
    pub item: u64,
    #[serde(default)]
    pub pin: Option<u32>,
    pub menu: nova_tray::Menu,
    /// The submenus open, by the id of the line that opened each.
    #[serde(default)]
    pub open: Vec<i32>,
    /// Where the top bar has the icon (or pin) it hangs from.
    #[serde(default)]
    pub anchor: Option<RectF>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::local::{Model, Part};
    use crate::wire;

    #[test]
    fn every_menu_crosses_the_wire_whole() {
        let tray = nova_tray::Menu { revision: 2, items: vec![nova_tray::MenuItem { id: 1, label: "Открыть".into(), enabled: true, ..Default::default() }] };
        let models = [
            MenuModel::Power(PowerModel { name: "владелец".into(), confirm: Some(PowerPick::Reboot), reopen: vec!["foot".into()], ..PowerModel::default() }),
            MenuModel::Window(WindowModel {
                window: Some(MenuWindow { id: WindowId(4), title: "~".into(), app_id: "foot".into(), maximized: true }),
                workspaces: 3,
                ..WindowModel::default()
            }),
            MenuModel::Pop(Box::new(PopModel {
                which: PopWhich::Wifi,
                system: nova_system::SystemState::default(),
                agents: AgentsModel { service: AgentsState::Restarting, ..AgentsModel::default() },
                music: None,
                ring: Some(1),
                sliding: false,
                layout: "RU".into(),
            })),
            MenuModel::Tray(TrayModel { item: 3, pin: None, menu: tray, open: vec![1], anchor: Some(RectF::new(1.0, 2.0, 3.0, 4.0)) }),
        ];
        let mut menus = MenusModel { size: (1280.0, 800.0), zone: RectF::new(0.0, 0.0, 1280.0, 800.0), open: models.to_vec() };
        let model = Model::Menus(menus.clone());
        assert_eq!(model.part(), Part::Menus);
        let back: Model = wire::decode(&wire::encode(&model).unwrap()).unwrap();
        assert_eq!(back, model);
        let kinds: Vec<MenuKind> = menus.open.iter().map(MenuModel::kind).collect();
        assert_eq!(kinds, [MenuKind::Power, MenuKind::Window, MenuKind::Pop, MenuKind::Tray]);
        assert!(menus.pictures_mut().is_empty(), "no icon in the head, no music");
    }

    #[test]
    fn the_pictures_are_the_heads_icons_and_the_musics() {
        let music = MusicModel { player: nova_media::Player::default(), players: vec![], position: 0, volume: None, cover: None, thumb: None, open: true };
        let pop = PopModel {
            which: PopWhich::Music,
            system: nova_system::SystemState::default(),
            agents: AgentsModel::default(),
            music: Some(music),
            ring: None,
            sliding: false,
            layout: String::new(),
        };
        let looks = vec![AppLook { app_id: "foot".into(), name: "Foot".into(), icon: None }];
        let window = MenuModel::Window(WindowModel { looks, ..WindowModel::default() });
        let mut menus = MenusModel { size: (1.0, 1.0), zone: RectF::new(0.0, 0.0, 1.0, 1.0), open: vec![window, MenuModel::Pop(Box::new(pop))] };
        assert_eq!(menus.pictures_mut().len(), 3, "the head's icon, the cover, the thumbnail");
    }

    #[test]
    fn an_older_server_names_no_menus() {
        #[derive(Serialize)]
        struct Old {
            zone: RectF,
        }
        let menus: MenusModel = wire::decode(&wire::encode(&Old { zone: RectF::new(0.0, 0.0, 1.0, 1.0) }).unwrap()).unwrap();
        assert!(menus.open.is_empty());
    }

    // T15 (`spin`): the agents' popover says how long its rings have
    // turned when it was sent, not their angle, so its model is not sent
    // anew on every step of the turn. Looked at on the wire, so that this
    // builds before and after the field is added.

    use ciborium::Value;

    /// `AgentsModel` as it was before T15.
    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct AgentsBefore {
        count: u32,
        busy: bool,
        spin: u16,
        service: AgentsState,
        sessions: u32,
        working: u32,
        waiting: u32,
        confirm: bool,
        error: String,
    }

    /// `AgentsModel` of a build that says how long the rings have turned.
    #[derive(Serialize)]
    struct AgentsWithSpinning {
        #[serde(flatten)]
        before: AgentsBefore,
        spinning_ms: Option<u32>,
    }

    fn field(value: &Value, key: &str) -> Option<Value> {
        let Value::Map(fields) = value else { panic!("a map: {value:?}") };
        fields.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v.clone())
    }

    #[test]
    fn the_agents_popover_says_how_long_its_rings_have_turned() {
        let before = AgentsBefore { count: 2, busy: true, spin: 5, working: 1, ..AgentsBefore::default() };
        let bytes = wire::encode(&AgentsWithSpinning { before, spinning_ms: Some(1_250) }).unwrap();
        let agents: AgentsModel = wire::decode(&bytes).expect("a popover with its turning time reads");
        let sent = field(&Value::serialized(&agents).unwrap(), "spinning_ms");
        assert_eq!(sent, Some(Value::Integer(1_250.into())), "AgentsModel.spinning_ms: Option<u32>, ms since the rings started");
        let old: AgentsBefore = wire::decode(&bytes).expect("an older client skips it");
        assert_eq!(old.spin, 5, "and still has the angle it draws by");
        let from_old: AgentsModel = wire::decode(&wire::encode(&AgentsBefore { busy: true, spin: 3, ..AgentsBefore::default() }).unwrap()).unwrap();
        let spinning = field(&Value::serialized(&from_old).unwrap(), "spinning_ms");
        assert!(matches!(spinning, None | Some(Value::Null)), "an older server says no time: {spinning:?}");
        assert_eq!((from_old.busy, from_old.spin), (true, 3));
    }

    // T28b: the rings' run goes by its number (`spin_event`), a new one
    // each time they start, beside how long they have turned: a popover
    // sent again in the same run is the same to its client.

    /// `AgentsModel` of a T28 build: how long, no run.
    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct AgentsT28 {
        #[serde(flatten)]
        before: AgentsBefore,
        spinning_ms: Option<u32>,
    }

    #[test]
    fn t28b_the_agents_popover_names_the_run_of_its_rings() {
        let agents = AgentsModel { busy: true, working: 1, spinning_ms: Some(1_250), spin_event: 3, ..AgentsModel::default() };
        let bytes = wire::encode(&agents).unwrap();
        assert_eq!(field(&Value::serialized(&agents).unwrap(), "spin_event"), Some(Value::Integer(3.into())), "AgentsModel.spin_event: u32, the run");
        assert_eq!(wire::decode::<AgentsModel>(&bytes).unwrap(), agents, "it goes whole");
        let t28: AgentsT28 = wire::decode(&bytes).expect("a T28 client skips the run");
        assert_eq!((t28.spinning_ms, t28.before.busy), (Some(1_250), true), "and turns by how long, as before");
        let from_t28: AgentsModel = wire::decode(&wire::encode(&AgentsT28 { before: AgentsBefore { busy: true, ..AgentsBefore::default() }, spinning_ms: Some(700) }).unwrap()).unwrap();
        assert_eq!((from_t28.spin_event, from_t28.spinning_ms), (0, Some(700)), "a T28 server names no run: 0");
    }
}
