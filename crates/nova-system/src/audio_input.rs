// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The inputs sound is recorded from (PipeWire's sources: microphones), as
//! the control centre lists them beside the outputs, which one records now,
//! and choosing another, which shows at once.

use crate::sound::Sound;
use serde::{Deserialize, Serialize};

/// An input sound can be recorded from (a PipeWire `Audio/Source` of a
/// device: NovaOS's own echo-cancelled source and other virtual ones are
/// not listed).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioInput {
    /// PipeWire's object id: what `wpctl set-default` takes.
    pub id: u32,
    pub name: String,
    pub kind: InputKind,
    /// The default source: programs that do not pick one (the Помощник's
    /// voice among them) record from it.
    pub current: bool,
}

/// What an input is plugged into: the computer's own microphone or jack
/// (`Builtin`), USB, or a Bluetooth headset — whose microphone, while it
/// records, puts the headset in its headset mode (HFP, 16 kHz at best),
/// lower than music quality. A kind a newer service tells is `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    Builtin,
    Usb,
    Bluetooth,
    #[serde(other)]
    #[default]
    Other,
}

impl InputKind {
    /// The line beside an input's name.
    pub fn label(self) -> &'static str {
        match self {
            InputKind::Builtin => "Встроенный",
            InputKind::Usb => "USB",
            InputKind::Bluetooth => "Bluetooth",
            InputKind::Other => "",
        }
    }
}

/// What a Bluetooth microphone costs, said wherever one can be chosen: it is
/// Bluetooth Classic's, nothing NovaOS could do better.
pub const BLUETOOTH_NOTE: &str = "Микрофон Bluetooth: пока он записывает, наушники играют в режиме гарнитуры (качество звука ниже).";

impl Sound {
    /// Sound is recorded from input `id` from now on; one that is not there changes nothing.
    pub(crate) fn choose_input(&mut self, id: u32) {
        if !self.inputs.iter().any(|i| i.id == id) {
            return;
        }
        for i in &mut self.inputs {
            i.current = i.id == id;
        }
    }

    /// The input recording now, if it is known.
    pub fn input(&self) -> Option<&AudioInput> {
        self.inputs.iter().find(|i| i.current)
    }

    /// A Bluetooth microphone is among the inputs: the note on what it costs belongs beside them.
    pub fn bluetooth_input(&self) -> bool {
        self.inputs.iter().any(|i| i.kind == InputKind::Bluetooth)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(id: u32, name: &str, kind: InputKind, current: bool) -> AudioInput {
        AudioInput { id, name: name.into(), kind, current }
    }

    #[test]
    fn choosing_an_input_moves_the_tick() {
        let mut s = Sound { inputs: vec![input(57, "HyperX QuadCast", InputKind::Usb, true), input(76, "AirPods Pro", InputKind::Bluetooth, false)], ..Default::default() };
        assert_eq!(s.input().map(|i| i.id), Some(57));
        assert!(s.bluetooth_input());
        s.choose_input(76);
        assert_eq!(s.inputs.iter().map(|i| i.current).collect::<Vec<_>>(), [false, true]);
        s.choose_input(5);
        assert_eq!(s.input().map(|i| i.id), Some(76), "a gone input changes nothing");
    }

    #[test]
    fn an_older_peer_reads_inputs_it_does_not_know() {
        let s: Sound = serde_json::from_str(r#"{"volume":40,"inputs":[{"id":3,"name":"Array","kind":"array","current":true,"gain":2}]}"#).unwrap();
        assert_eq!(s.inputs, [input(3, "Array", InputKind::Other, true)]);
        let old: Sound = serde_json::from_str(r#"{"volume":40}"#).unwrap();
        assert!(old.inputs.is_empty() && old.input().is_none() && !old.bluetooth_input(), "a service without inputs");
        assert_eq!(InputKind::Builtin.label(), "Встроенный");
    }
}
