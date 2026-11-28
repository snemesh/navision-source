// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sources that touch nothing: a fixed system (the kit's laptop, or a
//! desktop like the development server) that changes only when asked. The
//! headless backend runs the service with `--fake`, so checks never switch
//! off the real Wi‑Fi or turn up the real volume.

mod wifi;

use crate::source::{Poke, Source, Tell, Update};
use nova_system::{Cell, Headset, MicSide, NoiseMode, Wear};
use nova_system::{Media, Playback, AudioOutput, OutputKind, Battery, BatteryKind, Bluetooth, Brightness, Change, Charge, Device, DeviceKind, Domain, Draw, Nameless, Network, Packages, PairStep, Pairing, Part, PowerProfile, Removal, Security, Sound, PlayStream, SystemState, Wifi, KnownNetwork};
use nova_system::{AudioInput, InputKind};

/// Which computer to pretend to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The kit's: a laptop on battery, Bluetooth with three devices.
    Laptop,
    /// No battery of its own, a mouse's and a keyboard's instead, and a
    /// meter of what it draws; Bluetooth with nothing connected; a monitor
    /// without DDC/CI.
    Desktop,
}

impl Shape {
    pub fn parse(name: &str) -> Option<Shape> {
        match name {
            "" | "laptop" => Some(Shape::Laptop),
            "desktop" => Some(Shape::Desktop),
            _ => None,
        }
    }

    fn state(self) -> SystemState {
        let laptop = self == Shape::Laptop;
        let net = |ssid: &str, signal, secure, connected| Network {
            ssid: ssid.into(),
            signal,
            secure,
            connected,
            security: if secure { Security::Psk } else { Security::Open },
            known: connected,
            saved: false,
        };
        let dev = |address: &str, name: &str, kind, battery| Device { address: address.into(), name: name.into(), kind, connected: true, battery, ..Default::default() };
        let devices = if laptop {
            vec![
                dev("00:00:00:00:00:01", "Наушники Sails", DeviceKind::Headset, Some(80)),
                dev("00:00:00:00:00:02", "Клавиатура K3", DeviceKind::Keyboard, None),
                dev("00:00:00:00:00:03", "Мышь MX", DeviceKind::Mouse, None),
            ]
        } else {
            Vec::new()
        };
        // The kit's battery bars (px of 56), as percent.
        let history = [30u8, 40, 26, 48, 42, 34, 52, 44, 38, 46, 32, 20].map(|h| (u16::from(h) * 100 / 56) as u8).to_vec();
        SystemState {
            wifi: Part::Ready(Wifi {
                on: true,
                blocked: false,
                network: Some("Nova Studio".into()),
                // In the kit's order.
                networks: vec![net("Дом‑5G", 70, true, false), net("Nova Studio", 90, true, true), net("Гость", 40, false, false)],
                can_join: true,
                // The installer's network, and one NovaOS saved somewhere else.
                known: vec![
                    KnownNetwork { ssid: "Nova Studio".into(), saved: false, nearby: true },
                    KnownNetwork { ssid: "Дача".into(), saved: true, nearby: false },
                ],
                ..Default::default()
            }),
            bluetooth: Part::Ready(Bluetooth { on: true, connected: devices.iter().map(|d| d.name.clone()).collect(), devices, name: "Nova".into(), visible_for: nova_system::bluetooth::VISIBLE_SECS, ..Default::default() }),
            sound: Part::Ready(Sound {
                volume: 62,
                muted: false,
                output: "Динамики".into(),
                outputs: vec![
                    AudioOutput { id: 31, name: "Динамики".into(), kind: OutputKind::Analog, current: true },
                    AudioOutput { id: 32, name: "Монитор LG".into(), kind: OutputKind::Hdmi, current: false },
                    AudioOutput { id: 33, name: "Наушники Sails".into(), kind: OutputKind::Bluetooth, current: false },
                ],
                // One stuck low (#1353), one the voice lowers now.
                streams: vec![
                    PlayStream { id: 90, serial: 900, name: "Google Chrome".into(), icon: "google-chrome".into(), volume: 20, muted: false, ducked: false },
                    PlayStream { id: 91, serial: 901, name: "Музыка".into(), icon: String::new(), volume: 45, muted: false, ducked: true },
                ],
                // The headphones' microphone among them: its note shows.
                inputs: vec![
                    AudioInput { id: 41, name: "Встроенный микрофон".into(), kind: InputKind::Builtin, current: true },
                    AudioInput { id: 42, name: "HyperX QuadCast".into(), kind: InputKind::Usb, current: false },
                    AudioInput { id: 43, name: "Наушники Sails".into(), kind: InputKind::Bluetooth, current: false },
                ],
            }),
            // The desktop's monitor does not answer DDC/CI: NovaOS dims it itself.
            brightness: if laptop { Part::Ready(Brightness { percent: 80, displays: vec!["Встроенный экран".into()] }) } else { Part::Missing },
            batteries: Part::Ready(if laptop {
                vec![Battery { name: "Батарея".into(), kind: BatteryKind::Computer, percent: 78, charge: Charge::Discharging, system: true, minutes: Some(320), history }]
            } else {
                vec![
                    Battery { name: "G502 X PLUS".into(), kind: BatteryKind::Mouse, percent: 59, charge: Charge::Discharging, system: false, minutes: None, history: vec![70, 64, 59] },
                    Battery { name: "Magic Keyboard".into(), kind: BatteryKind::Keyboard, percent: 100, charge: Charge::Full, system: false, minutes: None, history: vec![100; 6] },
                ]
            }),
            profile: if laptop { Part::Ready(PowerProfile::Balanced) } else { Part::Missing },
            packages: Part::Ready(Packages::default()),
            media: Part::Ready(Media { player: "Музыка".into(), title: TRACKS[0].0.into(), artist: TRACKS[0].1.into(), playing: false }),
            // Measured only when asked, as the real meter.
            draw: if laptop { Part::Missing } else { Part::Ready(Draw::default()) },
        }
    }
}

