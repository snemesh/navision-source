// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system as the control centre shows it: Wi‑Fi, Bluetooth, sound,
//! brightness and batteries, and the changes that can be asked of it.
//! Every part is known, missing on this computer, or not read yet.

pub use crate::bluetooth::{Bluetooth, BluetoothSet, Device, DeviceKind, Distance, KindGroup, Nameless, PairStep, Pairing};
pub use crate::media::{Media, Playback};
pub use crate::sound::{AudioOutput, OutputKind, Sound};
pub use crate::wifi::{JoinStep, Joining, KnownNetwork, Network, Passphrase, Security, Wifi};
use crate::headset::HeadsetSet;
use crate::packages::{Package, Packages};
use serde::{Deserialize, Serialize};

/// One part of the system state.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
pub enum Part<T> {
    /// Not read yet.
    #[default]
    Unknown,
    /// This computer has no hardware or no service for it.
    Missing,
    Ready(T),
}

impl<T> Part<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Part::Ready(value) => Some(value),
            _ => None,
        }
    }

    fn ready_mut(&mut self) -> Option<&mut T> {
        match self {
            Part::Ready(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemState {
    pub wifi: Part<Wifi>,
    pub bluetooth: Part<Bluetooth>,
    pub sound: Part<Sound>,
    pub brightness: Part<Brightness>,
    pub batteries: Part<Vec<Battery>>,
    /// The power profile (power-profiles-daemon); missing without it.
    pub profile: Part<PowerProfile>,
    /// Programs being removed (apt, snap, flatpak).
    pub packages: Part<Packages>,
    /// The media player the keys ⏮ ⏯ ⏭ steer (MPRIS).
    pub media: Part<Media>,
    /// What the computer draws; missing without a meter it may read.
    pub draw: Part<Draw>,
}

/// What the computer draws, as its processor's energy meter (RAPL) counts
/// it: the processor with the graphics in it, not the monitor or the disks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Draw {
    /// Watts over the last seconds; none until measured
    /// ([`Change::Metering`]), which takes two readings.
    pub watts: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Brightness {
    pub percent: u8,
    /// The monitors it changes.
    pub displays: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Battery {
    pub name: String,
    pub kind: BatteryKind,
    pub percent: u8,
    pub charge: Charge,
    /// It powers the computer (a laptop's), not a device of it.
    pub system: bool,
    /// Minutes until empty (discharging) or full (charging), when known.
    pub minutes: Option<u32>,
    /// The charge over the last hours, oldest first, in percent.
    pub history: Vec<u8>,
}

/// A Фокус mode. NovaOS keeps it (`settings.json`), not `nova-sysd`; it is
/// here because the control centre and the control socket share it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusMode {
    /// «Не беспокоить».
    #[default]
    DoNotDisturb,
    /// «Работа».
    Work,
    /// «Сон».
    Sleep,
    /// «Личное».
    Personal,
}

impl FocusMode {
    pub const ALL: [FocusMode; 4] = [FocusMode::DoNotDisturb, FocusMode::Work, FocusMode::Sleep, FocusMode::Personal];
}

/// A power profile of power-profiles-daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerProfile {
    Saver,
    #[default]
    Balanced,
    Performance,
}

impl PowerProfile {
    pub const ALL: [PowerProfile; 3] = [PowerProfile::Saver, PowerProfile::Balanced, PowerProfile::Performance];
}

/// What a battery is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryKind {
    Computer,
    Keyboard,
    Mouse,
    Touchpad,
    Headset,
    Gamepad,
    Pen,
    Phone,
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Charge {
    Charging,
    Discharging,
    Full,
    #[default]
    #[serde(other)]
    Unknown,
}

/// The parts of the state, each kept by one source in `nova-sysd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Domain {
    Wifi,
    Bluetooth,
    Sound,
    Brightness,
    Batteries,
    Profile,
    Packages,
    Media,
    Draw,
}

impl Domain {
    pub const ALL: [Domain; 9] = [Domain::Wifi, Domain::Bluetooth, Domain::Sound, Domain::Brightness, Domain::Batteries, Domain::Profile, Domain::Packages, Domain::Media, Domain::Draw];
}

/// A change asked of the system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Wifi(bool),
    /// Search for Wi‑Fi networks nearby while something shows them, or stop.
    WifiScan(bool),
    /// Join a network; a secure one the computer does not know takes a password.
    Join { ssid: String, #[serde(default)] password: Option<Passphrase>, #[serde(default)] hidden: bool },
    /// A failed join is dismissed.
    DismissJoin,
    /// Forget a network NovaOS saved.
    ForgetNetwork { ssid: String },
    Bluetooth(bool),
    /// Percent, at most 150; it unmutes.
    Volume(u8),
    Muted(bool),
    /// Percent up or down, as a volume key ([`Sound::step`]).
    VolumeStep(i8),
    /// Mute if sound plays, unmute if not: a volume key that does not know which.
    ToggleMute,
    /// Send sound to this output ([`AudioOutput::id`]).
    Output(u32),
    /// Record from this input ([`crate::AudioInput::id`]): it becomes the default source.
    Input(u32),
    /// A program's stream ([`crate::sound::PlayStream::id`]) to this percent of the slider, at most 150; it unmutes.
    StreamVolume { id: u32, volume: u8 },
    StreamMuted { id: u32, muted: bool },
    /// Percent.
    Brightness(u8),
    /// Connect a paired Bluetooth device, or let it go.
    Device { address: String, connect: bool },
    /// Search for Bluetooth devices nearby, or stop.
    Discover(bool),
    /// Pair with a device found nearby, then trust and connect it.
    Pair { address: String },
    /// Yes to the code of the pairing under way; no cancels it or, once it
    /// failed, dismisses it.
    Confirm(bool),
    /// Unpair a device: BlueZ forgets it and its keys.
    Forget { address: String },
    /// Set a feature of a connected headset that told of it ([`crate::Headset`]).
    Headset { address: String, set: HeadsetSet },
    /// The computer's name and visibility, a device connecting by itself,
    /// the search over again, the adapter reset ([`BluetoothSet`]).
    BluetoothSet(BluetoothSet),
    Profile(PowerProfile),
    /// Remove an installed package; it waits for one already on its way.
    Remove(Package),
    /// A media key for the player.
    Media(Playback),
    /// Measure what the computer draws while something shows it, or stop.
    Metering(bool),
}

impl Change {
    pub fn domain(&self) -> Domain {
        match self {
            Change::Wifi(_) | Change::WifiScan(_) | Change::Join { .. } | Change::DismissJoin | Change::ForgetNetwork { .. } => Domain::Wifi,
            Change::Bluetooth(_) | Change::Device { .. } | Change::Discover(_) | Change::Pair { .. } | Change::Confirm(_) | Change::Forget { .. } => Domain::Bluetooth,
            Change::Headset { .. } | Change::BluetoothSet(_) => Domain::Bluetooth,
            Change::Volume(_) | Change::Muted(_) | Change::VolumeStep(_) | Change::ToggleMute | Change::Output(_) => Domain::Sound,
            Change::StreamVolume { .. } | Change::StreamMuted { .. } => Domain::Sound,
            Change::Input(_) => Domain::Sound,
            Change::Brightness(_) => Domain::Brightness,
            Change::Profile(_) => Domain::Profile,
            Change::Remove(_) => Domain::Packages,
            Change::Media(_) => Domain::Media,
            Change::Metering(_) => Domain::Draw,
        }
    }

    /// Changes of the same slot replace each other: only the latest volume
    /// of a drag needs making, and one device's latest wish.
    pub fn same_slot(&self, other: &Change) -> bool {
        match (self, other) {
            (Change::Device { address: a, .. }, Change::Device { address: b, .. }) => a == b,
            (Change::ForgetNetwork { ssid: a }, Change::ForgetNetwork { ssid: b }) => a == b,
            (Change::Pair { address: a }, Change::Pair { address: b }) | (Change::Forget { address: a }, Change::Forget { address: b }) => a == b,
            // One headset's latest wish for one feature.
            (Change::Headset { address: a, set: x }, Change::Headset { address: b, set: y }) => a == b && x.same_feature(y),
            (Change::BluetoothSet(a), Change::BluetoothSet(b)) => a.same_slot(b),
            // Every removal is made: two of one package are one.
            (Change::Remove(a), Change::Remove(b)) => a == b,
            // One stream's latest volume of a drag.
            (Change::StreamVolume { id: a, .. }, Change::StreamVolume { id: b, .. }) => a == b,
            (Change::StreamMuted { id: a, .. }, Change::StreamMuted { id: b, .. }) => a == b,
            // Every key press counts.
            (Change::VolumeStep(_), _) | (Change::ToggleMute, _) | (Change::Media(_), _) => false,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }

    /// The change with its value kept in range.
    pub fn clamped(self) -> Change {
        match self {
            Change::Volume(v) => Change::Volume(v.min(150)),
            Change::StreamVolume { id, volume } => Change::StreamVolume { id, volume: volume.min(150) },
            Change::Brightness(v) => Change::Brightness(v.min(100)),
            other => other,
        }
    }
}

impl SystemState {
    /// Every part has been read (known or missing).
    pub fn known(&self) -> bool {
        Domain::ALL.into_iter().all(|d| !self.unknown(d))
    }

    fn unknown(&self, domain: Domain) -> bool {
        match domain {
            Domain::Wifi => self.wifi == Part::Unknown,
            Domain::Bluetooth => self.bluetooth == Part::Unknown,
            Domain::Sound => self.sound == Part::Unknown,
            Domain::Brightness => self.brightness == Part::Unknown,
            Domain::Batteries => self.batteries == Part::Unknown,
            Domain::Profile => self.profile == Part::Unknown,
            Domain::Packages => self.packages == Part::Unknown,
            Domain::Media => self.media == Part::Unknown,
            Domain::Draw => self.draw == Part::Unknown,
        }
    }

    /// The state as it will be once `change` is made: what the control centre
    /// shows at once, before the system confirms it. Parts not known yet stay so.
    pub fn apply(&mut self, change: Change) {
        match change.clamped() {
            Change::Wifi(on) => {
                if let Some(w) = self.wifi.ready_mut() {
                    w.power(on);
                }
            }
            Change::WifiScan(on) => {
                if let Some(w) = self.wifi.ready_mut() {
                    w.scan(on);
                }
            }
            Change::Join { ssid, .. } => {
                if let Some(w) = self.wifi.ready_mut() {
                    w.join(&ssid);
                }
            }
            Change::DismissJoin => {
                if let Some(w) = self.wifi.ready_mut() {
                    w.dismiss();
                }
            }
            Change::ForgetNetwork { ssid } => {
                if let Some(w) = self.wifi.ready_mut() {
                    w.forget(&ssid);
                }
            }
            Change::Bluetooth(on) => {
                if let Some(b) = self.bluetooth.ready_mut() {
                    b.power(on);
                }
            }
            Change::Volume(v) => {
                if let Some(s) = self.sound.ready_mut() {
                    // Moving the volume brings the sound back, as in GNOME and macOS.
                    s.volume = v;
                    s.muted = false;
                }
            }
            Change::Muted(m) => {
                if let Some(s) = self.sound.ready_mut() {
                    s.muted = m;
                }
            }
            Change::VolumeStep(step) => {
                if let Some(s) = self.sound.ready_mut() {
                    s.step(step);
                }
            }
            Change::ToggleMute => {
                if let Some(s) = self.sound.ready_mut() {
                    s.muted = !s.muted;
                }
            }
            Change::Output(id) => {
                if let Some(s) = self.sound.ready_mut() {
                    s.choose(id);
                }
            }
            Change::Input(id) => {
                if let Some(s) = self.sound.ready_mut() {
                    s.choose_input(id);
                }
            }
            Change::StreamVolume { id, volume } => {
                if let Some(s) = self.sound.ready_mut() {
                    s.set_stream(id, volume);
                }
            }
            Change::StreamMuted { id, muted } => {
                if let Some(s) = self.sound.ready_mut() {
                    s.mute_stream(id, muted);
                }
            }
            Change::Brightness(v) => {
                if let Some(b) = self.brightness.ready_mut() {
                    b.percent = v;
                }
            }
            Change::Device { address, connect } => {
                if let Some(b) = self.bluetooth.ready_mut() {
                    b.connect(&address, connect);
                }
            }
            Change::Discover(on) => {
                if let Some(b) = self.bluetooth.ready_mut() {
                    b.discover(on);
                }
            }
            Change::Pair { address } => {
                if let Some(b) = self.bluetooth.ready_mut() {
                    b.pair(&address);
                }
            }
            Change::Confirm(yes) => {
                if let Some(b) = self.bluetooth.ready_mut() {
                    b.confirm(yes);
                }
            }
            Change::Forget { address } => {
                if let Some(b) = self.bluetooth.ready_mut() {
                    b.forget(&address);
                }
            }
            Change::Headset { address, set } => {
                if let Some(b) = self.bluetooth.ready_mut() {
                    b.set_headset(&address, set);
                }
            }
            Change::BluetoothSet(set) => {
                if let Some(b) = self.bluetooth.ready_mut() {
                    b.set(set);
                }
            }
            Change::Profile(p) => {
                if let Some(now) = self.profile.ready_mut() {
                    *now = p;
                }
            }
            Change::Remove(package) => {
                if let Some(p) = self.packages.ready_mut() {
                    p.ask(package);
                }
            }
            Change::Media(key) => {
                if let Some(m) = self.media.ready_mut() {
                    key.apply(m);
                }
            }            // The watts come with the next readings.
            Change::Metering(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_have_a_stable_shape() {
        let state = SystemState {
            wifi: Part::Ready(Wifi { on: true, blocked: false, network: Some("DemoNet".into()), ..Default::default() }),
            bluetooth: Part::Missing,
            ..Default::default()
        };
        let text = serde_json::to_string(&state).unwrap();
        assert!(text.contains(r#""wifi":{"status":"ready","value":{"on":true,"blocked":false,"network":"DemoNet","networks":[],"can_join":false,"scanning":false,"joining":null,"known":[]}}"#), "{text}");
        assert!(text.contains(r#""bluetooth":{"status":"missing"}"#), "{text}");
        assert!(text.contains(r#""sound":{"status":"unknown"}"#), "{text}");
        assert_eq!(serde_json::from_str::<SystemState>(&text).unwrap(), state);
    }

    #[test]
    fn older_and_newer_peers_still_understand_each_other() {
        // A part the reader does not know, a field it does not know, a part left out.
        let text = r#"{"wifi":{"status":"ready","value":{"on":true,"band":"5 GHz"}},"radio":{"status":"missing"},
            "batteries":{"status":"ready","value":[{"name":"Pencil","kind":"stylus","percent":40,"charge":"wireless"}]}}"#;
        let state: SystemState = serde_json::from_str(text).unwrap();
        assert_eq!(state.wifi, Part::Ready(Wifi { on: true, ..Default::default() }));
        assert_eq!(state.sound, Part::Unknown);
        let pencil = &state.batteries.ready().unwrap()[0];
        assert_eq!((pencil.kind, pencil.charge, pencil.percent), (BatteryKind::Other, Charge::Unknown, 40));
    }

    #[test]
    fn changes_name_their_slot_and_stay_in_range() {
        assert_eq!(serde_json::to_string(&Change::Volume(40)).unwrap(), r#"{"volume":40}"#);
        assert_eq!(serde_json::to_string(&Change::Wifi(false)).unwrap(), r#"{"wifi":false}"#);
        assert!(Change::Volume(10).same_slot(&Change::Volume(90)));
        assert!(!Change::Volume(10).same_slot(&Change::Muted(true)));
        assert!(!Change::VolumeStep(5).same_slot(&Change::VolumeStep(5)), "every key press counts");
        assert!(!Change::ToggleMute.same_slot(&Change::ToggleMute));
        assert!(Change::Output(47).same_slot(&Change::Output(61)), "only the last chosen output");
        assert_eq!(Change::Output(47).domain(), Domain::Sound);
        assert!(Change::Input(57).same_slot(&Change::Input(76)), "only the last chosen input");
        assert!(!Change::Input(57).same_slot(&Change::Output(57)), "an input is not an output");
        assert_eq!((Change::Input(76).domain(), serde_json::to_string(&Change::Input(76)).unwrap()), (Domain::Sound, r#"{"input":76}"#.to_string()));
        let stream = |id, volume| Change::StreamVolume { id, volume };
        assert!(stream(7, 10).same_slot(&stream(7, 90)), "one stream's latest volume");
        assert!(!stream(7, 10).same_slot(&stream(8, 10)), "another stream's is its own");
        assert_eq!(stream(7, 255).clamped(), stream(7, 150));
        assert_eq!(serde_json::to_string(&stream(7, 100)).unwrap(), r#"{"stream_volume":{"id":7,"volume":100}}"#);
        assert_eq!(Change::StreamMuted { id: 7, muted: true }.domain(), Domain::Sound);
        assert_eq!(serde_json::to_string(&Change::ToggleMute).unwrap(), r#""toggle_mute""#);
        let dev = |a: &str, c| Change::Device { address: a.into(), connect: c };
        assert!(dev("AA", true).same_slot(&dev("AA", false)), "one device's latest wish");
        assert!(!dev("AA", true).same_slot(&dev("BB", true)));
        assert_eq!(Change::Volume(10).domain(), Change::Muted(true).domain());
        assert_eq!(Change::Pair { address: "AA".into() }.domain(), Domain::Bluetooth);
        assert!(Change::Discover(true).same_slot(&Change::Discover(false)));
        let noise = |a: &str, m| Change::Headset { address: a.into(), set: HeadsetSet::Noise(m) };
        assert_eq!(noise("AA", crate::NoiseMode::Off).domain(), Domain::Bluetooth);
        assert!(noise("AA", crate::NoiseMode::Off).same_slot(&noise("AA", crate::NoiseMode::Cancel)), "a headset's latest mode");
        assert!(!noise("AA", crate::NoiseMode::Off).same_slot(&noise("BB", crate::NoiseMode::Off)));
        assert!(!noise("AA", crate::NoiseMode::Off).same_slot(&Change::Headset { address: "AA".into(), set: HeadsetSet::Conversation(true) }));
        assert_eq!(serde_json::to_string(&noise("AA", crate::NoiseMode::Adaptive)).unwrap(), r#"{"headset":{"address":"AA","set":{"noise":"adaptive"}}}"#);
        assert!(!Change::Pair { address: "AA".into() }.same_slot(&Change::Pair { address: "BB".into() }));
        assert!(!Change::Pair { address: "AA".into() }.same_slot(&Change::Forget { address: "AA".into() }));
        assert_eq!(serde_json::to_string(&Change::Pair { address: "AA".into() }).unwrap(), r#"{"pair":{"address":"AA"}}"#);
        let remove = |n: &str| Change::Remove(Package::new(crate::packages::Origin::Apt, n));
        assert!(remove("xterm").same_slot(&remove("xterm")));
        assert!(!remove("xterm").same_slot(&remove("gimp")), "every removal is made");
        assert_eq!(serde_json::to_string(&remove("xterm")).unwrap(), r#"{"remove":{"origin":"apt","name":"xterm"}}"#);
        let join = Change::Join { ssid: "Дом".into(), password: Some(Passphrase::new("12345678".into())), hidden: false };
        assert_eq!(serde_json::to_string(&join).unwrap(), r#"{"join":{"ssid":"Дом","password":"12345678","hidden":false}}"#);
        assert!(!format!("{join:?}").contains("12345678"), "a password never shows in a log");
        assert_eq!(serde_json::from_str::<Change>(r#"{"join":{"ssid":"Кафе"}}"#).unwrap(), Change::Join { ssid: "Кафе".into(), password: None, hidden: false });
        assert_eq!(join.domain(), Domain::Wifi);
        assert!(Change::WifiScan(true).same_slot(&Change::WifiScan(false)));
        assert!(!Change::ForgetNetwork { ssid: "A".into() }.same_slot(&Change::ForgetNetwork { ssid: "B".into() }));
        assert_eq!(Change::Brightness(200).clamped(), Change::Brightness(100));
        assert_eq!(Change::Volume(255).clamped(), Change::Volume(150));
        assert!(!Change::Media(Playback::Next).same_slot(&Change::Media(Playback::Next)), "every skip counts");
        assert_eq!(Change::Media(Playback::PlayPause).domain(), Domain::Media);
        assert_eq!(serde_json::to_string(&Change::Media(Playback::Next)).unwrap(), r#"{"media":"next"}"#);
    }

    #[test]
    fn a_change_shows_at_once_but_never_invents_a_part() {
        let mut state = SystemState {
            wifi: Part::Ready(Wifi { on: true, blocked: false, network: Some("DemoNet".into()), ..Default::default() }),
            bluetooth: Part::Ready(Bluetooth { on: false, blocked: true, ..Default::default() }),
            sound: Part::Ready(Sound { volume: 40, muted: false, output: "HyperX".into(), ..Default::default() }),
            ..Default::default()
        };
        state.apply(Change::Wifi(false));
        assert_eq!(state.wifi.ready().unwrap(), &Wifi { on: false, blocked: false, network: None, ..Default::default() }, "off forgets the network");
        state.apply(Change::Bluetooth(true));
        assert!(!state.bluetooth.ready().unwrap().on, "a hardware switch wins");
        state.apply(Change::Muted(true));
        state.apply(Change::Volume(50));
        assert!(!state.sound.ready().unwrap().muted, "moving the volume unmutes");
        state.apply(Change::Volume(62));
        state.apply(Change::Muted(true));
        assert_eq!((state.sound.ready().unwrap().volume, state.sound.ready().unwrap().muted), (62, true));
        state.apply(Change::ToggleMute);
        state.apply(Change::VolumeStep(-5));
        assert_eq!((state.sound.ready().unwrap().volume, state.sound.ready().unwrap().muted), (57, false));
        state.apply(Change::Brightness(80));
        assert_eq!(state.brightness, Part::Unknown, "not read yet: nothing to change");
        assert!(!state.known());
        state.brightness = Part::Missing;
        state.batteries = Part::Ready(vec![]);
        assert!(!state.known(), "the power profile is not read yet");
        state.profile = Part::Missing;
        assert!(!state.known(), "nor the packages");
        state.packages = Part::Ready(Packages::default());
        assert!(!state.known(), "nor the player");
        state.media = Part::Ready(Media::default());
        assert!(!state.known(), "nor the meter");
        state.apply(Change::Metering(true));
        assert_eq!(state.draw, Part::Unknown, "measuring reads nothing by itself");
        state.draw = Part::Missing;
        assert!(state.known());
    }
}
