// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a Bluetooth device is and who made it, from what BlueZ tells of it:
//! the icon BlueZ picked by its class, the appearance an LE device
//! announces, the maker in its device ID or manufacturer data, and for
//! Apple's devices the kind of message their broadcast carries.

use crate::dbus;
use nova_system::DeviceKind;
use std::collections::HashMap;
use zbus::zvariant::OwnedValue;

/// Apple's Bluetooth SIG company ID.
const APPLE: u16 = 0x004c;

/// The kind and maker told in `props` (BlueZ's `Icon`, `Appearance`,
/// `Modalias` and `ManufacturerData`).
pub fn of(props: &mut dbus::Props) -> (DeviceKind, Option<&'static str>) {
    let icon = dbus::take::<String>(props, "Icon").unwrap_or_default();
    let appearance = dbus::take::<u16>(props, "Appearance");
    let modalias = dbus::take::<String>(props, "Modalias");
    let data = dbus::take::<HashMap<u16, OwnedValue>>(props, "ManufacturerData").unwrap_or_default();
    let companies: Vec<u16> = data.keys().copied().collect();
    let kind = match kind(&icon, appearance) {
        DeviceKind::Other => data.get(&APPLE).and_then(|v| Vec::<u8>::try_from(v.try_clone().ok()?).ok()).map_or(DeviceKind::Other, |d| apple(&d)),
        known => known,
    };
    (kind, maker(&companies, modalias.as_deref()))
}

/// What an Apple device is, by the first message in its manufacturer data
/// (Continuity: a type byte, a length, the body).
fn apple(data: &[u8]) -> DeviceKind {
    match data.first() {
        // Proximity pairing: AirPods or Beats with the case open.
        Some(0x07) => DeviceKind::Headset,
        // An AirPlay receiver: Apple TV, HomePod.
        Some(0x09) => DeviceKind::Display,
        // Nearby info: an iPhone, iPad, Mac or Apple Watch, awake.
        Some(0x10) => DeviceKind::Phone,
        // Find My: an AirTag or a device away from its owner.
        Some(0x12) => DeviceKind::Tag,
        _ => DeviceKind::Other,
    }
}

/// What a device is: by its icon first, else by its appearance.
pub fn kind(icon: &str, appearance: Option<u16>) -> DeviceKind {
    match by_icon(icon) {
        DeviceKind::Other => appearance.map_or(DeviceKind::Other, by_appearance),
        known => known,
    }
}

/// BlueZ's icon names, picked by a classic device's class.
fn by_icon(icon: &str) -> DeviceKind {
    match icon {
        "audio-card" | "audio-speakers" => DeviceKind::Speaker,
        i if i.starts_with("audio-head") => DeviceKind::Headset,
        "input-keyboard" => DeviceKind::Keyboard,
        "input-mouse" | "input-tablet" => DeviceKind::Mouse,
        "input-gaming" => DeviceKind::Gamepad,
        i if i.starts_with("phone") => DeviceKind::Phone,
        "computer" => DeviceKind::Computer,
        "video-display" => DeviceKind::Display,
        _ => DeviceKind::Other,
    }
}

/// The Bluetooth SIG's appearance values: a category in the high ten bits,
/// a subcategory in the low six.
fn by_appearance(appearance: u16) -> DeviceKind {
    match (appearance >> 6, appearance & 0x3f) {
        (0x001, _) => DeviceKind::Phone,
        (0x002, _) => DeviceKind::Computer,
        (0x003, _) => DeviceKind::Watch,
        (0x005 | 0x028, _) => DeviceKind::Display,
        (0x008 | 0x009, _) => DeviceKind::Tag,
        // Human interface devices.
        (0x00f, 1) => DeviceKind::Keyboard,
        // A mouse, a drawing tablet, a touchpad.
        (0x00f, 2 | 5 | 9) => DeviceKind::Mouse,
        (0x00f, 3 | 4) => DeviceKind::Gamepad,
        // Thermometer, heart rate, blood pressure, glucose, running, cycling,
        // pulse oximeter, scales, outdoor sports.
        (0x00c | 0x00d | 0x00e | 0x010 | 0x011 | 0x012 | 0x031 | 0x032 | 0x051, _) => DeviceKind::Fitness,
        (0x021, _) => DeviceKind::Speaker,
        (0x025, _) => DeviceKind::Headset,
        _ => DeviceKind::Other,
    }
}

/// The maker: by the device ID (`Modalias`, as `bluetooth:v004Cp…` or
/// `usb:v05ACp…`), else by the first company in its manufacturer data that
/// is known.
pub fn maker(companies: &[u16], modalias: Option<&str>) -> Option<&'static str> {
    let by_id = modalias.and_then(|m| {
        let (source, rest) = m.split_once(":v")?;
        let vendor = u16::from_str_radix(rest.get(..4)?, 16).ok()?;
        match source {
            "bluetooth" => sig(vendor),
            "usb" => usb(vendor),
            _ => None,
        }
    });
    let mut sorted = companies.to_vec();
    sorted.sort_unstable();
    by_id.or_else(|| sorted.into_iter().find_map(sig))
}

