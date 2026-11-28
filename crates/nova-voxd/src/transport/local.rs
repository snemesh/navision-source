// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sound of this machine through PipeWire: `pw-record` for the
//! microphone, `pw-play` for speech, PipeWire's echo-cancel module for a
//! conversation (`crate::echo::pipewire`), the other streams' volumes for
//! ducking (`crate::duck::pipewire`).

use super::Transport;
use crate::{
    duck::{Ducking, OnAir},
    echo::{pipewire::PipeWire, Canceller, SpeechTarget},
    speech::play::{self, Player},
};
use std::sync::Arc;
use tokio::process::Command;

pub struct Local {
    canceller: Arc<dyn Canceller>,
    ducking: Arc<dyn OnAir>,
}

impl Local {
    pub fn new() -> Self {
        Self { canceller: Arc::new(PipeWire::live()), ducking: Arc::new(Ducking::live()) }
    }
}

impl Transport for Local {
    /// `pw-record` from the default microphone, or from `source` (the echo
    /// canceller's source; until it exists the session manager links the
    /// default microphone).
    fn microphone(&self, source: Option<&str>) -> Command {
        let mut capture = Command::new("pw-record");
        capture.args(["--raw", "--rate=16000", "--channels=1", "--format=s16", "--latency=100ms"]);
        if let Some(source) = source {
            capture.arg(format!("--target={source}"));
        }
        capture.arg("-");
        capture
    }

    /// `pw-record` at the sample's rate: a clone is made from the best the
    /// microphone gives, not dictation's 16 kHz.
    fn sample(&self) -> Command {
        let mut capture = Command::new("pw-record");
        capture.args(["--raw", &format!("--rate={}", crate::sample::RATE), "--channels=1", "--format=s16", "--latency=50ms", "-"]);
        capture
    }

    /// `pw-play` of a file (WAV, FLAC, OGG, MP3 — what libsndfile reads).
    fn play_file(&self, path: &str) -> Command {
        let mut play = Command::new("pw-play");
        play.args(["--media-role=Communication", "--", path]);
        play
    }

    fn player(&self, target: SpeechTarget) -> Arc<dyn Player> {
        Arc::new(play::Command::pw_play(target))
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.canceller.clone()
    }

    fn on_air(&self) -> Arc<dyn OnAir> {
        self.ducking.clone()
    }

    /// `pw-record` of the default output's monitor (`stream.capture.sink`:
    /// the session manager links it there, as it links the canceller's
    /// reference in `monitor` mode, and follows the default output). A
    /// capture stream: ducking leaves it alone. Short quanta, so what the
    /// speakers played reaches the detector about when the microphone does.
    fn speakers(&self) -> Option<Command> {
        let mut capture = Command::new("pw-record");
        capture.args(["--raw", "--rate=16000", "--channels=1", "--format=s16", "--latency=20ms"]);
        capture.args(["-P", &format!("{{ stream.capture.sink=true node.name=nova-far-{} }}", std::process::id())]);
        capture.arg("-");
        Some(capture)
    }

    /// `pw-metadata -m` of the default metadata, its lines as they come
    /// (`stdbuf`: to a pipe it would hold them until it exits).
    fn default_output(&self) -> Option<Command> {
        let mut watch = Command::new("stdbuf");
        watch.args(["-oL", "pw-metadata", "-m", "-n", "default"]);
        Some(watch)
    }

    /// `pw-record` of the default microphone when that is a Bluetooth one
    /// (`bluez_input.*`), else nothing: the shell exits.
    fn held_microphone(&self) -> Option<Command> {
        let mut hold = Command::new("sh");
        hold.args(["-c", HELD_MICROPHONE]);
        Some(hold)
    }
}

/// See [`Local::held_microphone`].
const HELD_MICROPHONE: &str = r#"wpctl inspect @DEFAULT_AUDIO_SOURCE@ 2>/dev/null | grep -q 'node.name = "bluez_' || exit 0
exec pw-record --raw --rate=16000 --channels=1 --format=s16 --latency=100ms -"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// The commands without the live parts: no ducking of the user's own
    /// streams (it gives back what the session's record holds as it is
    /// made) and no sweep of their runtime folder (#1587).
    fn local() -> Local {
        let dir = std::env::temp_dir().join(format!("nova-voxd-local-test-{}", std::process::id()));
        Local { canceller: Arc::new(PipeWire::new("test", dir, "pipewire")), ducking: Arc::new(crate::duck::Nothing) }
    }

    #[test]
    fn the_speakers_are_the_default_outputs_monitor() {
        let speakers = local().speakers().unwrap();
        let args: Vec<_> = speakers.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(speakers.as_std().get_program(), "pw-record");
        assert!(args.iter().any(|a| a.contains("stream.capture.sink=true")), "{args:?}");
        assert!(args.contains(&"--rate=16000".to_string()) && args.contains(&"--channels=1".to_string()), "{args:?}");
        assert!(!args.iter().any(|a| a.starts_with("--target")), "the session manager links it to the default output: {args:?}");
    }

    #[test]
    fn the_held_microphone_records_only_a_bluetooth_one() {
        let hold = local().held_microphone().unwrap();
        let args: Vec<_> = hold.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(hold.as_std().get_program(), "sh");
        assert!(args[1].contains("bluez_") && args[1].contains("|| exit 0"), "{args:?}");
        assert!(args[1].contains("exec pw-record") && !args[1].contains("--target"), "the default microphone: {args:?}");
    }

    #[test]
    fn the_microphone_is_the_cancelled_source_only_when_asked() {
        let local = local();
        let args = |c: &Command| c.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(local.microphone(None).as_std().get_program(), "pw-record");
        let plain = args(&local.microphone(None));
        assert_eq!(plain.last().map(String::as_str), Some("-"));
        assert!(!plain.iter().any(|a| a.starts_with("--target")), "dictation records the default microphone: {plain:?}");
        let talk = args(&local.microphone(Some("nova-aec-source-1")));
        assert!(talk.contains(&"--target=nova-aec-source-1".to_string()), "{talk:?}");
        assert_eq!(talk.last().map(String::as_str), Some("-"), "the output stays the last argument");
        let sample = args(&local.sample());
        assert!(sample.contains(&"--rate=48000".to_string()) && sample.last().map(String::as_str) == Some("-"), "{sample:?}");
        let play = args(&local.play_file("/tmp/-x.wav"));
        assert_eq!(&play[play.len() - 2..], ["--", "/tmp/-x.wav"], "a path is never an option: {play:?}");
    }
}
