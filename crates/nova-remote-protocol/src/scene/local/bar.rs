// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The top bar, drawn by the client: what it shows comes from the server
//! (desktops, the focused app, the clock, the tray, the pins, the music,
//! what is lit by a menu open over it); how it answers the pointer is the
//! client's — the light under the pointer, a glass button pressed in,
//! the agents' ring turning — with no round trip. Its buttons do not move,
//! so a press goes to the server where it was made.

use super::AppLook;
use crate::scene::BitmapRef;
use nova_anim::RectF;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BarModel {
    /// The screen in logical points, and the part of it the shell is laid out in.
    pub output: (f32, f32),
    pub zone: RectF,
    pub workspaces: u32,
    pub active_workspace: u32,
    /// The desktops a window has of its own («Мониторинг») and its app id:
    /// the bar names them by the app, a wider button than a number, so the
    /// buttons stand where the server's do only when the client knows them.
    #[serde(default)]
    pub own_desks: Vec<(u32, String)>,
    /// The game session: installed, on, shown in the bar.
    pub game: (bool, bool, bool),
    /// The focused window's app id and title.
    pub focused: Option<(String, String)>,
    /// Names and icons of running apps the dock has no place for.
    pub looks: Vec<AppLook>,
    pub clock: String,
    pub date: String,
    pub layout: String,
    pub agents: Agents,
    pub tray: Vec<TrayIcon>,
    pub pins: Vec<Pin>,
    /// A window dragged up into the bar: 0 none, 1 offered, 2 over the slot.
    pub pin_drop: u8,
    pub music: Option<Music>,
    pub lit: Lit,
    pub dev_build: bool,
    /// A screen recording runs this many seconds.
    pub recording: Option<u64>,
    /// On its way to the minimal bar or back: `(way, alpha)` of `nova_shell_ui::Away`.
    pub away: (f32, f32),
    /// Where it heads: `Some(true)` out of sight, `Some(false)` back; none
    /// from an older server, whose `away` is where the bar is.
    #[serde(default)]
    pub away_to: Option<bool>,
    /// Фокус on: its glyph before the clock; none from an older server.
    #[serde(default)]
    pub focus: Option<super::control::FocusMode>,
}

/// The agents' indicator; its ring turns on the client's clock while `busy`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agents {
    pub count: u32,
    pub busy: bool,
    /// The service: 0 running, 1 down, 2 restarting (`nova_shell_ui::AgentsService`).
    pub service: u8,
    pub sessions: u32,
    pub working: u32,
    pub waiting: u32,
    /// How long its ring has turned when sent, ms; none at rest, with less
    /// motion, or from an older server.
    #[serde(default)]
    pub spinning_ms: Option<u32>,
    /// Which run of the ring that is, as the agents' popover names it
    /// ([`super::menus::AgentsModel::spin_event`]); 0 from an older server.
    #[serde(default)]
    pub spin_event: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrayIcon {
    pub id: u64,
    pub name: String,
    pub icon: Option<BitmapRef>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub name: String,
    pub desk: u32,
    pub live: bool,
    pub icon: Option<BitmapRef>,
}

/// The music playing, as the bar's capsule shows it: not where the track
/// is (the popover shows that, and the bar would change every second).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Music {
    pub player: nova_media::Player,
    pub players: Vec<nova_media::Player>,
    pub volume: Option<f32>,
    pub cover: Option<BitmapRef>,
    pub thumb: Option<BitmapRef>,
    pub open: bool,
}

/// What a menu open over the bar lights (`nova_shell_ui::BarLit`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lit {
    /// The popover open: 0 the agents', 1 Wi‑Fi, 2 sound, 3 music.
    pub pop: Option<u8>,
    pub power: bool,
    pub window_menu: bool,
    pub control: bool,
    pub command: bool,
    pub tray: Option<u64>,
    pub pin: Option<u32>,
}

