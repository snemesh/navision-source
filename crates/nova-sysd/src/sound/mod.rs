// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sound through PipeWire: volume and mute of the default output with
//! `wpctl` (WirePlumber's tool, the scale its own and GNOME's), the outputs
//! from `pw-dump`, changes told by `pw-dump --monitor`, which prints
//! whenever the graph changes ([`Graph`] keeps the news that is not sound's
//! out) and is started again when PipeWire restarts. The other programs'
//! streams come from the same dump ([`streams`]), marked where NovaOS's
//! voice lowers them ([`ducked`]: its file, watched by inotify while the
//! service runs, since it is written after the volumes move). The inputs
//! come from the same dump too ([`inputs`]), the current one from
//! `wpctl inspect` of the default source.

mod ducked;
mod inputs;
mod streams;

use crate::{
    program::{self, Backoff, Monitor},
    source::{Poke, Source, Update},
};
use ducked::Lowered;
use nova_system::{sound::KEY_MAX, AudioOutput, Change, Domain, OutputKind, Part, Sound};
use nova_watch::{Target, Watch, Watcher};
use serde_json::Value;
use std::{collections::HashSet, io::BufReader, path::PathBuf};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
/// Volumes above 100 % are allowed up to this, as GNOME's «over-amplification».
const MAX_VOLUME: &str = "1.5";

pub struct PipeWire {
    /// `pw-dump --monitor`, while the service runs.
    monitor: Option<Monitor>,
    /// `nova-voxd`'s file of what its voice lowers ([`ducked::path`]).
    lowered: Option<PathBuf>,
    /// Watches that file, while the service runs.
    watcher: Option<Watcher>,
}

impl PipeWire {
    pub fn new() -> Self {
        Self { monitor: None, lowered: ducked::path(), watcher: None }
    }
}

const CLIENT: &str = "PipeWire:Interface:Client";

/// What sound makes of `pw-dump --monitor`'s updates: any object but a
/// client is news. Reading the state starts clients of PipeWire (`wpctl`,
/// `pw-dump`), whose coming and going the monitor tells too: taking that for
/// news would read again forever.
#[derive(Default)]
struct Graph {
    /// The clients alive: a removal names only the id.
    clients: HashSet<u64>,
}

impl Graph {
    /// Whether one update (an array of objects, `info: null` for one
    /// removed) touches anything but clients; remembers the clients.
    fn news(&mut self, update: &[Value]) -> bool {
        let mut news = false;
        for object in update {
            let Some(id) = object.get("id").and_then(Value::as_u64) else { continue };
            let gone = object.get("info").is_none_or(Value::is_null);
            let client = object.get("type").and_then(Value::as_str) == Some(CLIENT) || self.clients.contains(&id);
            if gone {
                self.clients.remove(&id);
            } else if client {
                self.clients.insert(id);
            }
            news |= !client;
        }
        news
    }
}

/// `Volume: 0.40` or `Volume: 0.40 [MUTED]`.
fn parse_volume(text: &str) -> Option<(u8, bool)> {
    let rest = text.trim().strip_prefix("Volume:")?.trim();
    let number = rest.split_whitespace().next()?.parse::<f32>().ok()?;
    Some(((number * 100.0).round().clamp(0.0, 255.0) as u8, rest.contains("[MUTED]")))
}

/// The output's short name from `wpctl inspect`: its nick, else its description.
fn parse_name(text: &str) -> Option<String> {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let line = line.trim_start().trim_start_matches('*').trim_start();
            let rest = line.strip_prefix(key)?.trim_start().strip_prefix('=')?.trim();
            Some(rest.trim_matches('"').to_owned()).filter(|v| !v.is_empty())
        })
    };
    value("node.nick").or_else(|| value("node.description"))
}

/// The object id from the first line of `wpctl inspect`: `id 47, type …`.
fn parse_id(text: &str) -> Option<u32> {
    text.trim_start().strip_prefix("id ")?.split(',').next()?.trim().parse().ok()
}

/// `pw-dump`'s objects; none when it printed no list.
fn objects(dump: &str) -> Vec<Value> {
    match serde_json::from_str::<Value>(dump) {
        Ok(Value::Array(objects)) => objects,
        _ => Vec::new(),
    }
}

