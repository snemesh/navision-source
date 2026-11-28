// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Monitors as the user describes them: the headless backend's virtual
//! ones (`--outputs 1920x1080@2,1280x1024`) and the `outputs` section of
//! settings.json for real ones, keyed by the monitor (maker, model and
//! serial from its EDID, [`edid::Identity::key`]) or by its connector:
//!
//! ```json
//! "outputs": { "Samsung Odyssey G8 DEMO000001": { "mode": "3840x2160@240", "scale": 1.75, "vrr": true },
//!              "DP-1": { "scale": 1, "position": [3840, 0] } }
//! ```
//!
//! The monitor's own entry wins over its connector's. `position` is the
//! top left corner in logical pixels; monitors without one go left to
//! right after the placed ones (`nova_core::outputs::arrange`). Without
//! `scale`, the one its pixel density asks for ([`density`]); without
//! `mode`, the native size at its highest refresh ([`modes`]; what Settings
//! offer of a monitor's modes — [`offer`]); without
//! `vrr`, a fixed refresh; with it, variable refresh while a fullscreen
//! window shows, or `"always"` ([`vrr`]).
//!
//! Settings → Мониторы and `nova-ctl output-set` write these entries and
//! bring the monitor to them through the backend ([`control`]).

pub mod control;
pub mod density;
pub mod edid;
pub mod link;
pub mod modes;
pub mod offer;
pub mod page;
pub mod stand_in;
pub mod trial;
pub mod turn;
pub mod vrr;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What settings.json says about one monitor.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 2]>,
    /// `WxH`, `WxH@HZ` or `preferred` ([`modes::parse_mode`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Variable refresh (FreeSync, Adaptive-Sync) where the monitor has it
    /// ([`vrr::VrrPolicy`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vrr: Option<vrr::VrrSetting>,
    /// A virtual machine's monitor only: frames paced at this rate instead
    /// of its mode's. Its 60 Hz is a label (no scanout behind it, the host
    /// shows the frames at its own rate) and a frame there waits for the
    /// host's GPU anyway (`backend/udev/gpu_gate.rs`): 120 lets a host
    /// monitor of 120 Hz have them when its GPU keeps up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vm_hz: Option<u32>,
    /// Which way the picture is turned ([`turn::parse`]: `normal`, `90`,
    /// `180`, `270`, `flipped`, `flipped-90`…); without it, the panel's own
    /// orientation, as the kernel tells it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<String>,
}

/// The entry for a monitor: its own (by identity key), else its connector's.
pub fn settings_for<'a>(all: &'a BTreeMap<String, OutputSettings>, key: &str, connector: &str) -> Option<&'a OutputSettings> {
    all.get(key).filter(|_| !key.is_empty()).or_else(|| all.get(connector))
}

/// The key a change for this monitor is written under: its identity, or
/// its connector when the EDID names nothing. The first write copies what
/// the connector's entry said, so moving to the monitor's key loses nothing.
pub fn entry_for<'a>(all: &'a mut BTreeMap<String, OutputSettings>, key: &str, connector: &str) -> &'a mut OutputSettings {
    let name = if key.is_empty() { connector } else { key };
    if !all.contains_key(name) {
        let inherited = all.get(connector).cloned().unwrap_or_default();
        all.insert(name.to_string(), inherited);
    }
    all.get_mut(name).expect("inserted")
}

/// A virtual monitor of the headless backend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Virtual {
    /// Logical size: the screen as the user sees it.
    pub size: (i32, i32),
    pub scale: f64,
    /// Which way its panel is turned, as a real panel's `panel orientation`
    /// says (the checks of #1629): its pixels are [`Virtual::phys`].
    pub transform: smithay::utils::Transform,
}

impl Virtual {
    /// The panel's pixels: the logical size at its scale, turned back.
    pub fn phys(&self) -> (i32, i32) {
        let (w, h) = ((self.size.0 as f64 * self.scale).round() as i32, (self.size.1 as f64 * self.scale).round() as i32);
        turn::upright(self.transform, (w, h))
    }
}

