// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Bluetooth as NovaOS shows it: the radio, the paired devices, the ones
//! found nearby while Settings → Bluetooth searches, and a pairing under
//! way with the code it shows — and how a change of Bluetooth shows at once.
//! What the computer can be told beyond power and devices — its name, being
//! visible, a device connecting by itself, the search over again, the
//! adapter switched off and on — is a [`BluetoothSet`].

use crate::headset::{Headset, HeadsetSet};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Bluetooth {
    pub on: bool,
    /// A hardware switch keeps it off.
    pub blocked: bool,
    /// Names of the connected devices.
    pub connected: Vec<String>,
    /// Paired or connected devices, connected first.
    pub devices: Vec<Device>,
    /// The computer's name, as other devices see it.
    pub name: String,
    /// Devices nearby are being searched for.
    pub discovering: bool,
    /// Devices found nearby that are not paired, in the order they were
    /// found; only while searching. Those that tell no name are here too
    /// ([`Device::unnamed`]): headphones in pairing mode often do not.
    pub nearby: Vec<Device>,
    /// Devices heard nearby beyond [`Bluetooth::nearby`]'s rows (the
    /// farthest of a crowd), by maker and kind, the most first.
    pub nameless: Vec<Nameless>,
    /// Apple keyboards, mice and trackpads plugged in by cable, by name: on
    /// the cable they do not show to a search. Only while searching.
    pub cabled: Vec<String>,
    /// A pairing under way, or one that failed and is not dismissed yet.
    pub pairing: Option<Pairing>,
    /// PipeWire has no Bluetooth plugin ([`SOUND_PACKAGE`]): headphones and
    /// speakers connect, but no sound reaches them.
    pub no_sound: bool,
    /// PipeWire has no Bluetooth plugin, whatever is paired: what Settings
    /// → Bluetooth → «Дополнительно» says of sound.
    pub plugin_missing: bool,
    /// Devices searching nearby see the computer ([`BluetoothSet::Visible`]).
    pub discoverable: bool,
    /// Seconds BlueZ keeps it visible once turned on (0: until turned off).
    pub visible_for: u32,
}

/// How long the computer stays visible to devices searching, once turned
/// on: being seen by every phone around is for pairing, not for always.
/// Three minutes is BlueZ's own default and enough to find the computer
/// from a phone and pair; then BlueZ turns it off itself and the switch
/// shows it — the user turns it on again if they need more.
pub const VISIBLE_SECS: u32 = 180;

/// The package that carries sound to Bluetooth: PipeWire's BlueZ plugin.
/// Only «Suggests» of PipeWire and WirePlumber, so NovaOS lists it itself
/// (`scripts/session-packages`).
pub const SOUND_PACKAGE: &str = "libspa-0.2-bluetooth";

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    /// The device's address: what a change names it by.
    pub address: String,
    pub name: String,
    pub kind: DeviceKind,
    pub connected: bool,
    /// Its battery, in percent, when it tells.
    pub battery: Option<u8>,
    /// Who made it, when it tells («Apple», «Xiaomi»); empty if not.
    pub maker: String,
    /// How loud it was heard in this search, in dBm.
    pub rssi: Option<i16>,
    /// What a connected headset told of its own features (AirPods); `None`
    /// for a device that tells nothing beyond Bluetooth.
    pub headset: Option<Headset>,
    /// It connects by itself when on and near (BlueZ's `Trusted`).
    pub trusted: bool,
    /// It told no name: `name` is empty and [`Device::label`] says what it is.
    pub unnamed: bool,
}

/// What a Bluetooth device's kind is for: what the list filters by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindGroup {
    /// Every kind.
    #[default]
    All,
    /// Headphones, headsets and speakers.
    Sound,
    /// Keyboards, mice, trackpads and gamepads.
    Input,
    /// Phones, computers, watches, sensors and the rest.
    Other,
}

impl KindGroup {
    pub const ALL: [KindGroup; 4] = [KindGroup::All, KindGroup::Sound, KindGroup::Input, KindGroup::Other];

    /// Whether a device of `kind` belongs here.
    pub fn holds(self, kind: DeviceKind) -> bool {
        match self {
            KindGroup::All => true,
            KindGroup::Sound => kind.plays_sound(),
            KindGroup::Input => kind.takes_input(),
            KindGroup::Other => !kind.plays_sound() && !kind.takes_input(),
        }
    }
}