/// What the fake desktop draws while measured.
pub const FAKE_WATTS: u32 = 42;

/// The fake player's album: ⏭ and ⏮ go round it.
const TRACKS: [(&str, &str); 3] = [("Lumen", "Nova Ensemble"), ("Северное сияние", "Аврора"), ("Glass Garden", "Nova Ensemble")];

/// The track `by` away from the one `media` plays.
fn skip(media: &mut Media, by: isize) {
    let at = TRACKS.iter().position(|(t, _)| *t == media.title).unwrap_or(0) as isize;
    let (title, artist) = TRACKS[(at + by).rem_euclid(TRACKS.len() as isize) as usize];
    (media.title, media.artist) = (title.into(), artist.into());
}

/// One fake source per domain.
pub fn sources(shape: Shape) -> Vec<Box<dyn Source>> {
    Domain::ALL.into_iter().map(|domain| Box::new(Fake { domain, state: shape.state(), tell: None }) as Box<dyn Source>).collect()
}

struct Fake {
    domain: Domain,
    state: SystemState,
    tell: Option<Tell>,
}

impl Fake {
    fn part(&self) -> Update {
        let s = self.state.clone();
        match self.domain {
            Domain::Wifi => Update::Wifi(s.wifi),
            Domain::Bluetooth => Update::Bluetooth(s.bluetooth),
            Domain::Sound => Update::Sound(s.sound),
            Domain::Brightness => Update::Brightness(s.brightness),
            Domain::Batteries => Update::Batteries(s.batteries),
            Domain::Profile => Update::Profile(s.profile),
            Domain::Packages => Update::Packages(s.packages),
            Domain::Media => Update::Media(s.media),
            Domain::Draw => Update::Draw(s.draw),
        }
    }
}

impl Source for Fake {
    fn domain(&self) -> Domain {
        self.domain
    }

    fn read(&mut self) -> Update {
        self.part()
    }

    fn watch(&mut self, _poke: Poke) {}

    fn tell(&mut self, tell: Tell) {
        self.tell = Some(tell);
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        if let Change::Remove(package) = change {
            return self.remove(package);
        }
        if let (Change::Media(key @ (Playback::Next | Playback::Previous)), Part::Ready(m)) = (&change, &mut self.state.media) {
            skip(m, if *key == Playback::Next { 1 } else { -1 });
            return Ok(Some(self.part()));
        }
        if let (Change::Metering(on), Part::Ready(d)) = (&change, &mut self.state.draw) {
            d.watts = on.then_some(FAKE_WATTS);
            return Ok(Some(self.part()));
        }
        if let Some(done) = self.pretend_wifi(&change) {
            return done;
        }
        if let Part::Ready(b) = &mut self.state.bluetooth {
            if pretend_pairing(b, &change) {
                return Ok(Some(self.part()));
            }
        }
        self.state.apply(change);
        if let Part::Ready(b) = &mut self.state.bluetooth {
            if b.discovering && b.nearby.is_empty() {
                let found = |&(a, n, k, maker, rssi): &(&str, &str, DeviceKind, &str, i16)| Device { maker: maker.into(), rssi: Some(rssi), unnamed: n.is_empty(), ..device(a, n, k, false) };
                b.nearby = NEARBY.iter().filter(|(a, ..)| b.devices.iter().all(|d| d.address != *a)).map(found).collect();
                // A crowd beyond the rows, counted by the service.
                b.nameless = vec![Nameless { maker: "Apple".into(), kind: DeviceKind::Display, count: 1 }];
            }
        }
        Ok(Some(self.part()))
    }
}

