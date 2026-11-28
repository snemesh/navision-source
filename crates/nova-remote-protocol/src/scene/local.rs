// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Parts of the interface the client draws itself, so that they answer the
//! pointer at once instead of a round trip later (`docs/REMOTE.md`, second
//! stage). The client says which in its hello ([`Draws`]); a server that
//! does not know them sends the whole scene as before, and a client that
//! did not ask gets nothing of this.
//!
//! - The dock: the server leaves its prims out of the frame and says where
//!   they go ([`Dock::at`]) and what the dock shows ([`DockModel`]); the
//!   client lays it out with the shell's own code (`nova_shell_ui::build_dock`)
//!   in the server's look ([`Look`]), and grows it under its own pointer.
//! - The window the pointer drags ([`Moving`]): the client moves its frame
//!   and its pixels by how far its pointer went since the motion the
//!   server had when it laid the frame out, so the window stays under the
//!   pointer whatever the network does; the server's next frame takes over.
//! - Every later part goes one way ([`parts`]): a [`Slot`] in the frame
//!   says where its prims go, a [`Model`] what it shows: the toast
//!   ([`toast`]), the top bar ([`bar`]), the indicator of a key ([`hud`]),
//!   the windows ([`windows`]), the Помощник's banner ([`notice`]), the
//!   menus and popovers ([`menus`]), the screenshot overlay ([`shot`]),
//!   the Wi‑Fi password window ([`password`]), the lock screen ([`lock`]),
//!   the dictation orb ([`orb`]).

pub mod menus;
mod parts;
pub mod bar;
pub mod hud;
pub mod lock;
pub mod orb;
pub mod notice;
pub mod command;
pub mod control;
pub mod password;
pub mod shot;
pub mod toast;
pub mod windows;

pub use parts::{Model, Part, Slot};

use crate::scene::BitmapRef;
use nova_anim::RectF;
use nova_core::WindowId;
use nova_paint::hint::HintKind;
use nova_theme::{Color, Mode, Theme};
use serde::{Deserialize, Serialize};

/// What the client draws itself (in [`crate::hello::Peer::draws`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draws {
    /// The dock ([`Dock`]).
    pub dock: bool,
    /// The window the pointer drags ([`Moving`]).
    pub drag: bool,
    /// The toast over the dock ([`Part::Toast`]).
    pub toast: bool,
    /// The shell's menus and popovers ([`Part::Menus`]).
    pub menus: bool,
    /// The top bar ([`Part::Bar`]).
    pub bar: bool,
    /// The indicator of a key ([`Part::Hud`]).
    pub hud: bool,
    /// The Помощник's banner ([`Part::Notice`]).
    pub notice: bool,
    /// The wallpaper's clock: its stars twinkle and its waves drift on
    /// the client's own ticks ([`super::Runs`]), and the server sends no
    /// frame for them.
    pub wall: bool,
    /// A new theme opening over the old one ([`RevealModel`]): the client
    /// opens it over its own last frame.
    pub reveal: bool,
    /// The windows ([`Part::Windows`]).
    pub windows: bool,
    /// The control centre ([`Part::Control`]).
    pub control: bool,
    /// The command bar ([`Part::Command`]).
    pub command: bool,
    /// Desktops sliding by with the windows ([`windows::WinStart::Desk`]):
    /// the server sends their windows and that the screen switched.
    pub desks: bool,
    /// A new tab's drop flying with the windows ([`windows::WinStart::TabDrop`]).
    pub tab_drops: bool,
    /// NovaOS's own apps as their scene, not their pixels.
    pub apps: bool,
    /// The layers of apps (Мониторинг's widgets) in the frame.
    pub layers: bool,
    /// The kinds of hints the client moves on its own clock.
    pub hints: HintKinds,
    /// A window minimized into its Dock icon and back ([`windows::WinStart::Minimized`]).
    pub minimize: bool,
    /// The agent's light round its pointer ([`super::Frame::agent_pointer`]).
    pub halo: bool,
    /// A new wallpaper dissolving over the old one ([`super::Wall::change`]).
    pub wall_change: bool,
    /// A new accent spreading over the old one ([`Look::recolor`]).
    pub recolor: bool,
    /// The bar heading out of sight or back ([`bar::BarModel::away_to`]).
    pub bar_shift: bool,
    /// The agents' rings turning ([`menus::AgentsModel::spinning_ms`]).
    pub spin: bool,
    /// A new tab's screen opening as a circle ([`windows::WinStart::TabReveal`]).
    pub tab_reveal: bool,
    /// Desktops following a swipe.
    pub swipe: bool,
    /// The screenshot overlay ([`Part::Shot`]).
    pub shot: bool,
    /// The Wi‑Fi password window ([`Part::Password`]).
    pub password: bool,
    /// The dictation orb ([`Part::Orb`]).
    pub orb: bool,
    /// The lock screen ([`Part::Lock`]).
    pub lock: bool,
}

