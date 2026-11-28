// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Plain SDR colour state on the monitors when our session gets the GPU back.
//! Another program on this seat may leave its own there: gamescope (the game
//! mode) turns HDR on — BT.2020 colour space, HDR metadata, the «game»
//! content type — and may load gamma and colour matrices. NovaOS draws SDR
//! and sets none of these, so they would stay and wash its colours out or
//! oversaturate them. [`sdr_value`] says what each one goes back to;
//! [`reset`] reads the GPU's connectors and CRTCs and commits only what differs.

use smithay::{
    backend::drm::DrmDeviceFd,
    reexports::drm::control::{atomic::AtomicModeReq, property, AtomicCommitFlags, Device, RawResourceHandle, ResourceHandle},
};

/// The value of property `name` on plain SDR output, when NovaOS resets it;
/// `enums` are the names and values of an enum property.
fn sdr_value(name: &str, enums: &[(&str, u64)]) -> Option<u64> {
    let named = |want: &str| enums.iter().find(|(n, _)| *n == want).map(|(_, v)| *v);
    match name {
        // Blobs: none loaded.
        "GAMMA_LUT" | "DEGAMMA_LUT" | "CTM" | "HDR_OUTPUT_METADATA" => Some(0),
        "Colorspace" => named("Default"),
        "content type" => named("No Data"),
        _ => None,
    }
}

/// Puts back what differs from SDR on every connector and CRTC of the GPU;
/// the number of properties changed. One blocking commit with a modeset (the
/// monitor leaves HDR), made as our console comes back, before the first frame.
pub fn reset(fd: &DrmDeviceFd) -> Result<usize, String> {
    let (req, changed) = request(fd)?;
    if changed > 0 {
        fd.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, req).map_err(|e| format!("colour reset commit: {e}"))?;
    }
    Ok(changed)
}

/// The commit that puts SDR back, and how many properties it changes.
fn request(fd: &DrmDeviceFd) -> Result<(AtomicModeReq, usize), String> {
    let res = fd.resource_handles().map_err(|e| format!("drm resources: {e}"))?;
    let mut req = AtomicModeReq::new();
    let mut changed = 0;
    for handle in res.connectors() {
        changed += look(fd, *handle, &mut req);
    }
    for handle in res.crtcs() {
        changed += look(fd, *handle, &mut req);
    }
    Ok((req, changed))
}

/// Adds the properties of one object that are not at their SDR value.
fn look<H: ResourceHandle + Copy>(fd: &DrmDeviceFd, handle: H, req: &mut AtomicModeReq) -> usize {
    let Ok(props) = fd.get_properties(handle) else { return 0 };
    let (ids, values) = props.as_props_and_values();
    let mut changed = 0;
    for (id, value) in ids.iter().zip(values) {
        let Ok(info) = fd.get_property(*id) else { continue };
        let name = info.name().to_string_lossy();
        let enums: Vec<(String, u64)> = match info.value_type() {
            property::ValueType::Enum(e) => e.values().1.iter().map(|v| (v.name().to_string_lossy().into_owned(), v.value())).collect(),
            _ => Vec::new(),
        };
        let enums: Vec<(&str, u64)> = enums.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        if let Some(want) = sdr_value(&name, &enums).filter(|want| want != value) {
            let object: RawResourceHandle = handle.into();
            tracing::info!(object = u32::from(object), property = %name, from = *value, to = want, "colour state reset");
            req.add_raw_property(object, *id, want);
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::sdr_value;

    /// What a reset would change on this computer's GPU now (reads only, no
    /// DRM master needed): `cargo test -p nova-comp colour_state_here -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn colour_state_here() {
        use smithay::{backend::drm::DrmDeviceFd, utils::DeviceFd};
        let file = std::fs::OpenOptions::new().read(true).write(true).open("/dev/dri/card1").expect("card1");
        let fd = DrmDeviceFd::new(DeviceFd::from(std::os::fd::OwnedFd::from(file)));
        let (_, changed) = super::request(&fd).expect("read the GPU's properties");
        println!("{changed} properties would go back to SDR");
    }

    #[test]
    fn hdr_signalling_goes_back_to_sdr() {
        let colorspace = [("Default", 0), ("BT709_YCC", 2), ("BT2020_RGB", 9)];
        assert_eq!(sdr_value("Colorspace", &colorspace), Some(0), "gamescope's BT2020_RGB goes");
        assert_eq!(sdr_value("HDR_OUTPUT_METADATA", &[]), Some(0), "no HDR metadata blob");
        let content = [("No Data", 0), ("Graphics", 1), ("Photo", 2), ("Cinema", 3), ("Game", 4)];
        assert_eq!(sdr_value("content type", &content), Some(0), "the monitor leaves its game picture mode");
    }

    #[test]
    fn colour_tables_are_unloaded_and_the_rest_left_alone() {
        for name in ["GAMMA_LUT", "DEGAMMA_LUT", "CTM"] {
            assert_eq!(sdr_value(name, &[]), Some(0));
        }
        assert_eq!(sdr_value("max bpc", &[]), None, "not colour state of another program");
        assert_eq!(sdr_value("VRR_ENABLED", &[]), None, "NovaOS's own (Settings → Мониторы)");
        assert_eq!(sdr_value("Colorspace", &[("BT2020_RGB", 9)]), None, "no «Default» to go back to: left as it is");
    }
}
