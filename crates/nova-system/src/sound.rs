// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sound as the control centre shows it: the default output's volume and
//! mute, the outputs to choose from (the inputs are [`crate::audio_input`]'s),
//! the other programs' playback streams with their own volumes, and how each
//! change shows at once.

use crate::audio_input::AudioInput;
use serde::{Deserialize, Serialize};

/// The most the volume keys raise it to: above is boosting, the slider's.
pub const KEY_MAX: u8 = 100;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// Volume of the default output, in percent; above 100 when boosted.
    pub volume: u8,
    pub muted: bool,
    /// The default output's name.
    pub output: String,
    /// Every output sound can go to, in PipeWire's order.
    pub outputs: Vec<AudioOutput>,
    /// The playback streams of other programs (not NovaOS's own speech),
    /// in PipeWire's order.
    pub streams: Vec<PlayStream>,
    /// Every input sound can be recorded from, in PipeWire's order.
    pub inputs: Vec<AudioInput>,
}

/// A program's playback stream (a PipeWire `Stream/Output/Audio` node) and
/// its own volume, which the session manager remembers for the program.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayStream {
    /// PipeWire's object id: what `wpctl set-volume` takes.
    pub id: u32,
    /// Never reused while PipeWire runs, unlike `id`.
    pub serial: u64,
    /// `application.name`, else `media.role`.
    pub name: String,
    /// `application.icon-name`; empty: none.
    pub icon: String,
    /// On the slider's (cubic) scale, in percent: what `wpctl` shows.
    pub volume: u8,
    pub muted: bool,
    /// Lowered by NovaOS's voice while the Помощник speaks; it comes back by itself.
    pub ducked: bool,
}

/// Below this share of its full loudness (linear, PipeWire's own
/// `channelVolumes`) a stream that NovaOS is not lowering now is suspect:
/// nobody sets a program that quiet on purpose, a volume stuck after
/// lowering does end there (#1353: 0.2ⁿ, 0.008 for Chrome). 0.05 is about
/// 37 % on the slider.
pub(crate) const QUIET_BELOW: f32 = 0.05;

impl PlayStream {
    /// The slider's percent of a linear volume (`wpctl`'s cubic scale).
    pub fn percent_of(linear: f32) -> u8 {
        (linear.max(0.0).cbrt() * 100.0).round().clamp(0.0, 255.0) as u8
    }

    /// Its loudness is suspiciously low and NovaOS is not lowering it now:
    /// worth a button that brings it back to full.
    pub fn too_quiet(&self) -> bool {
        let linear = (f32::from(self.volume) / 100.0).powi(3);
        !self.ducked && linear < QUIET_BELOW
    }

    /// The stream as it is once set to `volume` percent; it unmutes, as the
    /// output's slider does.
    fn set(&mut self, volume: u8) {
        self.volume = volume;
        self.muted = false;
        self.ducked = false;
    }
}

/// An output sound can go to (a PipeWire sink).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioOutput {
    /// PipeWire's object id: what `wpctl set-default` takes.
    pub id: u32,
    pub name: String,
    pub kind: OutputKind,
    /// Sound goes here now.
    pub current: bool,
}

/// What an output is plugged into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    /// A monitor's speakers or a receiver, over HDMI or DisplayPort.
    Hdmi,
    Usb,
    Bluetooth,
    /// A jack or speakers of the computer itself.
    Analog,
    #[default]
    #[serde(other)]
    Other,
}

impl OutputKind {
    /// The line beside an output's name.
    pub fn label(self) -> &'static str {
        match self {
            OutputKind::Hdmi => "HDMI",
            OutputKind::Usb => "USB",
            OutputKind::Bluetooth => "Bluetooth",
            OutputKind::Analog => "Аналоговый",
            OutputKind::Other => "",
        }
    }
}

impl Sound {
    /// `step` percent up or down, as a volume key: up unmutes and stops at
    /// [`KEY_MAX`] (a boosted volume stays), down stops at silence.
    pub fn step(&mut self, step: i8) {
        if step > 0 {
            self.muted = false;
            if self.volume < KEY_MAX {
                self.volume = (self.volume.saturating_add(step.unsigned_abs())).min(KEY_MAX);
            }
        } else {
            self.volume = self.volume.saturating_sub(step.unsigned_abs());
        }
    }

