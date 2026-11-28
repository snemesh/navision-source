// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Batteries through UPower: the computer's own and those of its devices
//! (keyboards, mice, headsets), as UPower sees them, told on every change by
//! its signals.

use crate::{
    dbus,
    source::{Poke, Source, Update},
};
use nova_system::{Battery, BatteryKind, Change, Charge, Domain, Part};
use zbus::{blocking::Connection, zvariant::OwnedObjectPath};

const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";
/// `UP_DEVICE_KIND_LINE_POWER`: the mains, not a battery.
const LINE_POWER: u32 = 1;
const BATTERY: u32 = 2;

pub struct UPower {
    bus: Option<Connection>,
}

impl UPower {
    pub fn new(bus: Option<Connection>) -> Self {
        Self { bus }
    }
}

/// UPower's device kind as ours.
fn kind(code: u32, system: bool) -> BatteryKind {
    match code {
        BATTERY if system => BatteryKind::Computer,
        5 => BatteryKind::Mouse,
        6 => BatteryKind::Keyboard,
        12 => BatteryKind::Gamepad,
        13 => BatteryKind::Pen,
        8 => BatteryKind::Phone,
        14 => BatteryKind::Touchpad,
        17 | 19 => BatteryKind::Headset,
        _ => BatteryKind::Other,
    }
}

/// UPower's `State`.
fn charge(code: u32) -> Charge {
    match code {
        1 | 5 => Charge::Charging,
        2 | 3 | 6 => Charge::Discharging,
        4 => Charge::Full,
        _ => Charge::Unknown,
    }
}

/// A battery from a device's properties; `None` for the mains and absent batteries.
fn battery(mut props: dbus::Props) -> Option<Battery> {
    let code = dbus::take::<u32>(&mut props, "Type")?;
    if code == LINE_POWER || dbus::take::<bool>(&mut props, "IsPresent") == Some(false) {
        return None;
    }
    let system = code == BATTERY && dbus::take::<bool>(&mut props, "PowerSupply").unwrap_or(false);
    let percent = dbus::take::<f64>(&mut props, "Percentage").unwrap_or(0.0).round().clamp(0.0, 100.0) as u8;
    let model = dbus::take::<String>(&mut props, "Model").unwrap_or_default();
    let vendor = dbus::take::<String>(&mut props, "Vendor").unwrap_or_default();
    let name = device_name(&model, &vendor).unwrap_or_else(|| "Батарея".into());
    let charge = charge(dbus::take(&mut props, "State").unwrap_or(0));
    let seconds = match charge {
        Charge::Discharging => dbus::take::<i64>(&mut props, "TimeToEmpty"),
        Charge::Charging => dbus::take::<i64>(&mut props, "TimeToFull"),
        _ => None,
    };
    let minutes = seconds.filter(|s| *s > 0).map(|s| (s / 60) as u32);
    Some(Battery { name, kind: kind(code, system), percent, charge, system, minutes, history: Vec::new() })
}

/// How many bars of history the battery sheet shows, and over how long.
const BARS: usize = 12;
const HOURS: u32 = 12;

/// The charge over the last hours from UPower's `GetHistory` (time, value,
/// state), oldest first; entries of an unknown state are left out.
fn history(mut points: Vec<(u32, f64, u32)>) -> Vec<u8> {
    points.retain(|(_, _, state)| *state != 0);
    points.sort_by_key(|(time, _, _)| *time);
    let start = points.len().saturating_sub(BARS);
    points[start..].iter().map(|(_, v, _)| v.round().clamp(0.0, 100.0) as u8).collect()
}

/// The device's name without its maker: «Apple Inc. Magic Keyboard with
/// Touch ID» → «Magic Keyboard with Touch ID». HID devices put the maker in
/// the model and leave the vendor empty.
fn device_name(model: &str, vendor: &str) -> Option<String> {
    let model = model.trim();
    let without = |prefix: &str| model.strip_prefix(prefix).map(str::trim).filter(|rest| !prefix.is_empty() && !rest.is_empty());
    let name = without(vendor.trim()).or_else(|| model.split_once(" Inc. ").map(|(_, rest)| rest.trim())).unwrap_or(model);
    Some(name.to_owned()).filter(|n| !n.is_empty())
}