/// What the computer is told beyond power and devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BluetoothSet {
    /// The computer's name as other devices see it (BlueZ's `Alias` of the
    /// adapter); empty gives back the system's name.
    Name(String),
    /// Devices searching nearby see the computer, for [`VISIBLE_SECS`]; a
    /// device pairing from there is asked about like any pairing.
    Visible(bool),
    /// A paired device connects by itself when on and near, or waits to be
    /// connected (BlueZ's `Trusted`).
    AutoConnect { address: String, on: bool },
    /// The search starts over: the list is made again, nearest first.
    Rescan,
    /// The adapter is switched off and on, and the search started again:
    /// what helps an adapter that stopped answering. Connected devices
    /// come back by themselves.
    Reset,
}

impl BluetoothSet {
    /// Two of one slot replace each other: one device's latest wish.
    pub fn same_slot(&self, other: &BluetoothSet) -> bool {
        match (self, other) {
            (BluetoothSet::AutoConnect { address: a, .. }, BluetoothSet::AutoConnect { address: b, .. }) => a == b,
            // Each press of «искать заново» and «Сбросить» counts.
            (BluetoothSet::Rescan | BluetoothSet::Reset, _) => false,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

/// `text` as a Bluetooth address, `AA:BB:CC:DD:EE:FF` in capitals; with
/// dashes, spaces or none between the bytes too. `None` if it is not one.
pub fn address(text: &str) -> Option<String> {
    let hex: String = text.chars().filter(|c| !matches!(c, ':' | '-' | ' ' | '.')).collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Vec<String> = hex.as_bytes().chunks(2).map(|b| String::from_utf8_lossy(b).to_ascii_uppercase()).collect();
    Some(bytes.join(":"))
}

/// Devices nearby without a name, of one maker (empty: not told) and one
/// kind (what their broadcast says, if anything).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Nameless {
    pub maker: String,
    pub kind: DeviceKind,
    pub count: u16,
}

/// How far a device seems, by how loud it is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distance {
    /// Within a metre or two: on the desk.
    Near,
    /// In the room.
    Room,
    /// Behind a wall, or the neighbours'.
    Far,
}

impl Device {
    /// What the device is called in a row: its name, or for one that told
    /// none «Без имени» with who made it and what it is.
    pub fn label(&self) -> String {
        if !self.unnamed && !self.name.is_empty() {
            return self.name.clone();
        }
        let kind = (self.kind != DeviceKind::Other).then(|| self.kind.word());
        let maker = (!self.maker.is_empty()).then_some(self.maker.as_str());
        ["Без имени"].into_iter().chain(maker).chain(kind).collect::<Vec<_>>().join(" · ")
    }

    /// How far it seems; `None` when it was not heard in this search.
    pub fn distance(&self) -> Option<Distance> {
        Some(match self.rssi? {
            r if r >= -60 => Distance::Near,
            r if r >= -78 => Distance::Room,
            _ => Distance::Far,
        })
    }
}

/// What a Bluetooth device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Headset,
    /// A speaker or a sound system.
    Speaker,
    Keyboard,
    /// A mouse, a trackpad or a drawing tablet.
    Mouse,
    Gamepad,
    Phone,
    Computer,
    Watch,
    /// A heart rate belt, a fitness band, scales: health and sport sensors.
    Fitness,
    /// A TV or a display; Apple TV and HomePod as AirPlay receivers.
    Display,
    /// A tracker tag (AirTag) or a keyring.
    Tag,
    #[default]
    #[serde(other)]
    Other,
}

impl DeviceKind {
    /// Headphones, headsets and speakers: what sound goes to.
    pub fn plays_sound(self) -> bool {
        matches!(self, Self::Headset | Self::Speaker)
    }

    /// Keyboards, mice, trackpads and gamepads: what the user types and points with.
    pub fn takes_input(self) -> bool {
        matches!(self, Self::Keyboard | Self::Mouse | Self::Gamepad)
    }

    /// The kind in a word, lower case, as a label's part («наушники»).
    pub fn word(self) -> &'static str {
        match self {
            Self::Headset => "наушники",
            Self::Speaker => "колонка",
            Self::Keyboard => "клавиатура",
            Self::Mouse => "мышь",
            Self::Gamepad => "геймпад",
            Self::Phone => "телефон",
            Self::Computer => "компьютер",
            Self::Watch => "часы",
            Self::Fitness => "датчик",
            Self::Display => "экран",
            Self::Tag => "метка",
            Self::Other => "устройство",
        }
    }
}