/// Devices a search finds (address, name — empty when it tells none —,
/// kind, maker, signal): a keyboard pairs with a code typed on it, the
/// headphones with a code confirmed, the speaker and the nameless
/// headphones without one. Phones nearby tell no name.
const NEARBY: [(&str, &str, DeviceKind, &str, i16); 12] = [
    ("00:00:00:00:00:0A", "Magic Keyboard", DeviceKind::Keyboard, "Apple", -50),
    ("00:00:00:00:00:0B", "AirPods", DeviceKind::Headset, "Apple", -68),
    ("00:00:00:00:00:0C", "Колонка JBL", DeviceKind::Speaker, "JBL", -84),
    ("02:FA:CE:00:00:02", "", DeviceKind::Headset, "Apple", -45),
    ("02:FA:CE:00:00:05", "", DeviceKind::Keyboard, "", -72),
    ("5A:00:00:00:00:01", "", DeviceKind::Phone, "Apple", -80),
    ("5A:00:00:00:00:02", "", DeviceKind::Phone, "Apple", -82),
    ("5A:00:00:00:00:03", "", DeviceKind::Phone, "Apple", -88),
    ("5A:00:00:00:00:04", "", DeviceKind::Phone, "Apple", -91),
    ("5A:00:00:00:00:05", "", DeviceKind::Phone, "Samsung", -79),
    ("5A:00:00:00:00:06", "", DeviceKind::Phone, "Samsung", -93),
    ("5A:00:00:00:00:07", "", DeviceKind::Other, "", -95),
];

fn device(address: &str, name: &str, kind: DeviceKind, connected: bool) -> Device {
    Device { address: address.into(), name: name.into(), kind, connected, ..Default::default() }
}

/// What the fake AirPods tell over their own protocol: AirPods Pro 2 as
/// heard on build-node, with a case in reach and a microphone setting.
fn airpods() -> Headset {
    let cell = |percent, charging| Some(Cell { percent, charging });
    Headset {
        product: "AirPods Pro".into(),
        model: "A2698".into(),
        firmware: "6807".into(),
        left: cell(96, false),
        right: cell(100, false),
        case: cell(54, true),
        left_worn: Some(Wear::InEar),
        right_worn: Some(Wear::InEar),
        noise: Some(NoiseMode::Cancel),
        modes: vec![NoiseMode::Transparency, NoiseMode::Adaptive, NoiseMode::Cancel],
        conversation: Some(true),
        mic: Some(MicSide::Auto),
        one_bud: Some(false),
        ..Default::default()
    }
}

/// Pairing as a device would go through it; true when `change` was one of it.
fn pretend_pairing(b: &mut Bluetooth, change: &Change) -> bool {
    let done = |b: &mut Bluetooth, address: &str| {
        if let Some(i) = b.nearby.iter().position(|d| d.address == address) {
            let mut d = b.nearby.remove(i);
            d.connected = true;
            d.trusted = true;
            if d.unnamed {
                // Connected, it tells its name.
                (d.name, d.unnamed) = ("Beats Fit Pro".into(), false);
            }
            // AirPods, once connected, tell their own features.
            d.headset = (d.name == "AirPods").then(airpods);
            b.connected.push(d.name.clone());
            b.devices.insert(0, d);
        }
        b.pairing = None;
    };
    match change {
        Change::Pair { address } => {
            let Some(d) = b.nearby.iter().find(|d| d.address == *address).cloned() else { return false };
            let step = match d.kind {
                DeviceKind::Keyboard => PairStep::Type { code: "482915".into(), typed: 0 },
                DeviceKind::Headset => PairStep::Confirm { code: "731904".into() },
                _ => {
                    done(b, address);
                    return true;
                }
            };
            b.pairing = Some(Pairing { name: d.label(), address: d.address, kind: d.kind, step, incoming: false });
            true
        }
        Change::Confirm(true) => {
            let Some(p) = b.pairing.clone().filter(|p| matches!(p.step, PairStep::Confirm { .. })) else { return false };
            done(b, &p.address);
            true
        }
        _ => false,
    }
}

