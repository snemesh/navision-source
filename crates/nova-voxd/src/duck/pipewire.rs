// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The [`Mixer`] of this machine: PipeWire's playback streams from
//! `pw-dump`, their volumes set with `pw-cli set-param … Props` (the
//! stream's own `channelVolumes`, what an app's slider in a mixer moves).
//! NovaOS's own speech is left out: `pw-play` of speech carries
//! [`SPEECH_PROP`], and the echo canceller's nodes are named `nova-aec-…`.
//!
//! WirePlumber remembers a stream's volume as its program's
//! ([`REMEMBER`]): a lowered volume remembered would start the program's
//! next stream lowered, and the next speech would lower that again —
//! 1 → 0.2 → 0.04 → 0.008 (#1353). So while others are lowered the memory
//! is off ([`Mixer::remember`]), with a mark on disk that a service which
//! crashed meanwhile turns it on again by.

use super::{lowered::Stream, Mixer};
use serde_json::Value;
use std::{
    path::PathBuf,
    process::{Command, Stdio},
};

/// The node property that marks NovaOS's speech.
pub const SPEECH_PROP: &str = "nova.speech";

/// WirePlumber's setting: a stream's volume is remembered as its program's
/// and given to its next streams.
pub const REMEMBER: &str = "node.stream.restore-props";

pub struct PipeWire {
    /// There while ducking keeps WirePlumber's memory off; none: the memory
    /// is never touched (nothing would turn it on after a crash).
    mark: Option<PathBuf>,
}

impl PipeWire {
    pub fn new(mark: Option<PathBuf>) -> Self {
        Self { mark }
    }

    fn marked(&self) -> bool {
        self.mark.as_ref().is_some_and(|m| m.exists())
    }
}

