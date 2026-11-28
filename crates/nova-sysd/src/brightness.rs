// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Brightness of external monitors over DDC/CI with `ddcutil` (VCP feature
//! 0x10). A monitor tells nobody when its own buttons change it, so it is read
//! when the service starts and after each change; the slider moves every
//! monitor that answers. A laptop's backlight would be another [`Source`].

use crate::{
    program,
    source::{Poke, Source, Update},
};
use nova_system::{Brightness, Change, Domain, Part};

const LUMINANCE: &str = "10";

/// One monitor that answers DDC.
#[derive(Debug, Clone, PartialEq)]
struct Display {
    bus: String,
    name: String,
}

/// `ddcutil detect` probes every I²C bus, with retries for monitors slow to
/// answer: seconds per monitor, more than a plain DDC read is given.
const DETECT: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Default)]
pub struct Ddc {
    /// Found on the first read.
    displays: Option<Vec<Display>>,
    /// The highest value each monitor takes, as it said.
    max: Vec<u32>,
}

impl Ddc {
    pub fn new() -> Self {
        Self::default()
    }

    fn displays(&mut self) -> &[Display] {
        if self.displays.is_none() {
            let found = match program::run_within("ddcutil", &["detect", "--brief"], DETECT) {
                Ok(text) => parse_detect(&text),
                Err(err) => {
                    tracing::warn!(%err, "no monitors with DDC brightness: ddcutil detect failed");
                    Vec::new()
                }
            };
            self.max = vec![100; found.len()];
            self.displays = Some(found);
        }
        self.displays.as_deref().unwrap_or_default()
    }
}

/// Monitors in `ddcutil detect --brief`; invalid ones (no DDC) are skipped.
fn parse_detect(text: &str) -> Vec<Display> {
    let mut found = Vec::new();
    let mut current: Option<Display> = None;
    let mut valid = false;
    for line in text.lines() {
        if !line.starts_with(' ') && !line.trim().is_empty() {
            if let Some(d) = current.take().filter(|_| valid) {
                found.push(d);
            }
            valid = line.starts_with("Display ");
            current = valid.then(|| Display { bus: String::new(), name: "Монитор".into() });
            continue;
        }
        let Some(d) = current.as_mut() else { continue };
        let line = line.trim();
        if let Some(bus) = line.strip_prefix("I2C bus:").map(str::trim).and_then(|p| p.strip_prefix("/dev/i2c-")) {
            d.bus = bus.to_owned();
        } else if let Some(monitor) = line.strip_prefix("Monitor:") {
            // `SAM:Odyssey G8:DEMO000001`: maker, model, serial.
            if let Some(model) = monitor.trim().split(':').nth(1).filter(|m| !m.is_empty()) {
                d.name = model.to_owned();
            }
        }
    }
    if let Some(d) = current.filter(|_| valid) {
        found.push(d);
    }
    found.retain(|d| !d.bus.is_empty());
    found
}

/// `VCP 10 C 25 100`: current and highest value.
fn parse_vcp(text: &str) -> Option<(u32, u32)> {
    let mut words = text.split_whitespace();
    if words.next()? != "VCP" || words.next()? != LUMINANCE || words.next()? != "C" {
        return None;
    }
    let current = words.next()?.parse().ok()?;
    let max = words.next()?.parse().ok()?;
    Some((current, max)).filter(|(_, max)| *max > 0)
}

fn percent(current: u32, max: u32) -> u8 {
    (current * 100).div_ceil(max.max(1)).min(100) as u8
}

impl Source for Ddc {
    fn domain(&self) -> Domain {
        Domain::Brightness
    }

    fn read(&mut self) -> Update {
        let displays = self.displays().to_vec();
        let mut first = None;
        for (i, d) in displays.iter().enumerate() {
            if let Some((current, max)) = program::run("ddcutil", &["--bus", &d.bus, "getvcp", LUMINANCE, "--brief"]).ok().as_deref().and_then(parse_vcp) {
                self.max[i] = max;
                first.get_or_insert(percent(current, max));
            }
        }
        match first {
            Some(percent) => Update::Brightness(Part::Ready(Brightness { percent, displays: displays.into_iter().map(|d| d.name).collect() })),
            None => Update::Brightness(Part::Missing),
        }
    }

    fn watch(&mut self, _poke: Poke) {}

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        let Change::Brightness(percent) = change else { return Err(format!("{change:?} is not brightness's")) };
        let displays = self.displays().to_vec();
        if displays.is_empty() {
            return Err("ни один монитор не отвечает по DDC/CI".into());
        }
        let mut errors = Vec::new();
        for (d, max) in displays.iter().zip(self.max.clone()) {
            let value = (u32::from(percent) * max).div_ceil(100).to_string();
            if let Err(err) = program::run("ddcutil", &["--bus", &d.bus, "setvcp", LUMINANCE, &value, "--noverify"]) {
                errors.push(err);
            }
        }
        if errors.len() == displays.len() {
            return Err(errors.join("; "));
        }
        // Reading back right after a change gives the old value on many monitors.
        Ok(Some(Update::Brightness(Part::Ready(Brightness { percent, displays: displays.into_iter().map(|d| d.name).collect() }))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitors_that_answer_ddc() {
        let text = "Display 1\n   I2C bus:          /dev/i2c-4\n   DRM connector:    card1-HDMI-A-1\n   Monitor:          SAM:Odyssey G8:DEMO000001\n\nInvalid display\n   I2C bus:          /dev/i2c-6\n   Monitor:          DEL:U2720Q:XYZ\n\nDisplay 2\n   I2C bus:          /dev/i2c-7\n   Monitor:          ::\n";
        assert_eq!(
            parse_detect(text),
            vec![Display { bus: "4".into(), name: "Odyssey G8".into() }, Display { bus: "7".into(), name: "Монитор".into() }]
        );
        assert!(parse_detect("No displays found.\n").is_empty());
    }

    #[test]
    fn luminance_in_percent() {
        assert_eq!(parse_vcp("VCP 10 C 25 100\n"), Some((25, 100)));
        assert_eq!(parse_vcp("VCP 10 ERR\n"), None);
        assert_eq!(parse_vcp("VCP 10 C 5 0\n"), None, "a monitor without a range");
        assert_eq!(percent(25, 100), 25);
        assert_eq!(percent(40, 50), 80);
        assert_eq!(percent(1, 255), 1, "never rounds a dim monitor down to 0");
    }
}