impl Fake {
    /// Pretends to remove a package, telling progress for a second and a
    /// half; one whose name starts with `broken` fails.
    fn remove(&mut self, package: nova_system::Package) -> Result<Option<Update>, String> {
        for percent in [None, Some(0), Some(30), Some(60), Some(90)] {
            if let Some(tell) = &self.tell {
                tell.tell(Update::Packages(Part::Ready(Packages { removal: Some(Removal { package: package.clone(), percent }) })));
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        if package.name.starts_with("broken") {
            return Err(format!("E: Unable to remove {}", package.name));
        }
        Ok(Some(self.part()))
    }
}

/// A sound source that takes its time over every change and counts them.
#[cfg(test)]
pub struct Counting {
    volume: u8,
    made: std::sync::Arc<std::sync::Mutex<usize>>,
}

#[cfg(test)]
impl Counting {
    pub fn new() -> (Self, std::sync::Arc<std::sync::Mutex<usize>>) {
        let made = std::sync::Arc::new(std::sync::Mutex::new(0));
        (Self { volume: 0, made: made.clone() }, made)
    }

    fn part(&self) -> Update {
        Update::Sound(Part::Ready(Sound { volume: self.volume, muted: false, output: "Out".into(), ..Default::default() }))
    }
}

#[cfg(test)]
impl Source for Counting {
    fn domain(&self) -> Domain {
        Domain::Sound
    }

    fn read(&mut self) -> Update {
        self.part()
    }

    fn watch(&mut self, _poke: Poke) {}

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        std::thread::sleep(std::time::Duration::from_millis(20));
        *self.made.lock().unwrap() += 1;
        if let Change::Volume(v) = change {
            self.volume = v;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::HeadsetSet;

    fn bluetooth(source: &mut dyn Source) -> Bluetooth {
        match source.read() {
            Update::Bluetooth(Part::Ready(b)) => b,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_search_finds_devices_that_pair_as_theirs_do() {
        let mut fake = sources(Shape::Desktop).into_iter().find(|s| s.domain() == Domain::Bluetooth).unwrap();
        fake.apply(Change::Discover(true)).unwrap();
        let b = bluetooth(fake.as_mut());
        assert_eq!((b.nearby.len(), b.nearby.iter().filter(|d| d.unnamed).count()), (12, 9), "nameless ones are rows too");
        fake.apply(Change::Pair { address: "00:00:00:00:00:0A".into() }).unwrap();
        assert_eq!(bluetooth(fake.as_mut()).pairing.unwrap().step, PairStep::Type { code: "482915".into(), typed: 0 });
        fake.apply(Change::Confirm(false)).unwrap();
        assert_eq!(bluetooth(fake.as_mut()).pairing, None);
        fake.apply(Change::Pair { address: "00:00:00:00:00:0B".into() }).unwrap();
        fake.apply(Change::Confirm(true)).unwrap();
        let b = bluetooth(fake.as_mut());
        assert_eq!((b.pairing, b.connected.as_slice(), b.nearby.len()), (None, ["AirPods".to_string()].as_slice(), 11));
        assert_eq!(b.devices[0].headset.as_ref().unwrap().noise, Some(NoiseMode::Cancel), "AirPods tell their features");
        fake.apply(Change::Headset { address: "00:00:00:00:00:0B".into(), set: HeadsetSet::Noise(NoiseMode::Transparency) }).unwrap();
        fake.apply(Change::Headset { address: "00:00:00:00:00:0B".into(), set: HeadsetSet::Conversation(false) }).unwrap();
        let h = bluetooth(fake.as_mut()).devices[0].headset.clone().unwrap();
        assert_eq!((h.noise, h.conversation), (Some(NoiseMode::Transparency), Some(false)));
        fake.apply(Change::Forget { address: "00:00:00:00:00:0B".into() }).unwrap();
        assert!(bluetooth(fake.as_mut()).devices.is_empty());
    }

    #[test]
    fn the_computer_is_named_made_visible_and_a_device_left_to_be_connected() {
        use nova_system::BluetoothSet as S;
        let mut fake = sources(Shape::Desktop).into_iter().find(|s| s.domain() == Domain::Bluetooth).unwrap();
        fake.apply(Change::Discover(true)).unwrap();
        fake.apply(Change::Pair { address: "02:FA:CE:00:00:02".into() }).unwrap();
        assert_eq!(bluetooth(fake.as_mut()).pairing.unwrap().name, "Без имени · Apple · наушники");
        fake.apply(Change::Confirm(true)).unwrap();
        let b = bluetooth(fake.as_mut());
        assert!(b.devices[0].trusted && b.devices[0].name == "Beats Fit Pro", "the nameless headphones pair and tell their name");
        fake.apply(Change::BluetoothSet(S::AutoConnect { address: "02:FA:CE:00:00:02".into(), on: false })).unwrap();
        fake.apply(Change::BluetoothSet(S::Name("Студия".into()))).unwrap();
        fake.apply(Change::BluetoothSet(S::Visible(true))).unwrap();
        let b = bluetooth(fake.as_mut());
        assert_eq!((b.devices[0].trusted, b.name.as_str(), b.discoverable), (false, "Студия", true));
        fake.apply(Change::Pair { address: "AA:BB:CC:DD:EE:FF".into() }).unwrap();
        assert_eq!(bluetooth(fake.as_mut()).pairing.unwrap().name, "AA:BB:CC:DD:EE:FF", "one typed by its address is looked for");
    }
}