/// A set of [`HintKind`]s: on the wire an unsigned number, bit `1 << n`
/// for the `n`-th of [`HintKind::ALL`]. A bit of a kind this build does
/// not know (a later client) is not read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HintKinds(u32);

impl HintKinds {
    /// No kind.
    pub const NONE: HintKinds = HintKinds(0);

    /// Every kind this build knows.
    pub const ALL: HintKinds = HintKinds((1 << HintKind::ALL.len()) - 1);

    /// The bit of `kind`: its place in [`HintKind::ALL`].
    fn bit(kind: HintKind) -> u32 {
        1 << kind as u32
    }

    /// Whether `kind` is in the set.
    pub fn has(self, kind: HintKind) -> bool {
        self.0 & Self::bit(kind) != 0
    }

    /// The set with `kind` in it.
    pub fn with(self, kind: HintKind) -> HintKinds {
        HintKinds(self.0 | Self::bit(kind))
    }
}

/// A new theme starts to open over the old one on this screen: a circle
/// grows from (`x`, `y`) (the screen's logical points), from `r0` to the
/// far corner, in `secs`; with less motion the old theme dissolves. The
/// frame it comes with is the first in the new theme.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RevealModel {
    /// Grows by one per theme change: the same one does not open again.
    pub serial: u64,
    pub x: f32,
    pub y: f32,
    pub r0: f32,
    pub secs: f32,
    /// How long (motion time) the server's change began before the frame
    /// was made: the client opens it from there. 0 from an older server.
    #[serde(default)]
    pub ago_ms: u32,
}

impl Draws {
    /// All this build of the client can.
    pub const ALL: Draws = Draws {
        dock: true, drag: true, toast: true, bar: true, hud: true, notice: true, wall: true, reveal: true, windows: true, menus: true, control: true,
        command: true, desks: true, tab_drops: true,
        apps: true, layers: true, hints: HintKinds::ALL,
        // Off while this client does not move or draw them: a server that
        // leaves one to the client stops drawing it itself, and the Mac
        // would show it on neither side (without the lock screen, the
        // desktop of a locked session). Each is turned on by the task that
        // teaches the client to draw it, in the same change that takes the
        // part off NOT_YET (nova-remote-client local/parts.rs) or the
        // motion off MOTIONS_NOT_MOVED_YET (the tests below).
        minimize: true, halo: true, wall_change: true, recolor: true, bar_shift: true, spin: true, tab_reveal: true, swipe: true,
        shot: true, password: true, orb: true, lock: true,
    };

    /// Of what the client asks for, what moves nothing: the apps' scenes
    /// and layers (their motion is in `hints`) and the window the pointer
    /// drags (it follows the pointer, with no spring). What a client built
    /// from other motion code than the server is left ([`crate::hello::Peer::draws_to_leave`]).
    pub fn motionless(self) -> Draws {
        Draws { apps: self.apps, layers: self.layers, drag: self.drag, ..Draws::default() }
    }

    /// Whether the client draws `part` itself.
    pub fn asks(&self, part: Part) -> bool {
        match part {
            Part::Toast => self.toast,
            Part::Menus => self.menus,
            Part::Bar => self.bar,
            Part::Hud => self.hud,
            Part::Windows => self.windows,
            Part::Notice => self.notice,
            Part::Control => self.control,
            Part::Command => self.command,
            Part::Shot => self.shot,
            Part::Password => self.password,
            Part::Orb => self.orb,
            Part::Lock => self.lock,
        }
    }
}

