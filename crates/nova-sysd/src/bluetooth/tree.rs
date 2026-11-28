// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! BlueZ's object tree read as NovaOS's Bluetooth: the first adapter (its
//! name and visibility), its paired devices and, while it searches, every
//! device found nearby — with a name or without — in the order they turned
//! up. A crowd keeps its nearest rows, the farthest are counted by maker.
//! Pure: the tree comes from `GetManagedObjects`.

use super::{headset::Connected, ident};
use crate::{dbus, rfkill};
use nova_system::{Bluetooth, Device, DeviceKind, Nameless};
use std::collections::HashMap;
use zbus::zvariant::OwnedObjectPath;

pub const ADAPTER: &str = "org.bluez.Adapter1";
pub const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";

pub type Objects = HashMap<OwnedObjectPath, HashMap<String, dbus::Props>>;

/// At most this many rows of devices nearby. Why: the state crosses the
/// service's socket on every change of a signal, and a station or an
/// office hears a hundred phones and watches, more than anyone reads. What
/// it cuts: the farthest of them, by signal — they are counted by maker
/// instead ([`nova_system::Nameless`]), and the device the user brings
/// close is always among the rows. Twice the old 24, which cut the newest
/// device off in a crowd: they were kept in the order found.
const NEARBY: usize = 48;

pub fn adapter_path(objects: &Objects) -> Option<OwnedObjectPath> {
    let mut adapters: Vec<&OwnedObjectPath> = objects.iter().filter(|(_, ifaces)| ifaces.contains_key(ADAPTER)).map(|(p, _)| p).collect();
    adapters.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    adapters.first().map(|p| (*p).clone())
}

/// The object path of the device at `address`.
pub fn device_path(objects: &Objects, address: &str) -> Option<String> {
    objects
        .iter()
        .find(|(_, ifaces)| ifaces.get(DEVICE).and_then(|p| p.get("Address")).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).as_deref() == Some(address))
        .map(|(p, _)| p.as_str().to_owned())
}

/// What the tree says, beyond the state: the object paths of paired
/// devices, and the services of the connected ones.
pub struct Read {
    pub bluetooth: Bluetooth,
    pub paired: Vec<String>,
    pub connected: Vec<Connected>,
}