/// `wpctl settings KEY VALUE`: the running WirePlumber only, never saved.
fn wpctl(value: Option<bool>) -> Result<String, String> {
    let mut cmd = Command::new("wpctl");
    cmd.args(["settings", REMEMBER]);
    if let Some(v) = value {
        cmd.arg(if v { "true" } else { "false" });
    }
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|e| format!("wpctl: {e}"))?;
    if !out.status.success() {
        return Err(format!("wpctl settings {REMEMBER}: {}", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The value in `wpctl settings KEY`'s answer («Value: true»).
fn setting(answer: &str) -> Option<bool> {
    answer.lines().find_map(|l| match l.trim().strip_prefix("Value:")?.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    })
}

impl Mixer for PipeWire {
    fn streams(&mut self) -> Result<Vec<Stream>, String> {
        let out = Command::new("pw-dump").stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|e| format!("pw-dump: {e}"))?;
        if !out.status.success() {
            return Err("pw-dump failed".into());
        }
        parse(&out.stdout)
    }

    fn set(&mut self, changes: &[(u32, Vec<f32>)]) -> Result<(), String> {
        // One process each, all at once: a step takes as long as the slowest.
        let children: Vec<_> = changes
            .iter()
            .map(|(id, volumes)| Command::new("pw-cli").args(set_param(*id, volumes)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn())
            .collect();
        let mut failed = 0;
        for child in children {
            if !child.and_then(|mut c| c.wait()).is_ok_and(|s| s.success()) {
                failed += 1;
            }
        }
        if failed == 0 { Ok(()) } else { Err(format!("pw-cli failed for {failed} of {} streams", changes.len())) }
    }

    fn remember(&mut self, on: bool) -> Result<(), String> {
        let Some(mark) = self.mark.clone() else { return Ok(()) };
        if on {
            if self.marked() {
                wpctl(Some(true))?;
                let _ = std::fs::remove_file(&mark);
            }
            return Ok(());
        }
        // Off already: by ducking (marked), or by the user, whose it stays.
        if self.marked() || setting(&wpctl(None)?) != Some(true) {
            return Ok(());
        }
        // The mark first: a crash right after still turns it on again.
        std::fs::write(&mark, b"").map_err(|e| format!("{}: {e}", mark.display()))?;
        wpctl(Some(false)).inspect_err(|_| {
            let _ = std::fs::remove_file(&mark);
        })?;
        Ok(())
    }
}

/// The arguments of `pw-cli` that set stream `id`'s volumes.
fn set_param(id: u32, volumes: &[f32]) -> [String; 4] {
    let list = volumes.iter().map(|v| format!("{v:.4}")).collect::<Vec<_>>().join(", ");
    ["set-param".into(), id.to_string(), "Props".into(), format!("{{ channelVolumes: [ {list} ] }}")]
}

/// The playback streams of other programs in `pw-dump`'s JSON.
pub fn parse(json: &[u8]) -> Result<Vec<Stream>, String> {
    let all: Vec<Value> = serde_json::from_slice(json).map_err(|e| format!("pw-dump: {e}"))?;
    Ok(all.iter().filter_map(stream).collect())
}

fn stream(object: &Value) -> Option<Stream> {
    if object.get("type")?.as_str()? != "PipeWire:Interface:Node" {
        return None;
    }
    let info = object.get("info")?;
    let props = info.get("props")?;
    let text = |key: &str| props.get(key).and_then(Value::as_str);
    if text("media.class")? != "Stream/Output/Audio" || props.get(SPEECH_PROP).is_some() || text("node.name").is_some_and(|n| n.starts_with("nova-aec-")) {
        return None;
    }
    let volumes = info.get("params")?.get("Props")?.as_array()?.iter().find_map(|p| p.get("channelVolumes")?.as_array().cloned())?;
    let volumes: Vec<f32> = volumes.iter().filter_map(|v| v.as_f64().map(|v| v as f32)).collect();
    if volumes.is_empty() {
        return None;
    }
    // The key WirePlumber remembers the stream's volume by (`formKey` of its state-stream.lua).
    let app = ["media.role", "application.id", "application.name", "media.name", "node.name"].iter().find_map(|k| Some(format!("Output/Audio:{k}:{}", text(k)?))).unwrap_or_default();
    Some(Stream { serial: props.get("object.serial")?.as_u64()?, id: u32::try_from(object.get("id")?.as_u64()?).ok()?, volumes, app })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, serial: u64, class: &str, extra: &str, volumes: &str) -> String {
        format!(
            r#"{{"id":{id},"type":"PipeWire:Interface:Node","info":{{"props":{{"media.class":"{class}","object.serial":{serial}{extra}}},"params":{{"Props":[{{"volume":1.0}},{{"channelVolumes":{volumes}}}]}}}}}}"#
        )
    }

    #[test]
    fn only_other_programs_playback_is_lowered() {
        let dump = format!(
            "[{},{},{},{},{},{}]",
            node(97, 56562, "Stream/Output/Audio", r#","node.name":"Google Chrome""#, "[1.0, 0.5]"),
            node(76, 56568, "Stream/Output/Audio", r#","node.name":"pw-play","nova.speech":"1""#, "[1.0]"),
            node(80, 56570, "Stream/Output/Audio", r#","node.name":"nova-aec-playback-7""#, "[1.0]"),
            node(81, 56571, "Stream/Input/Audio", r#","node.name":"pw-record""#, "[1.0]"),
            node(82, 56572, "Audio/Sink", r#","node.name":"hdmi""#, "[1.0, 1.0]"),
            r#"{"id":3,"type":"PipeWire:Interface:Link","info":{}}"#,
        );
        let streams = parse(dump.as_bytes()).unwrap();
        assert_eq!(streams, [Stream { serial: 56562, id: 97, volumes: vec![1.0, 0.5], app: "Output/Audio:node.name:Google Chrome".into() }]);
        assert!(parse(b"not json").is_err());
    }

    #[test]
    fn the_setting_is_read_from_wpctls_answer() {
        assert_eq!(setting("Value: true\n"), Some(true));
        assert_eq!(setting("  Value: false"), Some(false));
        assert_eq!(setting("Setting not found"), None);
    }

    #[test]
    fn without_a_mark_the_memory_is_never_touched() {
        // No wpctl runs: nothing could turn the memory on after a crash.
        let mut pw = PipeWire::new(None);
        assert!(pw.remember(false).is_ok() && pw.remember(true).is_ok());
    }

    #[test]
    fn volumes_are_set_as_the_streams_props() {
        assert_eq!(set_param(97, &[0.2, 0.25]), ["set-param", "97", "Props", "{ channelVolumes: [ 0.2000, 0.2500 ] }"]);
    }
}

/// Through the real PipeWire and WirePlumber (`NOVA_TEST_REAL_HOME=1`,
/// docs/SANDBOX.md): each leaves its program's volume, by a role of its
/// own, in the session manager's memory.
#[cfg(test)]
mod live {
    use super::*;
    use crate::duck::{Ducking, OnAir, Timing};
    use std::time::{Duration, Instant};

    /// A silent playback stream of a program of its own (`role`, so the
    /// session manager's memory of it is the test's alone).
    fn silent(role: &str) -> std::process::Child {
        let mut play = Command::new("pw-play")
            .args(["--raw", "--rate=24000", "--channels=2", "--format=s16", &format!("--media-role={role}"), "-"])
            .stdin(Stdio::piped())
            .spawn()
            .expect("pw-play");
        let mut input = play.stdin.take().unwrap();
        std::thread::spawn(move || {
            use std::io::Write;
            let zeros = [0u8; 4800];
            while input.write_all(&zeros).is_ok() {}
        });
        play
    }

    fn end(mut play: std::process::Child) {
        let _ = play.kill();
        let _ = play.wait();
    }

    /// The playing streams of `role`: linked, so the session manager has
    /// given them the program's volume already.
    fn of(role: &str) -> Vec<Stream> {
        let Ok(out) = Command::new("pw-dump").output() else { return Vec::new() };
        let all: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap_or_default();
        all.iter().filter(|o| o["info"]["props"]["media.role"] == role && o["info"]["state"] == "running").filter_map(stream).collect()
    }

    /// What `f` finds, once it does. PipeWire answers within milliseconds
    /// and a fade takes ~0.5 s; 5 s is a stuck daemon, and the test says so.
    fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(t) = f() {
                return t;
            }
            assert!(Instant::now() < deadline, "{what}: not in 5 s");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn near(a: &[f32], b: &[f32], share: f32) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(v, o)| (v - o * share).abs() < 0.01)
    }

    /// PipeWire narrowed to the test program's streams.
    struct Only(String, PipeWire);
    impl Mixer for Only {
        fn streams(&mut self) -> Result<Vec<Stream>, String> {
            Ok(of(&self.0))
        }
        fn set(&mut self, changes: &[(u32, Vec<f32>)]) -> Result<(), String> {
            self.1.set(changes)
        }
        fn remember(&mut self, on: bool) -> Result<(), String> {
            self.1.remember(on)
        }
    }

    fn ducking(role: &str, mark: &std::path::Path) -> Ducking {
        let (r, m) = (role.to_string(), mark.to_path_buf());
        Ducking::new(move || Box::new(Only(r.clone(), PipeWire::new(Some(m.clone())))), None, Timing { hold: Duration::from_millis(200), ..Timing::LIVE })
    }

    fn test_role(what: &str) -> (String, std::path::PathBuf) {
        let id = format!("{what}{}", std::process::id());
        (format!("NovaDuckTest{id}"), std::env::temp_dir().join(format!("nova-duck-memory-{id}")))
    }

    /// Lowers and gives back a silent stream of its own; other programs'
    /// streams are not touched.
    /// `NOVA_TEST_REAL_HOME=1 cargo test -p nova-voxd -- --ignored lowers_a_real_stream`
    #[test]
    #[ignore = "needs PipeWire"]
    fn lowers_a_real_stream() {
        let (role, mark) = test_role("Lowers");
        let play = silent(&role);
        let own = until("the stream", || of(&role).pop());
        let d = ducking(&role, &mark);
        let guard = d.on(nova_voice::Duck::Strong);
        until("lowered", || of(&role).pop().filter(|s| near(&s.volumes, &own.volumes, 0.2)));
        drop(guard);
        until("given back", || of(&role).pop().filter(|s| near(&s.volumes, &own.volumes, 1.0)));
        end(play);
    }

    /// A stream that ends while lowered leaves its program's next stream at
    /// the program's own volume, not at the lowered one (#1353), and the
    /// session manager remembers volumes again afterwards.
    /// `NOVA_TEST_REAL_HOME=1 cargo test -p nova-voxd -- --ignored a_lowered_volume_is_not_the_programs_next_one`
    #[test]
    #[ignore = "needs PipeWire and WirePlumber; switches the session's volume memory for a second"]
    fn a_lowered_volume_is_not_the_programs_next_one() {
        let (role, mark) = test_role("Next");
        let first = silent(&role);
        let own = until("the stream", || of(&role).pop());
        let d = ducking(&role, &mark);
        let guard = d.on(nova_voice::Duck::Strong);
        until("lowered", || of(&role).pop().filter(|s| near(&s.volumes, &own.volumes, 0.2)));
        assert!(mark.exists() && setting(&wpctl(None).unwrap()) == Some(false), "the memory is off while lowered");
        // The video is paused, the track ends: the stream goes while lowered.
        end(first);
        drop(guard);
        until("the memory on again", || (!mark.exists()).then_some(()));
        assert_eq!(setting(&wpctl(None).unwrap()), Some(true));
        let second = silent(&role);
        let next = until("the next stream", || of(&role).into_iter().find(|s| s.serial != own.serial));
        end(second);
        assert!(near(&next.volumes, &own.volumes, 1.0), "the next stream at {:?}, the program's own {:?}", next.volumes, own.volumes);
    }
}