/// A dialog's glass button a key holds down (Enter the main one, Esc
/// «Отмена»), as the server has it: the client presses the same button
/// from its middle, on its own clock, and lets it spring back once the
/// model says no key holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyHeld<B> {
    pub button: B,
    /// When the key went down, as the server numbers its moments: another
    /// number is another press.
    pub since: u64,
}

/// The look the server lays its shell out in, which the client's own parts
/// take: the theme as the person styled it, light or dark, glass blurred
/// or nearly opaque. Sent with the first frame and when it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub theme: Theme,
    pub mode: Mode,
    /// Glass shows what is under it, blurred.
    pub blur: bool,
    /// «Меньше прозрачности».
    pub solid: bool,
    /// Things move («Меньше движения» is off): the client's parts slide
    /// and spring, else they are simply there, as on the server.
    #[serde(default = "moves")]
    pub motion: bool,
    /// The accent changed: the new one spreads over the old ([`Draws::recolor`]).
    #[serde(default)]
    pub recolor: Option<RecolorModel>,
}

/// An accent changing: the colours it goes from, the event by its number
/// and how long ago it started when sent (no moment of the server's clock).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecolorModel {
    pub from: [Color; 2],
    pub event: u32,
    pub ago_ms: u32,
}

impl RecolorModel {
    /// How long ago it started when sent.
    pub fn ago(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.ago_ms.into())
    }
}

fn moves() -> bool {
    true
}

/// The dock of a frame, drawn by the client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dock {
    /// Where its prims go in the frame's list (they are not in it): before
    /// the piece at this index, or at the end.
    pub at: u32,
    /// What it shows, only when that changed since the last frame of the
    /// screen: the client keeps the last.
    #[serde(default)]
    pub model: Option<Box<DockModel>>,
}

/// What the dock shows: the shell's dock inputs, owned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DockModel {
    /// The part of the screen the dock is laid out in (logical points of the screen).
    pub zone: RectF,
    /// The windows on the screen's desktop, bottom first, with their app ids.
    pub windows: Vec<(WindowId, String)>,
    /// The minimized windows of the desktops shown.
    pub minimized: Vec<(WindowId, String)>,
    /// The windows on other desktops.
    pub elsewhere: Vec<(WindowId, String)>,
    /// Names and icons of running apps the dock has no icon of its own for.
    pub looks: Vec<AppLook>,
    /// Dock apps started that have no window yet.
    pub starting: Vec<Starting>,
    /// On its way out of sight or back: `(way, alpha)` of `nova_shell_ui::Away`.
    pub away: (f32, f32),
    /// A toast stands over the dock: no names over hovered icons.
    pub toast: bool,
    /// How many times its size the icon under the pointer grows at most;
    /// 1: «Увеличение» is off (or the server's «Меньше движения» is on).
    pub peak: f32,
}

impl DockModel {
    /// The same dock, but for how long the starting apps have hopped:
    /// that time is the client's to count, so the model is not sent anew
    /// on every frame of a hop.
    pub fn same(&self, other: &DockModel) -> bool {
        let entries = |m: &DockModel| m.starting.iter().map(|s| s.entry.clone()).collect::<Vec<_>>();
        (self.zone, self.away, self.toast, self.peak) == (other.zone, other.away, other.toast, other.peak)
            && (&self.windows, &self.minimized, &self.elsewhere, &self.looks) == (&other.windows, &other.minimized, &other.elsewhere, &other.looks)
            && entries(self) == entries(other)
    }
}

/// A running app's name and icon from its .desktop file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppLook {
    pub app_id: String,
    pub name: String,
    pub icon: Option<BitmapRef>,
}

/// A dock app started on the desktop shown, with no window yet: its icon hops.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Starting {
    /// The dock entry by its name (`nova_apps::DockEntry`'s, as `Debug` writes it).
    pub entry: String,
    /// Seconds since the click, when the frame was laid out.
    pub secs: f32,
}