/// The state BlueZ's object tree describes; `None` without an adapter.
/// `order` keeps the addresses of devices nearby in the order they were
/// found, so that rows do not jump while signals change.
pub fn describe(mut objects: Objects, switch: Option<rfkill::Switch>, order: &mut Vec<String>) -> Option<Read> {
    let adapter = adapter_path(&objects)?;
    let mut props = objects.get_mut(&adapter).and_then(|i| i.remove(ADAPTER)).unwrap_or_default();
    let powered = dbus::take::<bool>(&mut props, "Powered").unwrap_or(false);
    let name = dbus::take::<String>(&mut props, "Alias").or_else(|| dbus::take(&mut props, "Name")).unwrap_or_default();
    let blocked = switch.is_some_and(|s| s.hard);
    let on = powered && switch.is_none_or(|s| s.on());
    let discovering = on && dbus::take::<bool>(&mut props, "Discovering") == Some(true);
    let discoverable = on && dbus::take::<bool>(&mut props, "Discoverable") == Some(true);
    let visible_for = dbus::take::<u32>(&mut props, "DiscoverableTimeout").unwrap_or(nova_system::bluetooth::VISIBLE_SECS);
    let mut devices: Vec<(String, Device)> = Vec::new();
    let mut nearby: Vec<Device> = Vec::new();
    let mut nameless: Vec<Nameless> = Vec::new();
    let mut paired_paths = Vec::new();
    let mut links = Vec::new();
    for (path, mut ifaces) in objects {
        let Some(mut props) = ifaces.remove(DEVICE) else { continue };
        let paired = dbus::take::<bool>(&mut props, "Paired").unwrap_or(false);
        let connected = on && dbus::take::<bool>(&mut props, "Connected") == Some(true);
        // Alias falls back to the address; only a told name is worth a row nearby.
        let told = dbus::take::<String>(&mut props, "Name");
        let alias = dbus::take::<String>(&mut props, "Alias");
        let (kind, maker) = ident::of(&mut props);
        let maker = maker.unwrap_or_default().to_owned();
        let address = dbus::take::<String>(&mut props, "Address").unwrap_or_default();
        let rssi = dbus::take::<i16>(&mut props, "RSSI");
        let trusted = dbus::take::<bool>(&mut props, "Trusted").unwrap_or(false);
        let battery = ifaces.get_mut(BATTERY).and_then(|b| dbus::take::<u8>(b, "Percentage"));
        if connected {
            links.push(Connected { address: address.clone(), uuids: dbus::take::<Vec<String>>(&mut props, "UUIDs").unwrap_or_default() });
        }
        if paired || connected {
            if paired {
                paired_paths.push(path.as_str().to_owned());
            }
            let name = alias.or(told).unwrap_or_else(|| "Устройство".into());
            devices.push((path.as_str().to_owned(), Device { address, name, kind, connected, battery, maker, rssi, trusted, ..Default::default() }));
        } else if discovering {
            // Heard in this search, or in the one before within BlueZ's
            // TemporaryTimeout (no signal yet): a row, with a name or not —
            // headphones in pairing mode often tell none until connected.
            let (name, unnamed) = match told {
                Some(told) => (alias.unwrap_or(told), false),
                None => (String::new(), true),
            };
            nearby.push(Device { address, name, kind, maker, rssi, unnamed, ..Default::default() });
        }
    }
    // Connected first; otherwise in the tree's order, which is stable.
    devices.sort_by(|a, b| b.1.connected.cmp(&a.1.connected).then_with(|| a.0.cmp(&b.0)));
    let devices: Vec<Device> = devices.into_iter().map(|(_, d)| d).collect();
    let connected = devices.iter().filter(|d| d.connected).map(|d| d.name.clone()).collect();
    order.retain(|a| nearby.iter().any(|d| &d.address == a));
    for d in &nearby {
        if !order.contains(&d.address) {
            order.push(d.address.clone());
        }
    }
    // A crowd: the farthest are counted, not listed.
    if nearby.len() > NEARBY {
        nearby.sort_by_key(|d| std::cmp::Reverse(d.rssi.unwrap_or(i16::MIN)));
        for d in nearby.split_off(NEARBY) {
            match nameless.iter_mut().find(|n| n.maker == d.maker && n.kind == d.kind) {
                Some(n) => n.count = n.count.saturating_add(1),
                None => nameless.push(Nameless { maker: d.maker, kind: d.kind, count: 1 }),
            }
        }
    }
    nearby.sort_by_key(|d| order.iter().position(|a| *a == d.address));
    // Told ones first, the most first; an untold maker and kind last.
    let untold = |n: &Nameless| (n.maker.is_empty(), n.kind == DeviceKind::Other);
    nameless.sort_by(|a, b| untold(a).cmp(&untold(b)).then(b.count.cmp(&a.count)).then_with(|| a.maker.cmp(&b.maker)));
    let bluetooth = Bluetooth { on, blocked, connected, devices, name, discovering, nearby, nameless, discoverable, visible_for, ..Default::default() };
    links.sort_by(|a, b| a.address.cmp(&b.address));
    Some(Read { bluetooth, paired: paired_paths, connected: links })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{OwnedValue, Str};

    fn path(p: &str) -> OwnedObjectPath {
        OwnedObjectPath::try_from(p).unwrap()
    }

    fn props(pairs: &[(&str, OwnedValue)]) -> dbus::Props {
        pairs.iter().map(|(k, v)| (k.to_string(), v.try_clone().unwrap())).collect()
    }

    fn text(s: &str) -> OwnedValue {
        OwnedValue::try_from(zbus::zvariant::Value::from(Str::from(s))).unwrap()
    }

    fn device(alias: &str, connected: bool) -> HashMap<String, dbus::Props> {
        let device = props(&[("Alias", text(alias)), ("Connected", OwnedValue::from(connected)), ("Paired", OwnedValue::from(true)), ("Icon", text("input-mouse")), ("Address", text(alias))]);
        HashMap::from([(DEVICE.to_string(), device), (BATTERY.to_string(), props(&[("Percentage", OwnedValue::from(80u8))]))])
    }

    /// A device heard nearby: `name` is what it told, if anything.
    fn stranger(address: &str, name: Option<&str>) -> HashMap<String, dbus::Props> {
        let mut p = props(&[("Alias", text(name.unwrap_or(&address.replace(':', "-")))), ("Paired", OwnedValue::from(false)), ("Address", text(address)), ("RSSI", OwnedValue::from(-60i16)), ("Icon", text("input-keyboard"))]);
        if let Some(name) = name {
            p.insert("Name".into(), text(name));
        }
        HashMap::from([(DEVICE.to_string(), p)])
    }

    fn tree(powered: bool) -> Objects {
        HashMap::from([
            (path("/org/bluez/hci0"), HashMap::from([(ADAPTER.to_string(), props(&[("Powered", OwnedValue::from(powered)), ("Alias", text("build-node"))]))])),
            (path("/org/bluez/hci0/dev_02"), device("Мышь MX", true)),
            (path("/org/bluez/hci0/dev_01"), device("Наушники Sails", true)),
            (path("/org/bluez/hci0/dev_03"), device("Колонка", false)),
        ])
    }

    fn searching(mut objects: Objects) -> Objects {
        let adapter = objects.get_mut(&path("/org/bluez/hci0")).unwrap().get_mut(ADAPTER).unwrap();
        adapter.insert("Discovering".into(), OwnedValue::from(true));
        objects
    }

    #[test]
    fn connected_devices_in_a_stable_order() {
        let read = describe(tree(true), Some(rfkill::Switch::default()), &mut Vec::new()).unwrap();
        let b = read.bluetooth;
        assert!(b.on);
        assert_eq!(b.name, "build-node");
        assert_eq!(b.connected, vec!["Наушники Sails", "Мышь MX"]);
        let names: Vec<&str> = b.devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Наушники Sails", "Мышь MX", "Колонка"], "connected first, then the paired one");
        assert_eq!((b.devices[0].kind, b.devices[0].battery, b.devices[2].connected), (DeviceKind::Mouse, Some(80), false));
        assert_eq!(read.paired.len(), 3);
        assert_eq!(device_path(&tree(true), "Колонка").as_deref(), Some("/org/bluez/hci0/dev_03"));
    }

    #[test]
    fn off_or_blocked_has_no_devices() {
        let off = describe(tree(false), None, &mut Vec::new()).unwrap().bluetooth;
        assert_eq!((off.on, off.connected.len(), off.devices.iter().filter(|d| d.connected).count()), (false, 0, 0));
        assert_eq!(off.devices.len(), 3, "paired devices stay listed while off");
        let hard = rfkill::Switch { soft: false, hard: true };
        assert!(describe(tree(true), Some(hard), &mut Vec::new()).unwrap().bluetooth.blocked);
        assert!(describe(HashMap::new(), None, &mut Vec::new()).is_none(), "no adapter");
    }

    #[test]
    fn nearby_are_every_stranger_in_the_order_they_were_found() {
        let mut objects = searching(tree(true));
        objects.insert(path("/org/bluez/hci0/dev_AA"), stranger("AA:00", Some("Magic Keyboard")));
        objects.insert(path("/org/bluez/hci0/dev_BB"), stranger("02:FA:CE:00:00:03", None));
        let mut order = vec!["CC:00".to_string()];
        let b = describe(objects.clone(), None, &mut order).unwrap().bluetooth;
        assert!(b.discovering);
        let found: Vec<(&str, bool)> = b.nearby.iter().map(|d| (d.address.as_str(), d.unnamed)).collect();
        assert_eq!(found.len(), 2, "a device without a name is a row too: {found:?}");
        let unnamed = b.nearby.iter().find(|d| d.unnamed).unwrap();
        assert_eq!((unnamed.name.as_str(), unnamed.kind, unnamed.label()), ("", DeviceKind::Keyboard, "Без имени · клавиатура".to_string()), "an address is not a name");
        assert_eq!(b.nearby.iter().find(|d| !d.unnamed).unwrap().name, "Magic Keyboard");
        assert!(!order.contains(&"CC:00".to_string()), "gone ones leave the order");
        let first = order.clone();
        objects.insert(path("/org/bluez/hci0/dev_0A"), stranger("0A:00", Some("Колонка Marshall")));
        let b = describe(objects.clone(), None, &mut order).unwrap().bluetooth;
        let addresses: Vec<&str> = b.nearby.iter().map(|d| d.address.as_str()).collect();
        assert_eq!(addresses[..2], first.iter().map(String::as_str).collect::<Vec<_>>()[..], "the first ones keep their places");
        assert_eq!(addresses[2], "0A:00", "the newcomer goes last, whatever its path");
        assert!(describe(tree(true), None, &mut order).unwrap().bluetooth.nearby.is_empty(), "not searching: nothing nearby");
    }

    /// The device brought close in a crowd is a row, whenever it was found:
    /// the old list kept the first 24 found and cut the newest off.
    #[test]
    fn a_crowd_keeps_its_nearest_and_counts_the_farthest() {
        let mut objects = searching(tree(true));
        for i in 0..NEARBY + 10 {
            let mut d = stranger(&format!("5A:00:00:00:{:02X}:00", i), None);
            d.get_mut(DEVICE).unwrap().insert("RSSI".into(), OwnedValue::from(-90i16));
            objects.insert(path(&format!("/org/bluez/hci0/dev_5A_{i}")), d);
        }
        let mut order = Vec::new();
        describe(objects.clone(), None, &mut order).unwrap();
        let mut pods = stranger("02:FA:CE:00:00:02", None);
        let p = pods.get_mut(DEVICE).unwrap();
        p.insert("RSSI".into(), OwnedValue::from(-40i16));
        p.insert("Icon".into(), text("audio-headset"));
        objects.insert(path("/org/bluez/hci0/dev_4C"), pods);
        let b = describe(objects, None, &mut order).unwrap().bluetooth;
        assert_eq!(b.nearby.len(), NEARBY);
        assert!(b.nearby.iter().any(|d| d.address == "02:FA:CE:00:00:02" && d.kind == DeviceKind::Headset), "the near headphones found last are listed");
        assert_eq!(b.nameless.iter().map(|n| u32::from(n.count)).sum::<u32>(), 11, "the rest counted");
    }

    #[test]
    fn the_adapter_tells_its_visibility_and_devices_their_trust() {
        let mut objects = tree(true);
        let adapter = objects.get_mut(&path("/org/bluez/hci0")).unwrap().get_mut(ADAPTER).unwrap();
        adapter.insert("Discoverable".into(), OwnedValue::from(true));
        adapter.insert("DiscoverableTimeout".into(), OwnedValue::from(120u32));
        objects.get_mut(&path("/org/bluez/hci0/dev_02")).unwrap().get_mut(DEVICE).unwrap().insert("Trusted".into(), OwnedValue::from(true));
        let b = describe(objects, None, &mut Vec::new()).unwrap().bluetooth;
        assert_eq!((b.discoverable, b.visible_for), (true, 120));
        let trusted: Vec<(&str, bool)> = b.devices.iter().map(|d| (d.name.as_str(), d.trusted)).collect();
        assert_eq!(trusted, [("Наушники Sails", false), ("Мышь MX", true), ("Колонка", false)]);
        let off = describe(tree(false), None, &mut Vec::new()).unwrap().bluetooth;
        assert!(!off.discoverable, "off is seen by nobody");
    }

    /// A device's manufacturer data, as BlueZ gives it: company → bytes.
    fn companies(ids: &[u16]) -> OwnedValue {
        // Apple's says «nearby info»: an iPhone, iPad, Mac or watch.
        let map: HashMap<u16, zbus::zvariant::Value> = ids.iter().map(|id| (*id, zbus::zvariant::Value::from(vec![0x10u8, 0x05]))).collect();
        OwnedValue::try_from(zbus::zvariant::Value::from(map)).unwrap()
    }

    #[test]
    fn makers_signals_and_the_nameless_counted() {
        let mut objects = searching(tree(true));
        let mut keyboard = stranger("AA:00", Some("Magic Keyboard"));
        let p = keyboard.get_mut(DEVICE).unwrap();
        p.insert("Modalias".into(), text("usb:v05ACp0267d0100"));
        p.insert("RSSI".into(), OwnedValue::from(-48i16));
        objects.insert(path("/org/bluez/hci0/dev_AA"), keyboard);
        for (i, ids) in [&[0x004c][..], &[0x004c], &[0x004c], &[0x038f], &[]].iter().enumerate() {
            let mut d = stranger(&format!("5A:00:00:00:00:0{i}"), None);
            let p = d.get_mut(DEVICE).unwrap();
            p.remove("Icon");
            p.insert("ManufacturerData".into(), companies(ids));
            objects.insert(path(&format!("/org/bluez/hci0/dev_5A_{i}")), d);
        }
        // Paired, telling only its appearance: the heart rate belt.
        let mut belt = device("AP_3595023254", false);
        let p = belt.get_mut(DEVICE).unwrap();
        p.remove("Icon");
        p.insert("Appearance".into(), OwnedValue::from(0x0341u16));
        objects.insert(path("/org/bluez/hci0/dev_74"), belt);
        let b = describe(objects, None, &mut Vec::new()).unwrap().bluetooth;
        let k = b.nearby.iter().find(|d| d.name == "Magic Keyboard").unwrap();
        assert_eq!((k.maker.as_str(), k.rssi, k.distance()), ("Apple", Some(-48), Some(nova_system::Distance::Near)));
        let mut told: Vec<(&str, DeviceKind)> = b.nearby.iter().filter(|d| d.unnamed).map(|d| (d.maker.as_str(), d.kind)).collect();
        told.sort_by_key(|(m, k)| (m.to_string(), format!("{k:?}")));
        assert_eq!(told, [("", DeviceKind::Other), ("Apple", DeviceKind::Phone), ("Apple", DeviceKind::Phone), ("Apple", DeviceKind::Phone), ("Xiaomi", DeviceKind::Other)], "rows, by what they told");
        assert!(b.nameless.is_empty(), "no crowd, nothing only counted");
        let belt = b.devices.iter().find(|d| d.name == "AP_3595023254").unwrap();
        assert_eq!(belt.kind, DeviceKind::Fitness);
    }
}