/// Pairing with a device: who, and what it waits for.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pairing {
    pub address: String,
    pub name: String,
    pub kind: DeviceKind,
    pub step: PairStep,
    /// The device asked to pair (the computer was visible), not the user.
    pub incoming: bool,
}

/// Where a pairing is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum PairStep {
    /// Type `code` on the device (a keyboard), then Enter; `typed` digits
    /// are in so far, when the device tells.
    Type { code: String, typed: u8 },
    /// The device shows `code` too: the user says whether they match.
    Confirm { code: String },
    /// It did not work, and `reason` says why in words for the user.
    Failed { reason: String },
    /// Talking to the device; nothing to do but wait (or cancel). Last, so
    /// that a step this side does not know waits.
    #[default]
    #[serde(other)]
    Waiting,
}

impl PairStep {
    /// The code to show, if any.
    pub fn code(&self) -> Option<&str> {
        match self {
            PairStep::Type { code, .. } | PairStep::Confirm { code } => Some(code),
            _ => None,
        }
    }
}

impl Bluetooth {
    /// A device that should play sound but gets none: headphones or a
    /// speaker while PipeWire cannot reach Bluetooth.
    pub fn silent(&self, d: &Device) -> bool {
        self.no_sound && d.kind.plays_sound()
    }

    /// Paired or found, by address.
    pub fn device(&self, address: &str) -> Option<&Device> {
        self.devices.iter().chain(&self.nearby).find(|d| d.address == address)
    }

    pub(crate) fn power(&mut self, on: bool) {
        self.on = on && !self.blocked;
        if !self.on {
            self.connected.clear();
            self.discovering = false;
            self.nearby.clear();
            self.nameless.clear();
            self.cabled.clear();
        }
    }

    pub(crate) fn connect(&mut self, address: &str, connect: bool) {
        if let Some(d) = self.devices.iter_mut().find(|d| d.address == address) {
            d.connected = connect;
        }
        self.recount();
    }

    pub(crate) fn discover(&mut self, on: bool) {
        self.discovering = on && self.on;
        if !self.discovering {
            self.nearby.clear();
            self.nameless.clear();
            self.cabled.clear();
        }
    }

    /// Pairing starts with `address`: it waits on the device. One not
    /// found yet (typed by its address) is looked for by the search.
    pub(crate) fn pair(&mut self, address: &str) {
        let pairing = match self.device(address) {
            Some(d) => Pairing { address: d.address.clone(), name: d.label(), kind: d.kind, step: PairStep::Waiting, incoming: false },
            None if self.on && self::address(address).is_some() => {
                Pairing { address: address.to_owned(), name: address.to_owned(), step: PairStep::Waiting, ..Default::default() }
            }
            None => return,
        };
        self.pairing = Some(pairing);
    }