/// The window the pointer drags, in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moving {
    pub window: WindowId,
    /// Its prims in the frame's list: `from..to` (its frame, shadow, content).
    pub from: u32,
    pub to: u32,
    /// The last pointer motion ([`crate::input::PointerMotion::seq`]) the
    /// server had when it laid the frame out.
    pub seq: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;
    use nova_paint::hint::HintKind;

    fn model() -> DockModel {
        DockModel {
            zone: RectF::new(0.0, 0.0, 1280.0, 800.0),
            windows: vec![(WindowId(3), "foot".into())],
            minimized: vec![],
            elsewhere: vec![(WindowId(4), "org.example.Tool".into())],
            looks: vec![AppLook { app_id: "org.example.Tool".into(), name: "Tool".into(), icon: None }],
            starting: vec![Starting { entry: "Claude".into(), secs: 0.25 }],
            away: (0.0, 1.0),
            toast: false,
            peak: 1.5,
        }
    }

    #[test]
    fn the_hop_time_does_not_make_a_new_dock() {
        let a = model();
        let mut b = a.clone();
        b.starting[0].secs = 0.75;
        assert!(a.same(&b), "only the client's clock moved");
        b.starting.clear();
        assert!(!a.same(&b), "the app has its window now");
        let mut c = a.clone();
        c.peak = 2.0;
        assert!(!a.same(&c));
    }

    #[test]
    fn the_look_crosses_the_wire_whole() {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let look = Look { theme, mode: Mode::Dark, blur: true, solid: false, motion: true, recolor: None };
        let bytes = wire::encode(&look).unwrap();
        let back: Look = wire::decode(&bytes).unwrap();
        assert_eq!(back, look, "the theme the server draws with, to the last token");
        assert!(bytes.len() < 64 * 1024, "sent once, but not huge: {} bytes", bytes.len());
    }

    #[test]
    fn a_hello_of_an_older_client_draws_nothing_itself() {
        #[derive(Serialize)]
        struct Old {
            other: u8,
        }
        let draws: Draws = wire::decode(&wire::encode(&Old { other: 1 }).unwrap()).unwrap();
        assert_eq!(draws, Draws::default());
        let model = model();
        let back: DockModel = wire::decode(&wire::encode(&model).unwrap()).unwrap();
        assert_eq!(back, model);
    }

    // T9: what the client asks of the apps' scenes ([`Draws::apps`],
    // [`Draws::layers`], [`Draws::hints`]).

    const KINDS: [HintKind; 5] = [HintKind::Press, HintKind::Segment, HintKind::Scroll, HintKind::Turn, HintKind::Wave];

    /// `Draws` as it was before the apps' scenes: what an older build reads and sends.
    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct OldDraws {
        dock: bool,
        drag: bool,
        toast: bool,
        menus: bool,
        bar: bool,
        hud: bool,
        notice: bool,
        wall: bool,
        reveal: bool,
        windows: bool,
        control: bool,
        command: bool,
        desks: bool,
        tab_drops: bool,
    }

    fn old_all() -> OldDraws {
        OldDraws {
            dock: true, drag: true, toast: true, menus: true, bar: true, hud: true, notice: true, wall: true, reveal: true, windows: true, control: true,
            command: true, desks: true, tab_drops: true,
        }
    }

    #[test]
    fn this_client_asks_for_the_apps_their_layers_and_every_hint() {
        let all = Draws::ALL;
        assert!(all.apps, "Draws::ALL.apps (planner's decision 1: true at once)");
        assert!(all.layers, "Draws::ALL.layers");
        for kind in KINDS {
            assert!(all.hints.has(kind), "Draws::ALL.hints lacks {kind:?}");
        }
        let none = Draws::default();
        assert!(!none.apps && !none.layers && none.hints == HintKinds::NONE, "an older client asks for none of it");
        for kind in KINDS {
            assert!(!none.hints.has(kind), "{kind:?} in an empty set");
        }
    }

    #[test]
    fn hint_kinds_go_as_bits_in_the_order_of_the_kinds() {
        let set = HintKinds::NONE.with(HintKind::Press).with(HintKind::Scroll).with(HintKind::Wave);
        assert_eq!(ciborium::Value::serialized(&set).unwrap(), ciborium::Value::Integer(0b1_0101.into()), "bit 1 << n for the n-th kind");
        let back: HintKinds = wire::decode(&wire::encode(&set).unwrap()).unwrap();
        assert_eq!(back, set);
        assert!(back.has(HintKind::Press) && back.has(HintKind::Scroll) && back.has(HintKind::Wave), "{back:?}");
        assert!(!back.has(HintKind::Segment) && !back.has(HintKind::Turn), "{back:?}");
        assert_eq!(set.with(HintKind::Press), set, "a kind goes in once");
        let all = KINDS.iter().fold(HintKinds::NONE, |set, kind| set.with(*kind));
        assert_eq!(ciborium::Value::serialized(&all).unwrap(), ciborium::Value::Integer(0b1_1111.into()));
        assert_eq!(Draws::ALL.hints, all, "the client asks for every kind it knows");
    }

    #[test]
    fn a_hint_kind_of_a_later_client_is_not_read() {
        // A later client that also moves a sixth kind (bit 5) and one far on (bit 20).
        #[derive(Serialize)]
        struct Later {
            dock: bool,
            apps: bool,
            hints: u32,
        }
        let later = Later { dock: true, apps: true, hints: 0b0_0110 | 1 << 5 | 1 << 20 };
        let draws: Draws = wire::decode(&wire::encode(&later).unwrap()).expect("a later client's Draws reads");
        assert!(draws.dock && draws.apps);
        assert!(draws.hints.has(HintKind::Segment) && draws.hints.has(HintKind::Scroll), "{:?}", draws.hints);
        assert!(!draws.hints.has(HintKind::Press) && !draws.hints.has(HintKind::Turn) && !draws.hints.has(HintKind::Wave), "{:?}", draws.hints);
    }

    #[test]
    fn old_and_new_draws_read_each_other() {
        let new: Draws = wire::decode(&wire::encode(&old_all()).unwrap()).expect("an older client's Draws reads");
        assert!(new.dock && new.drag && new.windows && new.desks && new.tab_drops, "{new:?}");
        assert!(!new.apps && !new.layers, "an older client draws no app itself: {new:?}");
        assert_eq!(new.hints, HintKinds::NONE);
        let old: OldDraws = wire::decode(&wire::encode(&Draws::ALL).unwrap()).expect("an older server reads this client's Draws");
        assert_eq!(old, old_all(), "an older server sees the parts it knows and skips the rest");
    }

    // T15: the flags of the motions the client is to move itself (part B)
    // and the four parts it is to draw itself; a recolour in the look.
    // Looked at on the wire (`ciborium::Value`), so that these tests build
    // the same before and after the fields and variants are added.

    use ciborium::Value;

    /// Every flag of part B, as the wire names it.
    const B_FLAGS: [&str; 12] = ["minimize", "halo", "wall_change", "recolor", "bar_shift", "spin", "tab_reveal", "swipe", "shot", "password", "orb", "lock"];

    /// The new parts by name, each with its flag.
    const NEW_PARTS: [(&str, &str); 4] = [("Shot", "shot"), ("Password", "password"), ("Orb", "orb"), ("Lock", "lock")];

    /// The parts there were before T15.
    const OLD_PARTS: [Part; 8] = [Part::Toast, Part::Menus, Part::Bar, Part::Hud, Part::Windows, Part::Notice, Part::Control, Part::Command];

    /// `key` of a map on the wire; `None` when it is not there.
    fn field(value: &Value, key: &str) -> Option<Value> {
        let Value::Map(fields) = value else { panic!("a map: {value:?}") };
        fields.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v.clone())
    }

    /// The part the wire names `name`.
    fn part(name: &str) -> Part {
        wire::decode(&wire::encode(&name).unwrap()).unwrap_or_else(|e| panic!("this build has no Part::{name}: {e}"))
    }

    /// `Draws` with only `flags` on, as a client that asks for just those sends it.
    fn draws_with(flags: &[&str]) -> Draws {
        let map = Value::Map(flags.iter().map(|f| (Value::Text((*f).into()), Value::Bool(true))).collect());
        wire::decode(&wire::encode(&map).unwrap()).unwrap()
    }

    #[test]
    fn this_client_asks_for_every_b_motion_and_part() {
        let all = Value::serialized(&Draws::ALL).unwrap();
        let none = Value::serialized(&Draws::default()).unwrap();
        for flag in B_FLAGS {
            // Which of them it asks for is T15b's (and each motion's task's):
            // here only that every flag is on the wire.
            assert!(matches!(field(&all, flag), Some(Value::Bool(_))), "Draws::ALL.{flag} on the wire: {:?}", field(&all, flag));
            assert_eq!(field(&none, flag), Some(Value::Bool(false)), "Draws::default().{flag}: an older client asks for none of it");
        }
    }

    #[test]
    fn each_new_part_is_asked_by_its_own_flag() {
        let old_flags = [
            "dock", "drag", "toast", "menus", "bar", "hud", "notice", "wall", "reveal", "windows", "control", "command", "desks", "tab_drops", "apps", "layers",
        ];
        let all_old = draws_with(&old_flags);
        for (name, flag) in NEW_PARTS {
            let p = part(name);
            assert!(!Draws::default().asks(p), "an older client does not ask for Part::{name}");
            assert!(!all_old.asks(p), "the parts' flags before T15 do not ask for Part::{name}");
            let only = draws_with(&[flag]);
            assert!(only.asks(p), "`{flag}` asks for Part::{name}");
            for (other, _) in NEW_PARTS.iter().filter(|(o, _)| *o != name) {
                assert!(!only.asks(part(other)), "`{flag}` asks for Part::{other} too");
            }
            for old in OLD_PARTS {
                assert!(!only.asks(old), "`{flag}` asks for {old:?} too");
            }
        }
    }

    /// `Draws` as it was after the apps' scenes (T9), before part B: what
    /// a client and a server of that build read and send.
    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct DrawsBeforeB {
        dock: bool,
        drag: bool,
        toast: bool,
        menus: bool,
        bar: bool,
        hud: bool,
        notice: bool,
        wall: bool,
        reveal: bool,
        windows: bool,
        control: bool,
        command: bool,
        desks: bool,
        tab_drops: bool,
        apps: bool,
        layers: bool,
        hints: u32,
    }

    fn before_b_all() -> DrawsBeforeB {
        DrawsBeforeB {
            dock: true, drag: true, toast: true, menus: true, bar: true, hud: true, notice: true, wall: true, reveal: true, windows: true, control: true,
            command: true, desks: true, tab_drops: true, apps: true, layers: true, hints: 0b1_1111,
        }
    }

    #[test]
    fn draws_of_the_build_before_b_and_of_this_one_read_each_other() {
        let new: Draws = wire::decode(&wire::encode(&before_b_all()).unwrap()).expect("a client of the build before B reads");
        assert!(new.dock && new.windows && new.apps && new.layers && new.hints == HintKinds::ALL, "what it asked for stays: {new:?}");
        let value = Value::serialized(&new).unwrap();
        for flag in B_FLAGS {
            assert_eq!(field(&value, flag), Some(Value::Bool(false)), "a client of the build before B did not ask for `{flag}`");
        }
        for (name, _) in NEW_PARTS {
            assert!(!new.asks(part(name)), "a client of the build before B draws Part::{name} itself");
        }
        let old: DrawsBeforeB = wire::decode(&wire::encode(&Draws::ALL).unwrap()).expect("a server of the build before B reads this client's Draws");
        assert_eq!(old, before_b_all(), "it sees what it knows and skips the rest");
    }

    /// `Look` as it was before the recolour.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct LookBefore {
        theme: Theme,
        mode: Mode,
        blur: bool,
        solid: bool,
        motion: bool,
    }

    /// A recolour on the wire: the accent it goes from, the event by its
    /// number and how long ago it started when sent (no moment of the
    /// server's clock).
    #[derive(Clone, Debug, Serialize)]
    struct Recolor {
        from: [nova_theme::Color; 2],
        event: u32,
        ago_ms: u32,
    }

    /// `Look` of a build with the recolour.
    #[derive(Serialize)]
    struct LookWithRecolor {
        theme: Theme,
        mode: Mode,
        blur: bool,
        solid: bool,
        motion: bool,
        recolor: Option<Recolor>,
    }

    fn look_before() -> LookBefore {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        LookBefore { theme, mode: Mode::Dark, blur: true, solid: false, motion: true }
    }

    #[test]
    fn the_look_carries_a_recolour_and_old_and_new_read_each_other() {
        let b = look_before();
        let recolor = Recolor { from: [nova_theme::Color::rgba(0.0, 0.48, 1.0, 1.0), nova_theme::Color::WHITE], event: 4, ago_ms: 16 };
        let with = LookWithRecolor { theme: b.theme.clone(), mode: b.mode, blur: b.blur, solid: b.solid, motion: b.motion, recolor: Some(recolor.clone()) };
        let bytes = wire::encode(&with).unwrap();
        let look: Look = wire::decode(&bytes).expect("a look with a recolour reads");
        assert_eq!(
            field(&Value::serialized(&look).unwrap(), "recolor"),
            Some(Value::serialized(&recolor).unwrap()),
            "Look.recolor: RecolorModel {{ from: [Color; 2], event: u32, ago_ms: u32 }} goes on as it came"
        );
        let old: LookBefore = wire::decode(&bytes).expect("an older client skips the recolour");
        assert_eq!(old, b);
        let from_old: Look = wire::decode(&wire::encode(&b).unwrap()).expect("a look of an older server reads");
        let recolor = field(&Value::serialized(&from_old).unwrap(), "recolor");
        assert!(matches!(recolor, None | Some(Value::Null)), "an older server's look recolours nothing: {recolor:?}");
        assert_eq!(wire::decode::<LookBefore>(&wire::encode(&from_old).unwrap()).unwrap(), b, "and is the same look");
    }

    // T15b: the client asks only for what it moves itself. A server that
    // leaves a motion to the client stops moving it in its own frames, so
    // a flag the client asks for before it plays that motion leaves the
    // motion out on the Mac. The parts' flags are checked against the
    // client's drawers in nova-remote-client (local/parts.rs).

    /// The motions of stages 9–12 the client does not move yet. The task
    /// that teaches the client one takes it off this list in the same
    /// change that turns its flag on in [`Draws::ALL`].
    const MOTIONS_NOT_MOVED_YET: [&str; 0] = [];

    // T61: the client opens a new tab's screen in a circle itself
    // (`WinStart::TabReveal`), so it asks the server to tell it.
    #[test]
    fn t61_this_client_asks_for_the_tab_reveal() {
        let all = Draws::ALL;
        assert!(all.tab_reveal, "Draws::ALL asks for the tab reveal: the client moves it (and MOTIONS_NOT_MOVED_YET has it no more)");
        assert!(!MOTIONS_NOT_MOVED_YET.contains(&"tab_reveal"), "the tab reveal is moved by this client");
        assert!(!Draws::default().tab_reveal, "an older client, which asks for nothing, is not told it");
    }

    #[test]
    fn t15b_this_client_asks_for_no_motion_it_does_not_move_yet() {
        let all = Value::serialized(&Draws::ALL).unwrap();
        let mut asked = Vec::new();
        for flag in MOTIONS_NOT_MOVED_YET {
            assert!(B_FLAGS.contains(&flag), "`{flag}` is a flag of part B");
            match field(&all, flag) {
                Some(Value::Bool(false)) => {}
                Some(Value::Bool(true)) => asked.push(flag),
                other => panic!("Draws.{flag} on the wire: {other:?}"),
            }
        }
        assert!(
            asked.is_empty(),
            "Draws::ALL asks the server to leave {asked:?} to this client, which does not move them yet: a server that does would show them on the Mac without the motion"
        );
    }
}
