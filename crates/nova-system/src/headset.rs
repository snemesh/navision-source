// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a headset tells of itself beyond playing sound (AirPods over Apple's
//! own protocol): the charge of each bud and of the case, whether each is
//! worn, its noise control and switches — and how a change of them shows at
//! once. Every part is optional: only what the device itself told is shown.

use serde::{Deserialize, Serialize};

/// A headset's own features, as it told them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Headset {
    /// The product as it names itself («AirPods Pro»); empty if not told.
    pub product: String,
    /// Its model number («A2698»).
    pub model: String,
    pub firmware: String,
    pub left: Option<Cell>,
    pub right: Option<Cell>,
    pub case: Option<Cell>,
    /// A one-piece headset's own charge (AirPods Max).
    pub whole: Option<Cell>,
    pub left_worn: Option<Wear>,
    pub right_worn: Option<Wear>,
    /// The noise control now; `None` when the headset has none or did not tell.
    pub noise: Option<NoiseMode>,
    /// The noise modes to offer, in the order to show them.
    pub modes: Vec<NoiseMode>,
    /// «Осведомлённость о разговоре»: quieter while the wearer speaks.
    pub conversation: Option<bool>,
    /// Which bud's microphone is used.
    pub mic: Option<MicSide>,
    /// Noise cancellation with one bud in.
    pub one_bud: Option<bool>,
}

/// The charge of a bud, the case or a one-piece headset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cell {
    pub percent: u8,
    pub charging: bool,
}

/// Where a bud is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wear {
    InEar,
    InCase,
    /// Out of the ear and out of the case; also what this side does not know.
    #[default]
    #[serde(other)]
    Out,
}

/// The noise control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseMode {
    Off,
    /// Noise cancellation.
    Cancel,
    Transparency,
    Adaptive,
    /// A mode this side does not know: nothing to choose.
    #[default]
    #[serde(other)]
    Unknown,
}

/// Which bud's microphone is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicSide {
    Left,
    Right,
    /// The headset chooses (the bud in the ear); also what this side does not know.
    #[default]
    #[serde(other)]
    Auto,
}

/// One feature of a headset set to a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadsetSet {
    Noise(NoiseMode),
    Conversation(bool),
    Mic(MicSide),
    OneBud(bool),
}

impl HeadsetSet {
    /// Two settings of one feature replace each other.
    pub(crate) fn same_feature(&self, other: &HeadsetSet) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

impl NoiseMode {
    /// Its name in Settings.
    pub fn label(self) -> &'static str {
        match self {
            NoiseMode::Off => "Выкл.",
            NoiseMode::Cancel => "Шумоподавление",
            NoiseMode::Transparency => "Прозрачность",
            NoiseMode::Adaptive => "Адаптивный",
            NoiseMode::Unknown => "Другой",
        }
    }

    /// The word agents and `nova-ctl` name it by.
    pub fn word(self) -> &'static str {
        match self {
            NoiseMode::Off => "off",
            NoiseMode::Cancel => "anc",
            NoiseMode::Transparency => "transparency",
            NoiseMode::Adaptive => "adaptive",
            NoiseMode::Unknown => "unknown",
        }
    }

    pub fn by_word(word: &str) -> Option<NoiseMode> {
        [NoiseMode::Off, NoiseMode::Cancel, NoiseMode::Transparency, NoiseMode::Adaptive].into_iter().find(|m| m.word() == word)
    }
}

impl Headset {
    /// The headset as it will be once `set` is made: only a feature it told
    /// of changes, and a noise mode only to one it offers.
    pub fn apply(&mut self, set: HeadsetSet) {
        match set {
            HeadsetSet::Noise(mode) if self.noise.is_some() && self.modes.contains(&mode) => self.noise = Some(mode),
            HeadsetSet::Conversation(on) if self.conversation.is_some() => self.conversation = Some(on),
            HeadsetSet::Mic(side) if self.mic.is_some() => self.mic = Some(side),
            HeadsetSet::OneBud(on) if self.one_bud.is_some() => self.one_bud = Some(on),
            _ => {}
        }
    }

    /// Whether `set` names a feature this headset told of (and, for noise,
    /// a mode it offers): what may be asked of it.
    pub fn offers(&self, set: HeadsetSet) -> bool {
        match set {
            HeadsetSet::Noise(mode) => self.noise.is_some() && self.modes.contains(&mode),
            HeadsetSet::Conversation(_) => self.conversation.is_some(),
            HeadsetSet::Mic(_) => self.mic.is_some(),
            HeadsetSet::OneBud(_) => self.one_bud.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pods() -> Headset {
        Headset {
            noise: Some(NoiseMode::Cancel),
            modes: vec![NoiseMode::Transparency, NoiseMode::Adaptive, NoiseMode::Cancel],
            conversation: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn only_told_features_change() {
        let mut h = pods();
        h.apply(HeadsetSet::Noise(NoiseMode::Adaptive));
        h.apply(HeadsetSet::Conversation(false));
        h.apply(HeadsetSet::Mic(MicSide::Left));
        h.apply(HeadsetSet::OneBud(true));
        assert_eq!((h.noise, h.conversation, h.mic, h.one_bud), (Some(NoiseMode::Adaptive), Some(false), None, None));
        h.apply(HeadsetSet::Noise(NoiseMode::Off));
        assert_eq!(h.noise, Some(NoiseMode::Adaptive), "off is not offered");
        assert!(!h.offers(HeadsetSet::Noise(NoiseMode::Off)) && h.offers(HeadsetSet::Noise(NoiseMode::Transparency)));
        assert!(!h.offers(HeadsetSet::Mic(MicSide::Auto)));
    }

    #[test]
    fn a_stable_shape_and_unknown_words_are_harmless() {
        let set = HeadsetSet::Noise(NoiseMode::Transparency);
        assert_eq!(serde_json::to_string(&set).unwrap(), r#"{"noise":"transparency"}"#);
        assert!(set.same_feature(&HeadsetSet::Noise(NoiseMode::Off)) && !set.same_feature(&HeadsetSet::Conversation(true)));
        let h: Headset = serde_json::from_str(r#"{"noise":"loud","modes":["cancel","loud"],"left_worn":"on_head","spatial":true}"#).unwrap();
        assert_eq!((h.noise, h.modes, h.left_worn), (Some(NoiseMode::Unknown), vec![NoiseMode::Cancel, NoiseMode::Unknown], Some(Wear::Out)));
        assert_eq!(NoiseMode::by_word("adaptive"), Some(NoiseMode::Adaptive));
        assert_eq!(NoiseMode::by_word("unknown"), None);
    }
}