    /// What a [`BluetoothSet`] changes at once, before BlueZ tells it.
    pub(crate) fn set(&mut self, set: BluetoothSet) {
        match set {
            BluetoothSet::Name(name) if !name.trim().is_empty() => self.name = name.trim().to_owned(),
            BluetoothSet::Name(_) => {}
            BluetoothSet::Visible(on) => self.discoverable = on && self.on,
            BluetoothSet::AutoConnect { address, on } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.address == address) {
                    d.trusted = on;
                }
            }
            BluetoothSet::Rescan => {
                self.nearby.clear();
                self.nameless.clear();
            }
            BluetoothSet::Reset => {}
        }
    }

    /// The code is confirmed (the device goes on), or the pairing is
    /// cancelled or, having failed, dismissed.
    pub(crate) fn confirm(&mut self, yes: bool) {
        match &mut self.pairing {
            Some(p) if yes && matches!(p.step, PairStep::Confirm { .. }) => p.step = PairStep::Waiting,
            Some(_) if !yes => self.pairing = None,
            _ => {}
        }
    }

    /// A feature of a connected headset set (it tells back when made).
    pub(crate) fn set_headset(&mut self, address: &str, set: HeadsetSet) {
        if let Some(h) = self.devices.iter_mut().find(|d| d.address == address && d.connected).and_then(|d| d.headset.as_mut()) {
            h.apply(set);
        }
    }

    pub(crate) fn forget(&mut self, address: &str) {
        self.devices.retain(|d| d.address != address);
        self.recount();
    }

    fn recount(&mut self) {
        self.connected = self.devices.iter().filter(|d| d.connected).map(|d| d.name.clone()).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(address: &str, name: &str, connected: bool) -> Device {
        Device { address: address.into(), name: name.into(), kind: DeviceKind::Keyboard, connected, ..Default::default() }
    }

    fn radio() -> Bluetooth {
        Bluetooth {
            on: true,
            devices: vec![dev("AA", "Мышь", true), dev("BB", "Колонка", false)],
            discovering: true,
            nearby: vec![dev("CC", "Magic Keyboard", false)],
            nameless: vec![Nameless { maker: "Apple".into(), kind: DeviceKind::Phone, count: 9 }],
            cabled: vec!["Magic Keyboard with Touch ID".into()],
            ..Default::default()
        }
    }

    #[test]
    fn steps_have_a_stable_shape_and_unknown_ones_wait() {
        let typed = PairStep::Type { code: "024680".into(), typed: 2 };
        assert_eq!(serde_json::to_string(&typed).unwrap(), r#"{"step":"type","code":"024680","typed":2}"#);
        assert_eq!(serde_json::to_string(&PairStep::Waiting).unwrap(), r#"{"step":"waiting"}"#);
        assert_eq!(serde_json::from_str::<PairStep>(r#"{"step":"blink","times":3}"#).unwrap(), PairStep::Waiting);
        assert_eq!(typed.code(), Some("024680"));
        // An older peer's Bluetooth, without the new fields.
        let old: Bluetooth = serde_json::from_str(r#"{"on":true,"blocked":false,"connected":[],"devices":[]}"#).unwrap();
        assert_eq!((old.discovering, old.nearby.len(), old.pairing, old.nameless.len()), (false, 0, None, 0));
        let old: Device = serde_json::from_str(r#"{"address":"AA","name":"Колонка","kind":"speaker_bar","connected":false}"#).unwrap();
        assert_eq!((old.kind, old.maker.as_str(), old.rssi), (DeviceKind::Other, "", None), "a kind this side does not know is just a device");
    }

    #[test]
    fn only_sound_devices_go_silent_without_the_plugin() {
        let mut b = radio();
        let pods = Device { kind: DeviceKind::Headset, ..Default::default() };
        let mouse = Device { kind: DeviceKind::Mouse, ..Default::default() };
        assert!(!b.silent(&pods), "with the plugin they play");
        b.no_sound = true;
        assert!(b.silent(&pods) && b.silent(&Device { kind: DeviceKind::Speaker, ..Default::default() }));
        assert!(!b.silent(&mouse), "a mouse has no sound to lose");
        let old: Bluetooth = serde_json::from_str(r#"{"on":true}"#).unwrap();
        assert!(!old.no_sound, "an older service says nothing: no warning");
    }

    /// NovaOS installs with --no-install-recommends, and the plugin is only
    /// suggested: without this line Bluetooth headphones connect silent (13.11).
    #[test]
    fn the_session_installs_the_bluetooth_sound_plugin() {
        let listed = include_str!("../../../scripts/session-packages");
        assert!(listed.lines().any(|l| l.trim() == SOUND_PACKAGE), "scripts/session-packages must list {SOUND_PACKAGE}");
    }

    #[test]
    fn distance_from_how_loud_it_is() {
        let at = |rssi| Device { rssi, ..Default::default() }.distance();
        assert_eq!([at(Some(-45)), at(Some(-60)), at(Some(-70)), at(Some(-90)), at(None)], [Some(Distance::Near), Some(Distance::Near), Some(Distance::Room), Some(Distance::Far), None]);
    }

    #[test]
    fn pairing_starts_with_a_found_device_and_ends_when_dismissed() {
        let mut b = radio();
        b.pair("ZZ");
        assert_eq!(b.pairing, None, "nothing by that address");
        b.pair("CC");
        let p = b.pairing.clone().unwrap();
        assert_eq!((p.name.as_str(), p.kind, p.step), ("Magic Keyboard", DeviceKind::Keyboard, PairStep::Waiting));
        b.pairing.as_mut().unwrap().step = PairStep::Confirm { code: "123456".into() };
        b.confirm(true);
        assert_eq!(b.pairing.as_ref().unwrap().step, PairStep::Waiting, "confirmed: the device goes on");
        b.confirm(true);
        assert!(b.pairing.is_some(), "nothing to confirm while waiting");
        b.confirm(false);
        assert_eq!(b.pairing, None, "cancelled");
    }

    #[test]
    fn a_connected_headset_shows_its_new_mode_at_once() {
        use crate::{NoiseMode, SystemState};
        let pods = Headset { noise: Some(NoiseMode::Cancel), modes: vec![NoiseMode::Cancel, NoiseMode::Transparency], ..Default::default() };
        let mut b = radio();
        b.devices[0].headset = Some(pods.clone());
        b.devices[1].headset = Some(pods);
        let mut state = SystemState { bluetooth: crate::Part::Ready(b), ..Default::default() };
        for address in ["AA", "BB"] {
            state.apply(crate::Change::Headset { address: address.into(), set: HeadsetSet::Noise(NoiseMode::Transparency) });
        }
        let b = state.bluetooth.ready().unwrap();
        let modes: Vec<_> = b.devices.iter().map(|d| d.headset.as_ref().unwrap().noise).collect();
        assert_eq!(modes, [Some(NoiseMode::Transparency), Some(NoiseMode::Cancel)], "only a connected one");
    }

    #[test]
    fn off_stops_the_search_and_forgetting_drops_the_device() {
        let mut b = radio();
        b.forget("AA");
        assert_eq!((b.devices.len(), b.connected.len()), (1, 0));
        b.connect("BB", true);
        assert_eq!(b.connected, ["Колонка"]);
        b.power(false);
        assert!(!b.discovering && b.nearby.is_empty() && b.connected.is_empty() && b.nameless.is_empty() && b.cabled.is_empty());
        b.discover(true);
        assert!(!b.discovering, "no search with the radio off");
    }

    #[test]
    fn a_nameless_device_says_what_it_is_and_groups_filter_by_kind() {
        let d = Device { unnamed: true, maker: "Apple".into(), kind: DeviceKind::Headset, ..Default::default() };
        assert_eq!(d.label(), "Без имени · Apple · наушники");
        assert_eq!(Device { unnamed: true, ..Default::default() }.label(), "Без имени");
        assert_eq!(dev("AA", "Мышь", false).label(), "Мышь");
        let kinds = [DeviceKind::Speaker, DeviceKind::Gamepad, DeviceKind::Watch];
        let into = |g: KindGroup| kinds.iter().filter(|k| g.holds(**k)).count();
        assert_eq!(KindGroup::ALL.map(into), [3, 1, 1, 1]);
        let old: Device = serde_json::from_str(r#"{"address":"AA","name":"Колонка"}"#).unwrap();
        assert!(!old.unnamed && !old.trusted, "an older service's device is named and not trusted");
    }

    #[test]
    fn an_address_is_read_however_it_is_typed() {
        assert_eq!(address("aa:bb:cc:dd:ee:0f").as_deref(), Some("AA:BB:CC:DD:EE:0F"));
        assert_eq!(address(" AA-BB-CC-DD-EE-FF ").as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        assert_eq!(address("aabbccddeeff").as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        assert_eq!(address("AA:BB:CC:DD:EE"), None);
        assert_eq!(address("GG:BB:CC:DD:EE:FF"), None);
    }

    #[test]
    fn sets_show_at_once_and_replace_their_own_slot() {
        let mut b = radio();
        b.set(BluetoothSet::Name("  Студия ".into()));
        b.set(BluetoothSet::Visible(true));
        b.set(BluetoothSet::AutoConnect { address: "AA".into(), on: true });
        assert_eq!((b.name.as_str(), b.discoverable, b.devices[0].trusted), ("Студия", true, true));
        b.set(BluetoothSet::Rescan);
        assert!(b.nearby.is_empty() && b.nameless.is_empty(), "the list is made again");
        b.pair("AA:BB:CC:DD:EE:FF");
        assert_eq!(b.pairing.as_ref().map(|p| p.name.as_str()), Some("AA:BB:CC:DD:EE:FF"), "one typed by its address is looked for");
        let ac = |a: &str, on| BluetoothSet::AutoConnect { address: a.into(), on };
        assert!(ac("AA", true).same_slot(&ac("AA", false)) && !ac("AA", true).same_slot(&ac("BB", true)));
        assert!(!BluetoothSet::Reset.same_slot(&BluetoothSet::Reset), "each reset is made");
        assert!(BluetoothSet::Visible(true).same_slot(&BluetoothSet::Visible(false)));
        let wire = serde_json::to_string(&crate::Change::BluetoothSet(ac("AA", true))).unwrap();
        assert_eq!(wire, r#"{"bluetooth_set":{"auto_connect":{"address":"AA","on":true}}}"#);
        let mut off = radio();
        off.power(false);
        off.set(BluetoothSet::Visible(true));
        assert!(!off.discoverable, "nobody sees a radio that is off");
    }
}
