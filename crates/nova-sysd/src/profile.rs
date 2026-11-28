// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The power profile through power-profiles-daemon (`powerprofilesctl`'s
//! service): power saver, balanced or performance, told on every change by
//! its signals. Without the daemon the part is missing.

use crate::{
    dbus,
    source::{Poke, Source, Update},
};
use nova_system::{Change, Domain, Part, PowerProfile};
use zbus::{blocking::Connection, zvariant::OwnedValue};

/// The daemon's names: the current one, then the older one.
const NAMES: [(&str, &str); 2] = [
    ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];

pub struct PowerProfiles {
    bus: Option<Connection>,
}

impl PowerProfiles {
    pub fn new(bus: Option<Connection>) -> Self {
        Self { bus }
    }

    /// The daemon on the bus: its name (also its interface) and path.
    fn daemon(&self) -> Option<(&Connection, &'static str, &'static str)> {
        let bus = self.bus.as_ref()?;
        NAMES.iter().find(|(name, _)| dbus::has_owner(bus, name)).map(|(name, path)| (bus, *name, *path))
    }
}

fn parse(name: &str) -> Option<PowerProfile> {
    match name {
        "power-saver" => Some(PowerProfile::Saver),
        "balanced" => Some(PowerProfile::Balanced),
        "performance" => Some(PowerProfile::Performance),
        _ => None,
    }
}

fn name(profile: PowerProfile) -> &'static str {
    match profile {
        PowerProfile::Saver => "power-saver",
        PowerProfile::Balanced => "balanced",
        PowerProfile::Performance => "performance",
    }
}

impl Source for PowerProfiles {
    fn domain(&self) -> Domain {
        Domain::Profile
    }

    fn read(&mut self) -> Update {
        let active = self.daemon().and_then(|(bus, iface, path)| {
            let value: OwnedValue = dbus::call(bus, iface, path, "org.freedesktop.DBus.Properties", "Get", &(iface, "ActiveProfile")).ok()?;
            parse(&String::try_from(value).ok()?)
        });
        Update::Profile(active.map_or(Part::Missing, Part::Ready))
    }

    fn watch(&mut self, poke: Poke) {
        if let Some(bus) = &self.bus {
            for (name, path) in NAMES {
                dbus::watch(bus, name, path, &poke);
            }
        }
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        let Change::Profile(p) = change else { return Err(format!("{change:?} is not the power profile's")) };
        let (bus, iface, path) = self.daemon().ok_or("power-profiles-daemon не запущен")?;
        dbus::set_prop(bus, iface, path, iface, "ActiveProfile", name(p)).map(|()| None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names_round_trip() {
        for p in PowerProfile::ALL {
            assert_eq!(parse(name(p)), Some(p));
        }
        assert_eq!(parse("quiet"), None);
    }
}
