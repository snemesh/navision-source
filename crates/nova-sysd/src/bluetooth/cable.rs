// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Apple keyboards, mice and trackpads plugged in by USB, by their product
//! names from sysfs: on the cable such a device does not show to a search.

use std::path::Path;

const USB: &str = "/sys/bus/usb/devices";
const APPLE: &str = "05ac";

/// The Apple input devices on a cable now.
pub fn apple_inputs() -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(USB) else { return Vec::new() };
    let read = |dev: &Path, file: &str| std::fs::read_to_string(dev.join(file)).map(|s| s.trim().to_owned()).unwrap_or_default();
    let found = dir.flatten().map(|e| e.path()).map(|dev| (read(&dev, "idVendor"), read(&dev, "product")));
    inputs(found)
}

/// Of `(vendor, product)` pairs, the products of Apple's input devices, once each.
fn inputs(devices: impl IntoIterator<Item = (String, String)>) -> Vec<String> {
    let mut names: Vec<String> = devices
        .into_iter()
        .filter(|(vendor, product)| vendor == APPLE && ["Keyboard", "Mouse", "Trackpad"].iter().any(|k| product.contains(k)))
        .map(|(_, product)| product)
        .collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_input_devices_only() {
        let seen = [
            ("05ac", "Magic Keyboard with Touch ID"),
            ("05ac", "iPhone"),
            ("046d", "USB Keyboard"),
            ("05ac", "Magic Trackpad"),
            ("05ac", "Magic Keyboard with Touch ID"),
            ("", ""),
        ];
        let names = inputs(seen.iter().map(|(v, p)| (v.to_string(), p.to_string())));
        assert_eq!(names, ["Magic Keyboard with Touch ID", "Magic Trackpad"]);
    }
}