impl BarModel {
    /// Every picture it shows, in order, for the server to name.
    pub fn pictures_mut(&mut self) -> Vec<&mut Option<BitmapRef>> {
        let mut out: Vec<&mut Option<BitmapRef>> = self.looks.iter_mut().map(|l| &mut l.icon).collect();
        out.extend(self.tray.iter_mut().map(|t| &mut t.icon));
        out.extend(self.pins.iter_mut().map(|p| &mut p.icon));
        if let Some(m) = &mut self.music {
            out.push(&mut m.cover);
            out.push(&mut m.thumb);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    //! T15: where the bar heads (`bar_shift`): the server puts its own bar
    //! where it goes at once and tells the client the target, so the model
    //! does not change on every frame of the bar drawing in. Looked at on
    //! the wire, so that these tests build before and after the field is added.
    use super::*;
    use crate::wire;
    use ciborium::Value;

    /// `BarModel` as it was before T15.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct BarBefore {
        output: (f32, f32),
        zone: RectF,
        workspaces: u32,
        active_workspace: u32,
        #[serde(default)]
        own_desks: Vec<(u32, String)>,
        game: (bool, bool, bool),
        focused: Option<(String, String)>,
        looks: Vec<AppLook>,
        clock: String,
        date: String,
        layout: String,
        agents: Agents,
        tray: Vec<TrayIcon>,
        pins: Vec<Pin>,
        pin_drop: u8,
        music: Option<Music>,
        lit: Lit,
        dev_build: bool,
        recording: Option<u64>,
        away: (f32, f32),
    }

    /// `BarModel` of a build that sends where the bar heads.
    #[derive(Serialize)]
    struct BarWithTarget {
        #[serde(flatten)]
        before: BarBefore,
        away_to: Option<bool>,
    }

    fn before() -> BarBefore {
        BarBefore {
            output: (1280.0, 800.0),
            zone: RectF::new(0.0, 0.0, 1280.0, 800.0),
            workspaces: 3,
            active_workspace: 1,
            own_desks: vec![],
            game: (false, false, false),
            focused: Some(("foot".into(), "~".into())),
            looks: vec![],
            clock: "14:20".into(),
            date: "пн 2 нояб.".into(),
            layout: "RU".into(),
            agents: Agents { busy: true, count: 1, ..Agents::default() },
            tray: vec![],
            pins: vec![],
            pin_drop: 0,
            music: None,
            lit: Lit::default(),
            dev_build: false,
            recording: None,
            away: (0.4, 0.6),
        }
    }

    fn field(value: &Value, key: &str) -> Option<Value> {
        let Value::Map(fields) = value else { panic!("a map: {value:?}") };
        fields.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v.clone())
    }

    #[test]
    fn the_bar_says_where_it_heads_and_old_and_new_read_each_other() {
        for target in [true, false] {
            let bytes = wire::encode(&BarWithTarget { before: before(), away_to: Some(target) }).unwrap();
            let bar: BarModel = wire::decode(&bytes).expect("a bar with its target reads");
            let sent = field(&Value::serialized(&bar).unwrap(), "away_to");
            assert_eq!(sent, Some(Value::Bool(target)), "BarModel.away_to: Option<bool>, Some(true) out of sight");
            let old: BarBefore = wire::decode(&bytes).expect("an older client skips the target");
            assert_eq!(old, before());
        }
        let from_old: BarModel = wire::decode(&wire::encode(&before()).unwrap()).expect("a bar of an older server reads");
        let target = field(&Value::serialized(&from_old).unwrap(), "away_to");
        assert!(matches!(target, None | Some(Value::Null)), "an older server names no target: its `away` is where the bar is: {target:?}");
        assert_eq!(wire::decode::<BarBefore>(&wire::encode(&from_old).unwrap()).unwrap(), before(), "the same bar");
    }

    // T28c: the bar's ring turns on the client from the server's start
    // before the agents' popover opens: the bar names the run of its ring
    // and how long it has turned, as the popover does (`AgentsModel`).

    /// `Agents` as it was before T28c.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    struct AgentsT28b {
        count: u32,
        busy: bool,
        service: u8,
        sessions: u32,
        working: u32,
        waiting: u32,
    }

    #[test]
    fn t28c_the_bar_names_the_run_of_its_ring_and_old_and_new_read_each_other() {
        let agents = Agents { count: 2, busy: true, working: 1, spinning_ms: Some(1_250), spin_event: 3, ..Agents::default() };
        let bar: BarModel = wire::decode(&wire::encode(&before()).unwrap()).unwrap();
        let bar = BarModel { agents, ..bar };
        let sent = field(&Value::serialized(&bar).unwrap(), "agents").expect("the bar's agents");
        assert_eq!(field(&sent, "spin_event"), Some(Value::Integer(3.into())), "bar::Agents.spin_event: u32, the run");
        assert_eq!(field(&sent, "spinning_ms"), Some(Value::Integer(1_250.into())), "bar::Agents.spinning_ms: Option<u32>, ms since the ring started");
        assert_eq!(wire::decode::<BarModel>(&wire::encode(&bar).unwrap()).unwrap(), bar, "it goes whole");
        let old: AgentsT28b = wire::decode(&wire::encode(&agents).unwrap()).expect("an older client skips the run");
        assert_eq!(old, AgentsT28b { count: 2, busy: true, working: 1, ..AgentsT28b::default() }, "and turns its ring on its own clock, as before");
        let from_old: Agents = wire::decode(&wire::encode(&AgentsT28b { busy: true, working: 1, ..AgentsT28b::default() }).unwrap()).expect("an older server's agents read");
        assert_eq!((from_old.spin_event, from_old.spinning_ms, from_old.busy), (0, None, true), "an older server names no run and no time");
    }
}
