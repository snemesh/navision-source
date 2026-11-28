// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The PipeWire canceller: `libpipewire-module-echo-cancel` with the WebRTC
//! processor, loaded by a `pipewire -c <conf>` helper of its own (as the
//! system runs its filter chain). The module's nodes belong to the helper:
//! when it exits — stopped, crashed, or killed with the service through the
//! parent-death signal — PipeWire removes them, so nothing is left behind.
//!
//! The nodes have names of their own (`nova-aec-*-<pid>-<session>`: a
//! session replacing another starts its helper while the old one is still
//! being killed, and must not record from the old one's source or lose its
//! config to the old one's going), are virtual, have
//! no session priority (never picked as the default device) and no target:
//! the session manager links the module's capture to the default
//! microphone and its playback (or, in monitor mode, its reference) to the
//! default output, and follows them when they change. WebRTC's gain control
//! stays off: the recorder's pause detection reads the level as it is.

use super::{Canceller, Helper, Route};
use nova_voice::Echo;
use std::{
    future::Future,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
    pin::Pin,
    process::Stdio,
};

/// The module's nodes for one service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    /// The stream from the microphone into the canceller.
    pub capture: String,
    /// The cancelled microphone: what the session records.
    pub source: String,
    /// Sink mode: the sink speech plays into; monitor mode: the stream that
    /// takes the default output's monitor as the reference.
    pub sink: String,
    /// Sink mode: the stream from the sink on to the speakers.
    pub playback: String,
}

impl Names {
    pub fn new(tag: &str) -> Self {
        Self {
            capture: format!("nova-aec-capture-{tag}"),
            source: format!("nova-aec-source-{tag}"),
            sink: format!("nova-aec-sink-{tag}"),
            playback: format!("nova-aec-playback-{tag}"),
        }
    }
}

/// WebRTC's processing: echo cancelling with its residual suppression and
/// noise suppression, a high-pass for rumble; no gain control.
const AEC_ARGS: &str = "{ webrtc.gain_control = false webrtc.high_pass_filter = true webrtc.noise_suppression = true }";

/// The canceller's block, in samples at [`BLOCK_RATE`]: 40 ms, four of
/// WebRTC's 10 ms frames. The module asks the graph for its block as the
/// latency (`node.latency`), and PipeWire runs the graph at the largest
/// power of two not above it. WebRTC's own 10 ms (480) put the whole audio
/// graph of the machine at 256 (5.3 ms) while the canceller ran: a deadline
/// a loaded machine misses, and at each missed cycle the module drops
/// samples of one input to line the two up again and the echo leaks
/// (#1228: «sink, desk» 10 dB on a loaded runner, 62 dB on the next run).
/// 1920 keeps PipeWire's default quantum, 1024 (21 ms). The block is not
/// shorter than the quantum: a quantum longer than the block makes the
/// module drop a block every few cycles (`check-aec --quantum 512`).
const BLOCK: u32 = 1920;
const BLOCK_RATE: u32 = 48_000;

/// The module's arguments (SPA-JSON) for `mode`.
pub fn module_args(mode: Echo, names: &Names) -> String {
    let props = |name: &str, description: &str| format!("{{ node.name = \"{name}\" node.description = \"{description}\" }}");
    let mut args = vec![
        "library.name = aec/libspa-aec-webrtc".to_string(),
        format!("node.latency = {BLOCK}/{BLOCK_RATE}"),
        format!("aec.args = {AEC_ARGS}"),
        "audio.channels = 1".to_string(),
        "audio.position = [ MONO ]".to_string(),
        format!("capture.props = {}", props(&names.capture, "Помощник: микрофон для подавления эха")),
        format!("source.props = {}", props(&names.source, "Помощник: микрофон без эха")),
    ];
    match mode {
        Echo::Sink => {
            args.push(format!("sink.props = {}", props(&names.sink, "Помощник: голос")));
            args.push(format!("playback.props = {}", props(&names.playback, "Помощник: голос в колонки")));
        }
        _ => {
            args.push("monitor.mode = true".to_string());
            args.push(format!("sink.props = {}", props(&names.sink, "Помощник: то, что играют колонки")));
        }
    }
    format!("{{ {} }}", args.join(" "))
}

/// The helper's whole config: a PipeWire client (not a daemon) with only
/// what the module needs, real-time scheduling if it is allowed.
pub fn conf(mode: Echo, names: &Names) -> String {
    format!(
        "# nova-voxd: echo cancelling for «Разговор»; removed with the helper.\n\
         context.properties = {{ core.daemon = false log.level = 1 }}\n\
         context.spa-libs = {{ audio.convert.* = audioconvert/libspa-audioconvert support.* = support/libspa-support }}\n\
         context.modules = [\n\
         \x20   {{ name = libpipewire-module-rt args = {{ }} flags = [ ifexists nofail ] }}\n\
         \x20   {{ name = libpipewire-module-protocol-native }}\n\
         \x20   {{ name = libpipewire-module-client-node }}\n\
         \x20   {{ name = libpipewire-module-adapter }}\n\
         \x20   {{ name = libpipewire-module-echo-cancel args = {} }}\n\
         ]\n",
        module_args(mode, names)
    )
}