/// The sinks in `pw-dump`'s objects, in its order; none is current yet.
fn parse_outputs(objects: &[Value]) -> Vec<AudioOutput> {
    objects
        .iter()
        .filter_map(|o| {
            let props = o.pointer("/info/props")?;
            let prop = |key: &str| props.get(key).and_then(Value::as_str).filter(|v| !v.is_empty());
            if prop("media.class") != Some("Audio/Sink") {
                return None;
            }
            let id = u32::try_from(o.get("id")?.as_u64()?).ok()?;
            let name = prop("node.nick").or_else(|| prop("node.description")).or_else(|| prop("node.name"))?.to_owned();
            let hdmi = [prop("node.name"), prop("device.profile.name"), prop("device.profile.description")].into_iter().flatten().any(|v| v.to_lowercase().contains("hdmi"));
            let kind = match (prop("device.api"), prop("device.bus")) {
                _ if inputs::bluetooth(props) => OutputKind::Bluetooth,
                _ if hdmi => OutputKind::Hdmi,
                (_, Some("usb")) => OutputKind::Usb,
                (Some("alsa"), _) => OutputKind::Analog,
                _ => OutputKind::Other,
            };
            Some(AudioOutput { id, name, kind, current: false })
        })
        .collect()
}

impl Source for PipeWire {
    fn domain(&self) -> Domain {
        Domain::Sound
    }

    fn read(&mut self) -> Update {
        // No wpctl, no PipeWire or no output: nothing to turn up.
        let Some((volume, muted)) = program::run("wpctl", &["get-volume", SINK]).ok().as_deref().and_then(parse_volume) else {
            return Update::Sound(Part::Missing);
        };
        let inspect = program::run("wpctl", &["inspect", SINK]).unwrap_or_default();
        let output = parse_name(&inspect).unwrap_or_default();
        let current = parse_id(&inspect);
        let objects = program::run("pw-dump", &["--no-colors"]).map(|d| objects(&d)).unwrap_or_default();
        let mut outputs = parse_outputs(&objects);
        for o in &mut outputs {
            o.current = Some(o.id) == current;
        }
        let streams = streams::parse_streams(&objects, &Lowered::read(self.lowered.as_deref()));
        // No source at all is no error: a computer without a microphone.
        let source = program::run("wpctl", &["inspect", inputs::SOURCE]).ok().as_deref().and_then(parse_id);
        let mut inputs = inputs::parse_inputs(&objects);
        for i in &mut inputs {
            i.current = Some(i.id) == source;
        }
        Update::Sound(Part::Ready(Sound { volume, muted, output, outputs, streams, inputs }))
    }

