// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The inputs (microphones) from the same `pw-dump` as the outputs: the
//! `Audio/Source` nodes of devices. Virtual sources are left out — NovaOS's
//! own echo-cancelled `nova-aec-source` (the Помощник records through it and
//! it follows the default source by itself), loopbacks a program made, the
//! monitors of outputs — as is `Audio/Source/Internal`, the Bluetooth
//! headset's raw source behind WirePlumber's `bluez_input` loopback, which is
//! the one to choose (choosing it switches the headset to its headset profile).

use nova_system::{AudioInput, InputKind};
use serde_json::Value;

/// The source programs record from when they pick none.
pub(super) const SOURCE: &str = "@DEFAULT_AUDIO_SOURCE@";

/// A Bluetooth node: by its API, its bus, or — for WirePlumber's loopbacks
/// (`bluez_input.…`, `bluez_output.…`), which carry neither — by its name.
/// `props` is a node's `info.props`.
pub(super) fn bluetooth(props: &Value) -> bool {
    let prop = |key: &str| props.get(key).and_then(Value::as_str);
    prop("device.api") == Some("bluez5") || prop("device.bus") == Some("bluetooth") || prop("node.name").is_some_and(|n| n.starts_with("bluez_"))
}

/// The inputs in `pw-dump`'s objects, in its order; none is current yet.
pub(super) fn parse_inputs(objects: &[Value]) -> Vec<AudioInput> {
    objects
        .iter()
        .filter_map(|o| {
            let props = o.pointer("/info/props")?;
            let prop = |key: &str| props.get(key).and_then(Value::as_str).filter(|v| !v.is_empty());
            if prop("media.class") != Some("Audio/Source") {
                return None;
            }
            let node = prop("node.name").unwrap_or_default();
            // PipeWire writes flags as booleans, a config may as strings.
            let flag = |key: &str| props.get(key).is_some_and(|v| v.as_bool() == Some(true) || v.as_str() == Some("true"));
            if flag("node.virtual") || flag("stream.monitor") || node.starts_with("nova-") || node.ends_with(".monitor") {
                return None;
            }
            let id = u32::try_from(o.get("id")?.as_u64()?).ok()?;
            let name = prop("node.nick").or_else(|| prop("node.description")).or_else(|| prop("node.name"))?.to_owned();
            let kind = match (prop("device.api"), prop("device.bus")) {
                _ if bluetooth(props) => InputKind::Bluetooth,
                (_, Some("usb")) => InputKind::Usb,
                (Some("alsa"), _) => InputKind::Builtin,
                _ => InputKind::Other,
            };
            Some(AudioInput { id, name, kind, current: false })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::objects;
    use super::*;

    /// What `pw-dump` showed on build-node with AirPods Pro connected
    /// (2026-11-13), trimmed to the props that matter, plus a monitor.
    const DUMP: &str = r#"[
        {"id": 71, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.name": "alsa_input.pci-0000_0c_00.6.analog-stereo",
            "node.nick": "ALC1220 Analog", "node.description": "Ryzen HD Audio Controller Analog Stereo", "device.api": "alsa", "device.bus": "pci", "priority.session": 2009}}},
        {"id": 79, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "alsa_output.usb-HP__Inc_HyperX_QuadCast_4111-00.analog-stereo",
            "node.nick": "HyperX QuadCast", "device.api": "alsa", "device.bus": "usb"}}},
        {"id": 57, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.name": "alsa_input.usb-HP__Inc_HyperX_QuadCast_4111-00.analog-stereo",
            "node.nick": "HyperX QuadCast", "node.description": "HyperX QuadCast Analog Stereo", "device.api": "alsa", "device.bus": "usb", "priority.session": 2109}}},
        {"id": 76, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.name": "bluez_input.02:FA:CE:00:00:01",
            "node.description": "AirPods Pro - Find My", "node.virtual": false, "priority.session": 2010}}},
        {"id": 88, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source/Internal", "node.name": "bluez_input.02_FA_CE_00_00_01.0",
            "node.description": "AirPods Pro - Find My", "device.api": "bluez5"}}},
        {"id": 35, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.name": "nova-aec-source-1529847-4",
            "node.description": "Помощник: микрофон без эха", "node.virtual": true}}},
        {"id": 36, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.name": "alsa_output.pci-0000_0c_00.6.analog-stereo.monitor",
            "node.description": "Monitor of ALC1220", "stream.monitor": "true"}}},
        {"id": 90, "type": "PipeWire:Interface:Node", "info": null}
    ]"#;

    #[test]
    fn inputs_are_the_sources_of_devices() {
        let got: Vec<_> = parse_inputs(&objects(DUMP)).into_iter().map(|i| (i.id, i.name, i.kind, i.current)).collect();
        assert_eq!(got, [
            (71, "ALC1220 Analog".to_string(), InputKind::Builtin, false),
            (57, "HyperX QuadCast".to_string(), InputKind::Usb, false),
            (76, "AirPods Pro - Find My".to_string(), InputKind::Bluetooth, false),
        ], "no echo canceller, no headset's raw source, no monitor, no sink");
        assert!(parse_inputs(&objects("[]")).is_empty());
    }

    #[test]
    fn bluetooth_goes_by_api_bus_or_name() {
        let of = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        assert!(bluetooth(&of(r#"{"device.api": "bluez5"}"#)));
        assert!(bluetooth(&of(r#"{"device.bus": "bluetooth"}"#)));
        assert!(bluetooth(&of(r#"{"node.name": "bluez_output.02:FA:CE:00:00:01"}"#)), "WirePlumber's loopback has no API");
        assert!(!bluetooth(&of(r#"{"device.api": "alsa", "node.name": "alsa_input.usb"}"#)));
    }
}