    /// Sound goes to output `id` from now on; one that is not there changes nothing.
    pub fn choose(&mut self, id: u32) {
        let Some(name) = self.outputs.iter().find(|o| o.id == id).map(|o| o.name.clone()) else { return };
        for o in &mut self.outputs {
            o.current = o.id == id;
        }
        self.output = name;
    }

    /// Stream `id` set to `volume` percent; a gone one changes nothing.
    pub(crate) fn set_stream(&mut self, id: u32, volume: u8) {
        if let Some(s) = self.streams.iter_mut().find(|s| s.id == id) {
            s.set(volume);
        }
    }

    /// Stream `id` muted or not.
    pub(crate) fn mute_stream(&mut self, id: u32, muted: bool) {
        if let Some(s) = self.streams.iter_mut().find(|s| s.id == id) {
            s.muted = muted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(id: u32, name: &str, kind: OutputKind, current: bool) -> AudioOutput {
        AudioOutput { id, name: name.into(), kind, current }
    }

    #[test]
    fn volume_keys_unmute_going_up_and_never_boost() {
        let mut s = Sound { volume: 97, muted: true, ..Default::default() };
        s.step(5);
        assert_eq!((s.volume, s.muted), (100, false));
        s.volume = 120;
        s.step(5);
        assert_eq!(s.volume, 120, "a boost made with the slider stays");
        s.step(-5);
        assert_eq!(s.volume, 115);
        s.volume = 3;
        s.muted = true;
        s.step(-5);
        assert_eq!((s.volume, s.muted), (0, true), "down keeps it muted");
    }

    #[test]
    fn choosing_an_output_moves_the_tick_and_the_name() {
        let mut s = Sound { output: "HyperX".into(), outputs: vec![out(47, "HyperX", OutputKind::Usb, true), out(61, "U28E590", OutputKind::Hdmi, false)], ..Default::default() };
        s.choose(61);
        assert_eq!(s.output, "U28E590");
        assert_eq!(s.outputs.iter().map(|o| o.current).collect::<Vec<_>>(), [false, true]);
        s.choose(5);
        assert_eq!(s.output, "U28E590", "a gone output changes nothing");
    }

    #[test]
    fn an_older_peer_reads_outputs_it_does_not_know() {
        let s: Sound = serde_json::from_str(r#"{"volume":40,"outputs":[{"id":3,"name":"AirPlay","kind":"airplay","current":true,"latency":20}]}"#).unwrap();
        assert_eq!(s.outputs, [out(3, "AirPlay", OutputKind::Other, true)]);
        assert_eq!(OutputKind::Hdmi.label(), "HDMI");
        let old: Sound = serde_json::from_str(r#"{"volume":40}"#).unwrap();
        assert!(old.streams.is_empty(), "a service without streams");
    }

    #[test]
    fn a_stream_stuck_low_is_suspect_unless_lowered_now() {
        let stream = |volume, ducked| PlayStream { id: 9, name: "Google Chrome".into(), volume, ducked, ..Default::default() };
        // #1353: 0.008 of Chrome's loudness is 20 % on the slider.
        assert_eq!(PlayStream::percent_of(0.008), 20);
        assert_eq!(PlayStream::percent_of(1.0), 100);
        assert_eq!(PlayStream::percent_of(-0.1), 0);
        assert!(stream(20, false).too_quiet());
        assert!(stream(34, false).too_quiet(), "0.04: two lowerings stuck");
        assert!(!stream(58, false).too_quiet(), "0.2 is quiet, not stuck");
        assert!(!stream(20, true).too_quiet(), "the voice lowers it now: it comes back by itself");
        let mut s = Sound { streams: vec![PlayStream { muted: true, ..stream(20, true) }], ..Default::default() };
        s.set_stream(9, 100);
        assert_eq!((s.streams[0].volume, s.streams[0].muted, s.streams[0].ducked), (100, false, false));
        s.mute_stream(9, true);
        assert!(s.streams[0].muted);
        s.set_stream(5, 10);
        assert_eq!(s.streams[0].volume, 100, "a gone stream changes nothing");
    }
}