    fn watch(&mut self, poke: Poke) {
        // The voice writes its file once the volumes stand: the graph's news
        // came before it. Kernel events only; nothing wakes while it is still.
        if let Some(file) = self.lowered.clone() {
            let on_change = poke.clone();
            match Watcher::new(move |_| {
                let _ = on_change.poke();
            }) {
                Ok(w) => {
                    w.watch(vec![Target::file(file)]);
                    self.watcher = Some(w);
                }
                Err(error) => tracing::warn!(%error, "sound: cannot watch what the voice lowers"),
            }
        }
        self.monitor = Monitor::start("pw-dump", &["--monitor", "--no-colors"], Backoff::DEFAULT, move |out| {
            // A fresh start prints the whole graph, clients and all.
            let mut graph = Graph::default();
            let updates = serde_json::Deserializer::from_reader(BufReader::new(out)).into_iter::<Vec<Value>>();
            for update in updates.map_while(Result::ok) {
                if graph.news(&update) && !poke.poke() {
                    return false;
                }
            }
            // PipeWire went away: the state is read again (missing until it
            // is back), and the monitor is started again.
            poke.poke()
        });
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        match change {
            Change::Volume(v) => {
                let level = format!("{:.2}", f32::from(v) / 100.0);
                program::run("wpctl", &["set-mute", SINK, "0"])?;
                program::run("wpctl", &["set-volume", "-l", MAX_VOLUME, SINK, &level]).map(|_| None)
            }
            Change::Muted(m) => program::run("wpctl", &["set-mute", SINK, if m { "1" } else { "0" }]).map(|_| None),
            Change::ToggleMute => program::run("wpctl", &["set-mute", SINK, "toggle"]).map(|_| None),
            Change::VolumeStep(step) => {
                let by = format!("{}%{}", step.unsigned_abs(), if step > 0 { "+" } else { "-" });
                if step <= 0 {
                    return program::run("wpctl", &["set-volume", SINK, &by]).map(|_| None);
                }
                program::run("wpctl", &["set-mute", SINK, "0"])?;
                // A boost made with the slider stays: the keys stop at 100 %.
                let now = program::run("wpctl", &["get-volume", SINK]).ok().as_deref().and_then(parse_volume).map_or(0, |(v, _)| v);
                if now >= KEY_MAX {
                    return Ok(None);
                }
                program::run("wpctl", &["set-volume", "-l", "1.0", SINK, &by]).map(|_| None)
            }
            // The default sink or source, whichever the node is; the voice's
            // echo canceller follows the source by itself.
            Change::Output(id) | Change::Input(id) => program::run("wpctl", &["set-default", &id.to_string()]).map(|_| None),
            // WirePlumber keeps a stream's volume for its program: the next one starts there too.
            Change::StreamVolume { id, volume } => {
                let (id, level) = (id.to_string(), format!("{:.2}", f32::from(volume) / 100.0));
                program::run("wpctl", &["set-mute", &id, "0"])?;
                program::run("wpctl", &["set-volume", "-l", MAX_VOLUME, &id, &level]).map(|_| None)
            }
            Change::StreamMuted { id, muted } => program::run("wpctl", &["set-mute", &id.to_string(), if muted { "1" } else { "0" }]).map(|_| None),
            other => Err(format!("{other:?} is not sound's")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpctl_volume_lines() {
        assert_eq!(parse_volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(parse_volume("Volume: 1.25 [MUTED]\n"), Some((125, true)));
        assert_eq!(parse_volume("Translate ID error"), None);
    }

    #[test]
    fn the_output_goes_by_its_nick() {
        let inspect = "id 40, type PipeWire:Interface:Node\n  * node.description = \"HyperX QuadCast Analog Stereo\"\n    node.name = \"alsa_output.usb\"\n  * node.nick = \"HyperX QuadCast\"\n";
        assert_eq!(parse_name(inspect).as_deref(), Some("HyperX QuadCast"));
        assert_eq!(parse_name("  * node.description = \"HDMI\"\n").as_deref(), Some("HDMI"));
        assert_eq!(parse_name(""), None);
        assert_eq!(parse_id(inspect), Some(40));
        assert_eq!(parse_id("Translate ID error"), None);
    }

    #[test]
    fn outputs_are_the_sinks_of_the_graph() {
        let dump = r#"[
            {"id": 0, "type": "PipeWire:Interface:Core", "info": {"props": {}}},
            {"id": 47, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "alsa_output.usb-HP__Inc_HyperX_QuadCast_4111-00.analog-stereo",
                "node.nick": "HyperX QuadCast", "node.description": "HyperX QuadCast Analog Stereo", "device.api": "alsa", "device.bus": "usb"}}},
            {"id": 46, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.nick": "HyperX QuadCast"}}},
            {"id": 61, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "alsa_output.pci-0000_0c_00.1.hdmi-stereo",
                "node.nick": "U28E590", "device.profile.description": "Digital Stereo (HDMI)", "device.api": "alsa", "device.bus": "pci"}}},
            {"id": 70, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "bluez_output.AA_BB.1", "node.description": "AirPods", "device.api": "bluez5"}}},
            {"id": 42, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "bluez_output.02:FA:CE:00:00:01", "node.description": "AirPods Pro"}}},
            {"id": 73, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "alsa_output.pci-0000_0e_00.6.analog-stereo", "node.description": "Встроенное аудио", "device.api": "alsa", "device.bus": "pci"}}},
            {"id": 80, "type": "PipeWire:Interface:Node", "info": null}
        ]"#;
        let got: Vec<_> = parse_outputs(&objects(dump)).into_iter().map(|o| (o.id, o.name, o.kind)).collect();
        assert_eq!(got, [
            (47, "HyperX QuadCast".to_string(), OutputKind::Usb),
            (61, "U28E590".to_string(), OutputKind::Hdmi),
            (70, "AirPods".to_string(), OutputKind::Bluetooth),
            (42, "AirPods Pro".to_string(), OutputKind::Bluetooth),
            (73, "Встроенное аудио".to_string(), OutputKind::Analog),
        ]);
        assert!(parse_outputs(&objects("not json")).is_empty());
    }

    #[test]
    fn reading_the_state_is_no_news() {
        let mut graph = Graph::default();
        let update = |text: &str| serde_json::from_str::<Vec<Value>>(text).unwrap();
        let first = r#"[{"id": 0, "type": "PipeWire:Interface:Core", "info": {}}, {"id": 35, "type": "PipeWire:Interface:Client", "info": {}}]"#;
        assert!(graph.news(&update(first)), "the first dump is the whole graph");
        // What one `wpctl get-volume` makes the monitor print.
        assert!(!graph.news(&update(r#"[{"id": 83, "type": "PipeWire:Interface:Client", "info": {"props": {}}}]"#)));
        assert!(!graph.news(&update(r#"[{"id": 83, "info": null}]"#)));
        assert!(!graph.news(&update(r#"[{"id": 35, "info": null}]"#)));
        // A volume or a new output is.
        assert!(graph.news(&update(r#"[{"id": 47, "type": "PipeWire:Interface:Node", "info": {"params": {}}}]"#)));
        assert!(graph.news(&update(r#"[{"id": 61, "info": null}]"#)), "an object gone that was no client");
        // The id of a client gone may come back as a node.
        assert!(graph.news(&update(r#"[{"id": 83, "type": "PipeWire:Interface:Node", "info": {}}]"#)));
    }
}
