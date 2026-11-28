// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The connectors of a device with a monitor on them and who each one is,
//! probed afresh in a worker (reading an EDID takes a while); the scan of
//! the monitors follows with what it found ([`super::heads::scan`]), and
//! the name each monitor is known by.
//!
//! The connectors are probed for real (`force_probe`): without it the
//! kernel answers with what it read last, so a monitor plugged into the
//! cable of another got the other's modes, and stayed dark in a mode it
//! does not have.

use crate::outputs::edid::{self, Identity};
use smithay::{
    backend::drm::DrmDeviceFd,
    reexports::drm::control::{connector, Device as _, Mode},
    utils::Transform,
};

/// A connector with a monitor on it, as a probe found it.
pub(super) struct Probed {
    pub info: connector::Info,
    pub identity: Identity,
    /// Its modes worth running ([`super::usable`]).
    pub modes: Vec<Mode>,
    /// Its `panel orientation` ([`super::orientation`]).
    pub panel: Option<Transform>,
}

/// Every connector with a monitor that offers a mode, probed afresh and
/// with its EDID read. Blocks for as long as the monitors take to answer.
pub(super) fn probe(fd: &DrmDeviceFd) -> anyhow::Result<Vec<Probed>> {
    let res = fd.resource_handles()?;
    let mut list = Vec::new();
    for &handle in res.connectors() {
        // One connector that cannot be read (an MST port gone with its dock)
        // is not every monitor's failure: the others are lit.
        let info = match fd.get_connector(handle, true) {
            Ok(info) => info,
            Err(err) => {
                tracing::warn!(%err, ?handle, "cannot read a connector: probing the others");
                continue;
            }
        };
        // A writeback connector (a test monitor's, [`super::test_monitor`])
        // is a way to read the screen back, not a monitor.
        // Nor is a VR headset's panel (the kernel's `non-desktop`): lit as
        // one, the desktop spread onto a screen nobody can look at.
        let monitor = info.interface() != connector::Interface::Writeback && !non_desktop(fd, handle);
        if monitor && info.state() == connector::State::Connected && !info.modes().is_empty() {
            let identity = read_edid(fd, handle).and_then(|e| edid::parse(&e)).unwrap_or_default();
            let modes = super::usable::usable(info.modes());
            let panel = super::orientation::read(fd, handle);
            list.push(Probed { info, identity, modes, panel });
        }
    }
    Ok(list)
}

fn non_desktop(fd: &DrmDeviceFd, handle: connector::Handle) -> bool {
    let Ok(props) = fd.get_properties(handle) else { return false };
    let (ids, values) = props.as_props_and_values();
    ids.iter().zip(values).any(|(id, value)| *value == 1 && fd.get_property(*id).is_ok_and(|info| info.name().to_bytes() == b"non-desktop"))
}

fn read_edid(fd: &DrmDeviceFd, handle: connector::Handle) -> Option<Vec<u8>> {
    let props = fd.get_properties(handle).ok()?;
    let (ids, values) = props.as_props_and_values();
    ids.iter().zip(values).find_map(|(id, value)| {
        let info = fd.get_property(*id).ok()?;
        (info.name().to_bytes() == b"EDID" && *value != 0).then(|| fd.get_property_blob(*value).ok()).flatten()
    })
}

/// `HDMI-A-1`, `DP-2`, `eDP-1`: the name settings.json knows a connector by.
/// The kernel numbers connectors of a kind across every device (two cards'
/// HDMI ports are `HDMI-A-1` and `HDMI-A-2`), as KWin, wlroots and niri
/// name them too; should two devices still meet on one name, the later
/// is told apart by its card (`HDMI-A-1@card2`).
pub(super) fn name_of(info: &connector::Info, card: &str, taken: &[String]) -> String {
    unique(format!("{}-{}", info.interface().as_str(), info.interface_id()), card, taken)
}

fn unique(name: String, card: &str, taken: &[String]) -> String {
    match taken.contains(&name) {
        true => format!("{name}@{card}"),
        false => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_two_devices_share_is_told_apart_by_the_card() {
        let taken = vec!["HDMI-A-1".to_string(), "eDP-1".to_string()];
        assert_eq!(unique("HDMI-A-2".into(), "card2", &taken), "HDMI-A-2");
        assert_eq!(unique("HDMI-A-1".into(), "card2", &taken), "HDMI-A-1@card2");
        assert_eq!(unique("HDMI-A-1".into(), "card2", &[]), "HDMI-A-1", "alone: as the kernel names it");
    }
}