/// The adapter: `program -c <conf>`, the conf written into `dir`.
pub struct PipeWire {
    /// The service's: its sessions' tags begin with it.
    tag: String,
    dir: PathBuf,
    program: String,
}

impl PipeWire {
    /// The service's own: names by its pid, the conf in the user's runtime directory.
    pub fn live() -> Self {
        let tag = std::process::id().to_string();
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let dir = runtime.join("nova");
        // A service killed by a signal (NovaOS restarting) never drops its helper: its config stays (#1457).
        sweep(&dir, |pid| std::path::Path::new(&format!("/proc/{pid}")).exists());
        Self::new(&tag, dir, "pipewire")
    }

    pub fn new(tag: &str, dir: PathBuf, program: &str) -> Self {
        Self { tag: tag.to_string(), dir, program: program.to_string() }
    }

    /// Session `session`'s tag: its nodes' names and its conf's.
    fn tag(&self, session: u64) -> String {
        format!("{}-{session}", self.tag)
    }

    fn write_conf(&self, mode: Echo, session: u64) -> std::io::Result<PathBuf> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.dir)?;
        let tag = self.tag(session);
        let path = self.dir.join(format!("voxd-echo-{tag}.conf"));
        let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path)?;
        file.write_all(conf(mode, &Names::new(&tag)).as_bytes())?;
        Ok(path)
    }
}

impl Canceller for PipeWire {
    fn route(&self, mode: Echo, session: u64) -> Route {
        let names = Names::new(&self.tag(session));
        Route { capture: Some(names.source), playback: (mode == Echo::Sink).then_some(names.sink) }
    }

    fn spawn(&self, mode: Echo, session: u64) -> Result<Box<dyn Helper>, String> {
        let conf = self.write_conf(mode, session).map_err(|err| format!("cannot write the canceller's config: {err}"))?;
        let mut command = tokio::process::Command::new(&self.program);
        // Its errors (a module or plugin missing) go to the service's log.
        command.arg("-c").arg(&conf).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit()).kill_on_drop(true);
        nova_child::bind_to_parent(command.as_std_mut(), libc::SIGKILL);
        match command.spawn() {
            Ok(child) => Ok(Box::new(Process { child, conf })),
            Err(err) => {
                let _ = std::fs::remove_file(&conf);
                Err(format!("cannot run {}: {err}", self.program))
            }
        }
    }
}

/// Removes the configs in `dir` of services that are gone (`alive` says
/// whether a pid runs): `voxd-echo-<pid>[-<session>].conf`.
fn sweep(dir: &std::path::Path, alive: impl Fn(u32) -> bool) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix("voxd-echo-")?.strip_suffix(".conf")?.split('-').next()?.parse::<u32>().ok());
        let Some(pid) = pid else { continue };
        if !alive(pid) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The running helper; dropping it kills it and removes its config.
struct Process {
    child: tokio::process::Child,
    conf: PathBuf,
}