/// Makers of devices people pair, by their Bluetooth SIG company ID.
fn sig(company: u16) -> Option<&'static str> {
    Some(match company {
        0x0006 => "Microsoft",
        0x004c => "Apple",
        0x0057 => "JBL",
        0x006b => "Polar",
        0x0075 => "Samsung",
        0x0087 => "Garmin",
        0x009e => "Bose",
        0x00e0 => "Google",
        0x012d => "Sony",
        0x0157 => "Amazfit",
        0x01da => "Logitech",
        0x027d => "Huawei",
        0x038f => "Xiaomi",
        0x0553 => "Nintendo",
        _ => return None,
    })
}

/// The same makers by their USB vendor ID.
fn usb(vendor: u16) -> Option<&'static str> {
    Some(match vendor {
        0x045e => "Microsoft",
        0x046d => "Logitech",
        0x04e8 => "Samsung",
        0x054c => "Sony",
        0x057e => "Nintendo",
        0x05ac => "Apple",
        0x12d1 => "Huawei",
        0x18d1 => "Google",
        0x2717 => "Xiaomi",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_from_icons_then_appearance() {
        assert_eq!(kind("audio-headset", None), DeviceKind::Headset);
        assert_eq!(kind("audio-headphones", None), DeviceKind::Headset);
        assert_eq!(kind("audio-card", None), DeviceKind::Speaker);
        assert_eq!(kind("input-keyboard", None), DeviceKind::Keyboard);
        assert_eq!(kind("input-gaming", None), DeviceKind::Gamepad);
        assert_eq!(kind("phone", None), DeviceKind::Phone);
        assert_eq!(kind("", None), DeviceKind::Other);
        assert_eq!(kind("input-keyboard", Some(0x03c2)), DeviceKind::Keyboard, "the icon wins");
        // The heart rate belt seen at the build server: AP_3595023254.
        assert_eq!(kind("", Some(0x0341)), DeviceKind::Fitness);
        assert_eq!(kind("", Some(0x00c0)), DeviceKind::Watch);
        assert_eq!(kind("", Some(0x03c1)), DeviceKind::Keyboard);
        assert_eq!(kind("", Some(0x03c9)), DeviceKind::Mouse, "a touchpad");
        assert_eq!(kind("", Some(0x03c4)), DeviceKind::Gamepad);
        assert_eq!(kind("", Some(0x0941)), DeviceKind::Headset, "earbuds");
        assert_eq!(kind("", Some(0x0841)), DeviceKind::Speaker);
        assert_eq!(kind("", Some(0x0c80)), DeviceKind::Fitness, "scales");
        assert_eq!(kind("", Some(0x0000)), DeviceKind::Other);
        assert_eq!(kind("", Some(0x0200)), DeviceKind::Tag);
    }

    #[test]
    fn apple_broadcasts_tell_their_kind() {
        // Heard at the build server: Nearby info, AirPlay, an unknown one.
        assert_eq!(apple(&[0x10, 0x05, 0x21, 0x98, 0xff, 0xb4, 0x7b]), DeviceKind::Phone);
        assert_eq!(apple(&[0x09, 0x08, 0x13, 0x06, 0xc0, 0xa8, 0x00, 0x5b]), DeviceKind::Display);
        assert_eq!(apple(&[0x16, 0x08, 0x00]), DeviceKind::Other);
        assert_eq!(apple(&[0x07, 0x19]), DeviceKind::Headset);
        assert_eq!(apple(&[0x12, 0x02]), DeviceKind::Tag);
        assert_eq!(apple(&[]), DeviceKind::Other);
    }

    #[test]
    fn makers_from_the_device_id_then_the_company() {
        assert_eq!(maker(&[], Some("usb:v05ACp0267d0100")), Some("Apple"));
        assert_eq!(maker(&[], Some("bluetooth:v004Cp0267d0100")), Some("Apple"));
        assert_eq!(maker(&[0x038f], Some("bluetooth:v046Dp0001")), Some("Xiaomi"), "an unknown ID falls back to the company");
        assert_eq!(maker(&[0x004c], None), Some("Apple"));
        assert_eq!(maker(&[0x3030], None), None, "not a company anyone pairs");
        assert_eq!(maker(&[0x038f, 0x004c], None), maker(&[0x004c, 0x038f], None), "whatever order the map gave");
        assert_eq!(maker(&[], Some("usb:")), None);
    }
}
