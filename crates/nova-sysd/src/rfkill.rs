// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! rfkill, the kernel's radio switches: whether Wi‑Fi and Bluetooth may
//! transmit. The state is read from sysfs; `/dev/rfkill` tells every change
//! (a blocking read, no polling) and takes a switch for all radios of a kind.
//! The active session's user may write it (logind gives it the device).

use crate::source::Poke;
use std::{fs, io::{Read, Write}, path::Path};

const DEVICE: &str = "/dev/rfkill";
const SYSFS: &str = "/sys/class/rfkill";
/// `RFKILL_OP_CHANGE_ALL`.
const CHANGE_ALL: u8 = 3;
/// `struct rfkill_event`: idx u32, type, op, soft, hard. Newer kernels add
/// fields after these and hand out only as much as is read.
const EVENT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Radio {
    Wlan,
    Bluetooth,
}

impl Radio {
    /// `RFKILL_TYPE_*`.
    fn code(self) -> u8 {
        match self {
            Radio::Wlan => 1,
            Radio::Bluetooth => 2,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Radio::Wlan => "wlan",
            Radio::Bluetooth => "bluetooth",
        }
    }
}

/// The switches of one kind of radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Switch {
    /// Switched off by software (this, or `rfkill block`).
    pub soft: bool,
    /// Switched off by a hardware switch: software cannot switch it on.
    pub hard: bool,
}

impl Switch {
    pub fn on(self) -> bool {
        !self.soft && !self.hard
    }
}

/// The switches of `radio`: on if any of its radios is; `None` without one.
pub fn state(radio: Radio) -> Option<Switch> {
    state_in(Path::new(SYSFS), radio)
}

fn state_in(sysfs: &Path, radio: Radio) -> Option<Switch> {
    let read = |dir: &Path, file: &str| fs::read_to_string(dir.join(file)).map(|s| s.trim().to_owned()).unwrap_or_default();
    let mut found: Option<Switch> = None;
    for entry in fs::read_dir(sysfs).ok()?.flatten() {
        let dir = entry.path();
        if read(&dir, "type") != radio.name() {
            continue;
        }
        let this = Switch { soft: read(&dir, "soft") == "1", hard: read(&dir, "hard") == "1" };
        found = Some(match found {
            // One radio on is enough; otherwise a hard switch shows.
            Some(f) if f.on() => f,
            Some(_) if this.on() => this,
            Some(f) => Switch { soft: f.soft && this.soft, hard: f.hard || this.hard },
            None => this,
        });
    }
    found
}

/// Switches every radio of `radio` on or off.
pub fn set(radio: Radio, on: bool) -> Result<(), String> {
    let mut event = [0u8; EVENT];
    event[4] = radio.code();
    event[5] = CHANGE_ALL;
    event[6] = u8::from(!on);
    let mut device = fs::OpenOptions::new().write(true).open(DEVICE).map_err(|e| format!("{DEVICE}: {e}"))?;
    device.write_all(&event).map_err(|e| format!("{DEVICE}: {e}"))
}

/// Pokes on every switch change, from a thread of its own, until the source is gone.
pub fn watch(poke: Poke) {
    let Ok(mut device) = fs::File::open(DEVICE) else {
        tracing::debug!("no {DEVICE}: radio switches are read once");
        return;
    };
    let spawned = std::thread::Builder::new().name("rfkill".into()).spawn(move || {
        let mut event = [0u8; EVENT];
        // Opening it reports every radio once; then each change.
        while device.read_exact(&mut event).is_ok() {
            if !poke.poke() {
                break;
            }
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot watch the radio switches");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn radio(root: &Path, name: &str, kind: &str, soft: u8, hard: u8) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("type"), format!("{kind}\n")).unwrap();
        fs::write(dir.join("soft"), format!("{soft}\n")).unwrap();
        fs::write(dir.join("hard"), format!("{hard}\n")).unwrap();
    }

    #[test]
    fn switches_come_from_sysfs() {
        let root = std::env::temp_dir().join(format!("nova-rfkill-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        radio(&root, "rfkill0", "bluetooth", 1, 0);
        radio(&root, "rfkill1", "wlan", 0, 0);
        assert_eq!(state_in(&root, Radio::Wlan), Some(Switch { soft: false, hard: false }));
        assert_eq!(state_in(&root, Radio::Bluetooth), Some(Switch { soft: true, hard: false }));
        assert!(!state_in(&root, Radio::Bluetooth).unwrap().on());
        // A second Bluetooth radio that is on makes Bluetooth on.
        radio(&root, "rfkill2", "bluetooth", 0, 0);
        assert!(state_in(&root, Radio::Bluetooth).unwrap().on());
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(state_in(&root, Radio::Wlan), None, "no sysfs, no switch");
    }
}