/// `WxH`, `WxH@SCALE` or either with `/TURN` (a panel turned as
/// [`turn::parse`] names it: `1280x800@1/270` is a portrait 800 × 1280
/// panel shown as a landscape screen).
pub fn parse_virtual(spec: &str) -> Result<Virtual, String> {
    let bad = || format!("a virtual monitor is WxH, WxH@SCALE or either with /TURN (90, 180, 270…), not {spec:?}");
    let (spec, transform) = match spec.trim().split_once('/') {
        Some((spec, t)) => (spec, turn::parse(t).map_err(|_| bad())?),
        None => (spec.trim(), smithay::utils::Transform::Normal),
    };
    let (size, scale) = match spec.trim().split_once('@') {
        Some((size, scale)) => (size, scale.parse::<f64>().map_err(|_| bad())?),
        None => (spec.trim(), 1.0),
    };
    let (w, h) = size.split_once('x').ok_or_else(bad)?;
    let (w, h): (i32, i32) = (w.parse().map_err(|_| bad())?, h.parse().map_err(|_| bad())?);
    if w <= 0 || h <= 0 || !(0.25..=8.0).contains(&scale) {
        return Err(bad());
    }
    Ok(Virtual { size: (w, h), scale, transform })
}

/// A comma-separated list of virtual monitors.
pub fn parse_virtuals(list: &str) -> Result<Vec<Virtual>, String> {
    list.split(',').map(parse_virtual).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_monitors_are_sizes_with_an_optional_scale() {
        use smithay::utils::Transform;
        assert_eq!(parse_virtual("1920x1080@2"), Ok(Virtual { size: (1920, 1080), scale: 2.0, transform: Transform::Normal }));
        assert_eq!(parse_virtual("1280x1024"), Ok(Virtual { size: (1280, 1024), scale: 1.0, transform: Transform::Normal }));
        assert_eq!(parse_virtuals("1920x1080@2,1280x1024@1").unwrap().len(), 2);
        let turned = parse_virtual("1280x800@1/270").unwrap();
        assert_eq!((turned.size, turned.transform, turned.phys()), ((1280, 800), Transform::_270, (800, 1280)), "a Steam Deck's panel");
        assert_eq!(parse_virtual("640x400@2/180").unwrap().phys(), (1280, 800));
        for bad in ["", "1920", "0x10", "10x10@0", "axb", "10x10@x", "10x10/45"] {
            assert!(parse_virtual(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn settings_name_scale_position_and_mode() {
        let s: std::collections::BTreeMap<String, OutputSettings> =
            serde_json::from_str(r#"{"HDMI-A-1": {"scale": 2, "position": [0, 0], "mode": "3840x2160@60"}, "DP-1": {}}"#).unwrap();
        assert_eq!(s["HDMI-A-1"], OutputSettings { scale: Some(2.0), position: Some([0.0, 0.0]), mode: Some("3840x2160@60".into()), vrr: None, vm_hz: None, transform: None });
        let turned: OutputSettings = serde_json::from_str(r#"{"transform": "90"}"#).unwrap();
        assert_eq!(turned.transform.as_deref(), Some("90"));
        assert_eq!(s["DP-1"], OutputSettings::default());
    }

    #[test]
    fn a_monitor_own_entry_wins_and_the_first_write_inherits_the_connector() {
        let mut all: BTreeMap<String, OutputSettings> = serde_json::from_str(r#"{"HDMI-A-1": {"scale": 2}, "Dell U2720Q 1": {"scale": 1.5}}"#).unwrap();
        assert_eq!(settings_for(&all, "Dell U2720Q 1", "HDMI-A-1").unwrap().scale, Some(1.5));
        assert_eq!(settings_for(&all, "Samsung Odyssey G8 2", "HDMI-A-1").unwrap().scale, Some(2.0));
        assert_eq!(settings_for(&all, "", "HDMI-A-1").unwrap().scale, Some(2.0));
        assert!(settings_for(&all, "", "DP-1").is_none());
        entry_for(&mut all, "Samsung Odyssey G8 2", "HDMI-A-1").vrr = Some(vrr::VrrSetting::Switch(true));
        assert_eq!(all["Samsung Odyssey G8 2"], OutputSettings { scale: Some(2.0), vrr: Some(vrr::VrrSetting::Switch(true)), ..Default::default() });
        entry_for(&mut all, "", "DP-1").mode = Some("preferred".into());
        assert_eq!(all["DP-1"].mode.as_deref(), Some("preferred"));
    }
}