impl Helper for Process {
    fn ended(&mut self) -> Pin<Box<dyn Future<Output = String> + Send + '_>> {
        Box::pin(async move {
            match self.child.wait().await {
                Ok(status) => format!("pipewire {status}"),
                Err(err) => format!("pipewire: {err}"),
            }
        })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // kill_on_drop sends SIGKILL; the module's nodes go with the process.
        let _ = std::fs::remove_file(&self.conf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_configs_of_services_gone_are_swept_and_the_rest_kept() {
        let dir = std::env::temp_dir().join(format!("nova-voxd-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["voxd-echo-11.conf", "voxd-echo-11-3.conf", "voxd-echo-22-0.conf", "voxd-echo-x.conf", "other.conf"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        sweep(&dir, |pid| pid == 22);
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(left, ["other.conf", "voxd-echo-22-0.conf", "voxd-echo-x.conf"]);
    }

    #[test]
    fn monitor_mode_takes_the_default_outputs_monitor_and_makes_no_sink() {
        let names = Names::new("42");
        let args = module_args(Echo::Monitor, &names);
        assert!(args.starts_with("{ library.name = aec/libspa-aec-webrtc "), "{args}");
        assert!(args.contains("monitor.mode = true"));
        assert!(args.contains("webrtc.gain_control = false"), "no gain control: {args}");
        assert!(args.contains("capture.props = { node.name = \"nova-aec-capture-42\""));
        assert!(args.contains("source.props = { node.name = \"nova-aec-source-42\""));
        assert!(args.contains("sink.props = { node.name = \"nova-aec-sink-42\""));
        assert!(!args.contains("playback.props"), "monitor mode plays nothing: {args}");
        // Nothing that would make a node a default or pin it to a device.
        for word in ["priority", "target.object", "node.target", "default"] {
            assert!(!args.contains(word), "{word} in {args}");
        }
        assert_eq!(args.matches('{').count(), args.matches('}').count());
    }

    #[test]
    fn sink_mode_has_a_sink_and_a_playback_to_the_speakers() {
        let names = Names::new("7");
        let args = module_args(Echo::Sink, &names);
        assert!(!args.contains("monitor.mode"));
        assert!(args.contains("sink.props = { node.name = \"nova-aec-sink-7\""));
        assert!(args.contains("playback.props = { node.name = \"nova-aec-playback-7\""));
        let pw = PipeWire::new("7", std::env::temp_dir(), "pipewire");
        assert_eq!(pw.route(Echo::Sink, 2), Route { capture: Some("nova-aec-source-7-2".into()), playback: Some("nova-aec-sink-7-2".into()) });
        assert_eq!(pw.route(Echo::Monitor, 3), Route { capture: Some("nova-aec-source-7-3".into()), playback: None });
    }

    /// The quantum PipeWire runs the graph at for a node asking `latency`
    /// samples: the largest power of two not above it.
    fn quantum_for(latency: u32) -> u32 {
        1 << (31 - latency.leading_zeros())
    }

    #[test]
    fn the_block_keeps_the_graph_at_its_default_quantum() {
        let args = module_args(Echo::Sink, &Names::new("1"));
        assert!(args.contains("node.latency = 1920/48000"), "{args}");
        // Whole 10 ms frames of WebRTC's.
        assert_eq!(BLOCK % (BLOCK_RATE / 100), 0);
        // 480 (WebRTC's own 10 ms) ran the graph at 256, 5.3 ms a cycle (#1228).
        assert_eq!(quantum_for(480), 256);
        // The block keeps PipeWire's default quantum, and is not shorter than it.
        assert_eq!(quantum_for(BLOCK), 1024);
        assert!(BLOCK >= quantum_for(BLOCK));
    }

    #[test]
    fn the_conf_is_a_client_with_the_module_last() {
        let conf = conf(Echo::Monitor, &Names::new("1"));
        assert!(conf.contains("core.daemon = false"));
        let at = |m: &str| conf.find(m).unwrap_or_else(|| panic!("{m} in {conf}"));
        assert!(at("libpipewire-module-protocol-native") < at("libpipewire-module-echo-cancel"));
        assert!(at("libpipewire-module-adapter") < at("libpipewire-module-echo-cancel"));
        assert!(conf.contains("libpipewire-module-rt args = { } flags = [ ifexists nofail ]"));
        assert_eq!(conf.matches('{').count(), conf.matches('}').count());
        assert_eq!(conf.matches('[').count(), conf.matches(']').count());
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-voxd-echo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_helper_gets_its_conf_and_dies_with_its_handle() {
        let dir = scratch("run");
        // A stand-in for pipewire: copies its conf aside, then waits to be killed.
        let script = dir.with_extension("sh");
        std::fs::write(&script, format!("#!/bin/sh\ncp \"$2\" {}/seen.conf\nexec sleep 60\n", dir.display())).unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let pw = PipeWire::new("t", dir.clone(), script.to_str().unwrap());
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut helper = pw.spawn(Echo::Monitor, 1).unwrap();
            let conf = dir.join("voxd-echo-t-1.conf");
            assert!(conf.exists());
            let mode = std::fs::metadata(&conf).unwrap().permissions();
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777, 0o600);
            // Alive: `ended` does not resolve.
            assert!(tokio::time::timeout(std::time::Duration::from_millis(300), helper.ended()).await.is_err());
            assert!(std::fs::read_to_string(dir.join("seen.conf")).unwrap().contains("nova-aec-source-t-1"));
            // The next session's helper starts before this one is killed:
            // this one's going leaves the next one's conf.
            let next = pw.spawn(Echo::Monitor, 2).unwrap();
            drop(helper);
            assert!(!conf.exists(), "the conf goes with the helper");
            assert!(dir.join("voxd-echo-t-2.conf").exists(), "the next session's stays");
            drop(next);
        });
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&script);
    }

    #[test]
    fn a_missing_program_or_a_failing_one_is_reported() {
        let dir = scratch("fail");
        let program = crate::missing::path("pipewire").display().to_string();
        let missing = PipeWire::new("m", dir.clone(), &program);
        assert!(missing.spawn(Echo::Monitor, 0).is_err_and(|e| e.contains(&program)));
        assert!(!dir.join("voxd-echo-m-0.conf").exists());
        let failing = PipeWire::new("f", dir.clone(), "false");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let why = runtime.block_on(async { failing.spawn(Echo::Sink, 0).unwrap().ended().await });
        assert!(why.contains("exit status: 1"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
