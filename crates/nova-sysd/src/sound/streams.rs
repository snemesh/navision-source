// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The other programs' playback streams in `pw-dump`'s graph, as a mixer
//! lists them (pavucontrol, GNOME's and KDE's mixers, wiremix,
//! pwvucontrol all take the same nodes): every `Stream/Output/Audio` node,
//! named by `application.name` with `application.icon-name` beside it, its
//! volume the `channelVolumes` of its `Props` on `wpctl`'s cubic scale.
//! NovaOS's own speech (`nova.speech`) and the echo canceller's nodes
//! (`nova-aec-…`) are not other programs' and are left out, as `nova-voxd`
//! leaves them out of lowering.

use super::ducked::Lowered;
use nova_system::PlayStream;
use serde_json::Value;

/// The node property that marks NovaOS's speech (`nova-voxd`'s `SPEECH_PROP`).
const SPEECH: &str = "nova.speech";

/// A stream's node as read, before it is known whether it is lowered.
struct Node<'a> {
    stream: PlayStream,
    volumes: Vec<f32>,
    props: &'a Value,
}

/// The streams among `pw-dump`'s objects, in its order; `lowered` says
/// which NovaOS's voice holds lowered now.
pub(super) fn parse_streams(objects: &[Value], lowered: &Lowered) -> Vec<PlayStream> {
    let nodes: Vec<Node> = objects.iter().filter_map(node).collect();
    let live = |serial: u64| nodes.iter().any(|n| n.stream.serial == serial);
    let mut streams = Vec::with_capacity(nodes.len());
    for n in &nodes {
        let prop = |key: &str| n.props.get(key).and_then(Value::as_str).map(str::to_owned);
        let ducked = lowered.lowers(n.stream.serial, &n.volumes, prop, live);
        streams.push(PlayStream { ducked, ..n.stream.clone() });
    }
    streams
}

fn node(object: &Value) -> Option<Node<'_>> {
    if object.get("type")?.as_str()? != "PipeWire:Interface:Node" {
        return None;
    }
    let info = object.get("info")?;
    let props = info.get("props")?;
    let text = |key: &str| props.get(key).and_then(Value::as_str).filter(|v| !v.is_empty());
    if text("media.class")? != "Stream/Output/Audio" || props.get(SPEECH).is_some() || text("node.name").is_some_and(|n| n.starts_with("nova-aec-")) {
        return None;
    }
    // `Props` is a list of objects; the volumes and the mute are in one of them.
    let params = info.pointer("/params/Props")?.as_array()?;
    let find = |key: &str| params.iter().find_map(|p| p.get(key));
    let volumes: Vec<f32> = find("channelVolumes")?.as_array()?.iter().filter_map(|v| v.as_f64().map(|v| v as f32)).collect();
    if volumes.is_empty() {
        return None;
    }
    // The stream's own master volume, under its channels' (1 nearly always).
    let master = find("volume").and_then(Value::as_f64).unwrap_or(1.0) as f32;
    let loudest = volumes.iter().copied().fold(0.0f32, f32::max) * master;
    let name = ["application.name", "media.role", "media.name", "node.name"].into_iter().find_map(text)?.to_owned();
    let icon = text("application.icon-name").or_else(|| text("application.icon_name")).unwrap_or_default().to_owned();
    let stream = PlayStream {
        id: u32::try_from(object.get("id")?.as_u64()?).ok()?,
        serial: props.get("object.serial").and_then(Value::as_u64).unwrap_or_default(),
        name,
        icon,
        volume: PlayStream::percent_of(loudest),
        muted: find("mute").and_then(Value::as_bool).unwrap_or(false),
        ducked: false,
    };
    Some(Node { stream, volumes, props })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(id: u32, serial: u64, props: &str, params: &str) -> String {
        format!(
            r#"{{"id":{id},"type":"PipeWire:Interface:Node","info":{{"props":{{"media.class":"Stream/Output/Audio","object.serial":{serial}{props}}},"params":{{"Props":{params}}}}}}}"#
        )
    }

    fn dump(objects: &[String]) -> Vec<Value> {
        serde_json::from_str(&format!("[{}]", objects.join(","))).unwrap()
    }

    #[test]
    fn the_other_programs_streams_with_their_volumes() {
        let objects = dump(&[
            r#"{"id":47,"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.nick":"HyperX"}}}"#.into(),
            // #1353: Chrome stuck at 0.008 of its loudness.
            stream(90, 900, r#","application.name":"Google Chrome","application.icon-name":"google-chrome","node.name":"Google Chrome""#,
                r#"[{"volume":1.0,"mute":false,"channelVolumes":[0.008,0.008],"channelMap":["FL","FR"]}]"#),
            // Props split over two objects, muted, one louder channel.
            stream(91, 901, r#","media.role":"Music""#, r#"[{"mute":true},{"channelVolumes":[0.5,1.0]}]"#),
            // NovaOS's speech and the echo canceller are not other programs'.
            stream(92, 902, r#","application.name":"pw-play","nova.speech":"1""#, r#"[{"channelVolumes":[1.0]}]"#),
            stream(93, 903, r#","node.name":"nova-aec-playback""#, r#"[{"channelVolumes":[1.0]}]"#),
            // A capture stream and a node gone.
            r#"{"id":94,"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Stream/Input/Audio","application.name":"Chrome input"},"params":{"Props":[{"channelVolumes":[1.0]}]}}}"#.into(),
            r#"{"id":95,"type":"PipeWire:Interface:Node","info":null}"#.into(),
            // No volumes yet: not shown until it has them.
            stream(96, 906, r#","application.name":"Telegram""#, "[]"),
        ]);
        let got = parse_streams(&objects, &Lowered::default());
        assert_eq!(got, [
            PlayStream { id: 90, serial: 900, name: "Google Chrome".into(), icon: "google-chrome".into(), volume: 20, muted: false, ducked: false },
            PlayStream { id: 91, serial: 901, name: "Music".into(), icon: String::new(), volume: 100, muted: true, ducked: false },
        ]);
        assert!(got[0].too_quiet(), "stuck low: «Вернуть 100%»");
        assert!(!got[1].too_quiet());
    }

    #[test]
    fn a_stream_the_voice_holds_lowered_is_marked_and_not_suspect() {
        let objects = dump(&[
            stream(90, 900, r#","application.name":"Google Chrome""#, r#"[{"channelVolumes":[0.04,0.04]}]"#),
            stream(91, 901, r#","application.name":"Firefox""#, r#"[{"channelVolumes":[0.04,0.04]}]"#),
        ]);
        let lowered = Lowered::parse(br#"{"900": {"original": [0.2, 0.2], "now": [0.04, 0.04], "app": "Output/Audio:application.name:Google Chrome"}}"#);
        let got = parse_streams(&objects, &lowered);
        assert!(got[0].ducked && !got[0].too_quiet(), "lowered now: it comes back by itself");
        assert!(!got[1].ducked && got[1].too_quiet(), "the same volume, not lowered by NovaOS");
    }
}
