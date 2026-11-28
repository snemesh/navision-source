// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which output the speakers are, watched while their recording runs
//! ([`crate::far`]): the transport's watcher of the default output
//! ([`Transport::default_output`], on PipeWire `pw-metadata -m`), a child
//! process that prints a line when the default sink changes and sleeps
//! otherwise. The speakers' recording follows the default output by
//! itself, but what the canceller leaves of a new one is not what it left
//! of the old (headphones and the HDMI speakers are 15 dB and more apart),
//! so the double-talk detector learns it again from a fresh start (#1559).
//! The watcher lives with the recording and dies with it: nothing runs
//! between conversations. A transport with none, or a watcher that will not
//! start or ends, leaves the detector as it was (said in the journal).

use crate::transport::Transport;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout};

/// The metadata key of the default output in effect (the configured one is
/// what the user chose, which may be gone).
const SINK_KEY: &str = "default.audio.sink";

/// The default output as `pw-metadata`'s lines tell it.
#[derive(Debug, Default)]
pub struct Sink {
    /// The output's node name; `None` before the first line about it, or
    /// while there is no default.
    name: Option<String>,
    seen: bool,
}

impl Sink {
    /// Reads one line of `pw-metadata -m`; `true` when it is another output
    /// than the one before (not the first one seen: that is where the
    /// recording started).
    pub fn line(&mut self, line: &str) -> bool {
        let name = if let Some(rest) = line.strip_prefix("update: ") {
            if field(rest, "key") != Some(SINK_KEY) {
                return false;
            }
            field(rest, "value").map(node_name)
        } else if let Some(rest) = line.strip_prefix("remove: ") {
            if rest.ends_with("all keys") || field(rest, "key") == Some(SINK_KEY) {
                Some(None)
            } else {
                return false;
            }
        } else {
            return false;
        };
        let Some(name) = name else { return false };
        let changed = self.seen && name != self.name;
        self.seen = true;
        self.name = name;
        changed
    }
}

/// `key:'…'` of a line: the text between the quotes after `key:`. The value
/// is JSON with no single quote in it; it runs to the last `' type:`.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let start = line.find(&format!("{key}:'"))? + key.len() + 2;
    let rest = &line[start..];
    let end = if key == "value" { rest.rfind("' type:").or_else(|| rest.rfind('\''))? } else { rest.find('\'')? };
    Some(&rest[..end])
}

/// The node name in a value `{"name":"…"}`; an empty or unreadable value is no output.
fn node_name(value: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(value).ok()?;
    json.get("name")?.as_str().map(str::to_owned)
}

/// The running watcher of the default output.
pub struct Outputs {
    _child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    sink: Sink,
}

impl Outputs {
    /// The watcher of `transport`, running; `None` when it has none or it
    /// would not start (said in the journal).
    pub fn start(transport: &dyn Transport) -> Option<Self> {
        let mut command = transport.default_output()?;
        nova_child::bind_to_parent(command.as_std_mut(), libc::SIGKILL);
        let spawned = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn();
        match spawned {
            Ok(mut child) => {
                let out = child.stdout.take()?;
                Some(Outputs { _child: child, lines: BufReader::new(out).lines(), sink: Sink::default() })
            }
            Err(e) => {
                tracing::warn!(error = %e, "vox: the default output cannot be watched: a change of it is not learned afresh");
                None
            }
        }
    }

    /// Waits for the default output to change; `false` once the watcher
    /// ended (said in the journal).
    pub async fn changed(&mut self) -> bool {
        loop {
            match self.lines.next_line().await {
                Ok(Some(line)) => {
                    if self.sink.line(&line) {
                        tracing::info!(output = ?self.sink.name, "vox: the default output changed: the double-talk detector learns it afresh");
                        return true;
                    }
                }
                _ => {
                    tracing::warn!("vox: the default output's watcher ended: a change of it is not learned afresh");
                    return false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `pw-metadata -m -n default` printed on build-node, then a switch to HDMI.
    const LINES: &str = r#"Found "default" metadata 42
update: id:0 key:'default.configured.audio.sink' value:'{"name":"alsa_output.pci-0000_0c_00.6.analog-stereo"}' type:'Spa:String:JSON'
update: id:0 key:'default.audio.sink' value:'{"name":"alsa_output.pci-0000_0c_00.6.analog-stereo"}' type:'Spa:String:JSON'
update: id:0 key:'default.audio.source' value:'{"name":"alsa_input.usb-HP__Inc_HyperX_QuadCast_4111-00.analog-stereo"}' type:'Spa:String:JSON'
update: id:0 key:'default.audio.sink' value:'{"name":"alsa_output.pci-0000_0c_00.6.analog-stereo"}' type:'Spa:String:JSON'
update: id:0 key:'default.audio.source' value:'{"name":"bluez_input.02:FA:CE:00:00:01"}' type:'Spa:String:JSON'
update: id:0 key:'default.configured.audio.sink' value:'{"name":"alsa_output.pci-0000_03_00.1.hdmi-stereo"}' type:'Spa:String:JSON'
update: id:0 key:'default.audio.sink' value:'{"name":"alsa_output.pci-0000_03_00.1.hdmi-stereo"}' type:'Spa:String:JSON'
remove: id:0 key:'default.audio.sink'
update: id:0 key:'default.audio.sink' value:'{"name":"bluez_output.02:FA:CE:00:00:01.1"}' type:'Spa:String:JSON'"#;

    #[test]
    fn only_another_default_output_is_a_change() {
        let mut sink = Sink::default();
        let changes: Vec<usize> = LINES.lines().enumerate().filter(|(_, l)| sink.line(l)).map(|(i, _)| i).collect();
        // The first sink is where the recording started; the same one again,
        // the microphone and the configured sink are not changes.
        assert_eq!(changes, [7, 8, 9], "HDMI, none, AirPods");
        assert_eq!(sink.name.as_deref(), Some("bluez_output.02:FA:CE:00:00:01.1"));
    }

    #[test]
    fn all_keys_removed_is_no_output() {
        let mut sink = Sink::default();
        assert!(!sink.line(r#"update: id:0 key:'default.audio.sink' value:'{"name":"a"}' type:'Spa:String:JSON'"#));
        assert!(sink.line("remove: id:0 all keys"));
        assert!(!sink.line("remove: id:0 all keys"), "still none");
        assert!(sink.line(r#"update: id:0 key:'default.audio.sink' value:'{"name":"a"}' type:'Spa:String:JSON'"#));
    }

    #[tokio::test]
    async fn the_watcher_tells_each_change_until_it_ends() {
        let script = "printf '%s\\n' \"update: id:0 key:'default.audio.sink' value:'{\\\"name\\\":\\\"a\\\"}' type:'Spa:String:JSON'\" \
            \"update: id:0 key:'default.audio.sink' value:'{\\\"name\\\":\\\"b\\\"}' type:'Spa:String:JSON'\"";
        let mut outputs = Outputs::start(&crate::far::tests::Speakers(Some(script))).unwrap();
        assert!(outputs.changed().await, "a to b");
        assert!(!outputs.changed().await, "the watcher ended");
        assert!(Outputs::start(&crate::far::tests::Speakers(None)).is_none());
    }
}
