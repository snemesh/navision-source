// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The panel's own orientation (#1629): the connector's `panel
//! orientation` property, which the kernel sets for panels mounted turned
//! in their case (tablets, handheld consoles such as the Steam Deck's
//! portrait 800 × 1280, some convertibles), from its quirk table or the
//! firmware. Read when the connector is probed; [`crate::outputs::turn`]
//! makes it a turn of the picture, and a monitor's `transform` in
//! settings.json wins over it. As niri, KWin and Mutter read it.

use smithay::{
    backend::drm::DrmDeviceFd,
    reexports::drm::control::{connector, property, Device as _},
    utils::Transform,
};

/// The turn `panel orientation` asks for; none where the connector has no
/// such property (most monitors) or it says "Unknown".
pub(super) fn read(fd: &DrmDeviceFd, handle: connector::Handle) -> Option<Transform> {
    let props = fd.get_properties(handle).ok()?;
    let (ids, values) = props.as_props_and_values();
    ids.iter().zip(values).find_map(|(id, value)| {
        let info = fd.get_property(*id).ok()?;
        if info.name().to_bytes() != b"panel orientation" {
            return None;
        }
        let name = match info.value_type().convert_value(*value) {
            property::Value::Enum(Some(v)) => v.name().to_string_lossy().into_owned(),
            _ => return None,
        };
        let turn = crate::outputs::turn::of_panel(&name);
        tracing::info!(?handle, orientation = %name, ?turn, "the panel tells its orientation");
        turn
    })
}

// No tests here: reading the property needs a DRM device with a turned
// panel, and vkms has none. The names it gives are tested in
// `outputs::turn` (`of_panel`), the turn of a panel in `scripts/check-outputs`
// (`turned`, a virtual panel turned as this one would be).