impl Source for UPower {
    fn domain(&self) -> Domain {
        Domain::Batteries
    }

    fn read(&mut self) -> Update {
        let Some(bus) = &self.bus else { return Update::Batteries(Part::Missing) };
        let Ok(paths) = dbus::call::<_, Vec<OwnedObjectPath>>(bus, UPOWER, UPOWER_PATH, UPOWER, "EnumerateDevices", &()) else {
            return Update::Batteries(Part::Missing);
        };
        let mut batteries: Vec<Battery> = paths
            .iter()
            .filter_map(|p| {
                let mut b = battery(dbus::props(bus, UPOWER, p.as_str(), DEVICE).ok()?)?;
                let points = dbus::call(bus, UPOWER, p.as_str(), DEVICE, "GetHistory", &("charge", HOURS * 3600, BARS as u32)).unwrap_or_default();
                b.history = history(points);
                Some(b)
            })
            .collect();
        // The computer's own first, then by name.
        batteries.sort_by(|a, b| b.system.cmp(&a.system).then_with(|| a.name.cmp(&b.name)));
        Update::Batteries(Part::Ready(batteries))
    }

    fn watch(&mut self, poke: Poke) {
        if let Some(bus) = &self.bus {
            dbus::watch(bus, UPOWER, UPOWER_PATH, &poke);
        }
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        Err(format!("{change:?}: batteries take no changes"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{OwnedValue, Str, Value};

    fn text(s: &str) -> OwnedValue {
        OwnedValue::try_from(Value::from(Str::from(s))).unwrap()
    }

    fn device(code: u32, system: bool, percent: f64, state: u32, vendor: &str, model: &str) -> dbus::Props {
        [
            ("Type", OwnedValue::from(code)),
            ("PowerSupply", OwnedValue::from(system)),
            ("Percentage", OwnedValue::from(percent)),
            ("State", OwnedValue::from(state)),
            ("IsPresent", OwnedValue::from(true)),
            ("Vendor", text(vendor)),
            ("Model", text(model)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
    }

    #[test]
    fn history_oldest_first_without_unknown_states() {
        let points = vec![(30, 70.0, 2), (10, 90.0, 2), (20, 0.0, 0), (40, 64.6, 2)];
        assert_eq!(history(points), vec![90, 70, 65]);
        let many: Vec<(u32, f64, u32)> = (0..20).map(|t| (t, f64::from(t), 2)).collect();
        assert_eq!(history(many).len(), BARS, "the latest hours only");
    }

    #[test]
    fn a_keyboard_battery_and_the_mains() {
        let keyboard = battery(device(6, false, 100.0, 4, "Apple Inc.", "Apple Inc. Magic Keyboard with Touch ID")).unwrap();
        assert_eq!(keyboard, Battery { name: "Magic Keyboard with Touch ID".into(), kind: BatteryKind::Keyboard, percent: 100, charge: Charge::Full, system: false, minutes: None, history: vec![] });
        assert_eq!(battery(device(LINE_POWER, true, 0.0, 0, "", "AC")), None);
        assert_eq!(device_name("Apple Inc. Magic Keyboard with Touch ID", "").as_deref(), Some("Magic Keyboard with Touch ID"), "the maker in the model");
        assert_eq!(device_name("MX Master 3", "Logitech").as_deref(), Some("MX Master 3"));
        assert_eq!(device_name("Logitech MX Master 3", "Logitech").as_deref(), Some("MX Master 3"));
        assert_eq!(device_name("  ", ""), None);
        let laptop = battery(device(BATTERY, true, 77.6, 2, "", "")).unwrap();
        assert_eq!((laptop.kind, laptop.percent, laptop.charge, laptop.system, laptop.name.as_str()), (BatteryKind::Computer, 78, Charge::Discharging, true, "Батарея"));
    }
}
