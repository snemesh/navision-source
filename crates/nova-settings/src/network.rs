// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Wi‑Fi and → Bluetooth: the system as nova-sysd says it, and
//! for Bluetooth the page open (the list, «Дополнительно» or a device's),
//! the list's filter and how it shows devices without a name.

use crate::Field;
use nova_system::{Bluetooth, KindGroup, Part, Wifi};
use serde::{Deserialize, Serialize};

/// What Wi‑Fi shows: the radio and networks, and which list is open.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct WifiModel {
    pub wifi: Part<Wifi>,
    /// Index into the lists (nearby, known).
    pub list: usize,
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WifiAction {
    /// A list, by index.
    List(usize),
}

/// What Bluetooth shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BluetoothModel {
    pub bluetooth: Part<Bluetooth>,
    /// The page open inside the section.
    pub page: BluetoothPage,
    /// Which kinds the list nearby shows.
    pub filter: KindGroup,
    /// How devices without a name show, and whether the nearest go first:
    /// the user's, kept in their settings.
    pub prefs: BluetoothPrefs,
    /// The devices without a name the list keeps under its last row are
    /// shown for now.
    pub more: bool,
    /// «Дополнительно»: the computer's name being typed, and an address
    /// to pair with.
    pub name: Field,
    pub address: Field,
    /// What the last «Сохранить» or «Подключить» there said, if anything wrong.
    pub note: String,
}

/// A page inside Bluetooth.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BluetoothPage {
    /// The radio, the devices and the list nearby.
    #[default]
    List,
    /// «Дополнительно»: the computer, the search, what helps when nothing connects.
    More,
    /// A paired device's page, by its address.
    Device(String),
}

/// How devices without a name show in the list nearby.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unnamed {
    /// Every one a row.
    All,
    /// All under that one row.
    Hide,
    /// Those that look like headphones, speakers, keyboards or mice as
    /// rows; the rest under one row «Ещё N устройств без имени». Last only
    /// for serde: its place is [`Unnamed::ALL`]'s.
    #[default]
    // A newer choice must not discard the other Bluetooth preferences in an older reader (as `TextEffect`).
    #[serde(other)]
    SoundAndInput,
}

impl Unnamed {
    pub const ALL: [Unnamed; 3] = [Unnamed::SoundAndInput, Unnamed::All, Unnamed::Hide];

    /// Whether a device without a name of `kind` is a row of its own.
    pub fn shows(self, kind: nova_system::DeviceKind) -> bool {
        match self {
            Unnamed::SoundAndInput => kind.plays_sound() || kind.takes_input(),
            Unnamed::All => true,
            Unnamed::Hide => false,
        }
    }
}

/// The user's choices for the list nearby, kept in their settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BluetoothPrefs {
    pub unnamed: Unnamed,
    /// The nearest first, by how far they seem; off: in the order found.
    pub near_first: bool,
}

impl Default for BluetoothPrefs {
    fn default() -> Self {
        Self { unnamed: Unnamed::SoundAndInput, near_first: true }
    }
}

impl BluetoothPrefs {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What Bluetooth's own controls do; the system's go as `Action::System`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BluetoothAction {
    /// Opens a page inside the section, or goes back to the list.
    Open(BluetoothPage),
    /// Shows only these kinds nearby.
    Filter(KindGroup),
    /// How devices without a name show (kept).
    Unnamed(Unnamed),
    /// The nearest first, or in the order found (kept).
    NearFirst(bool),
    /// Shows the devices without a name kept under the last row, or hides them.
    More(bool),
    /// The computer's name typed in «Дополнительно» is given to it.
    SaveName,
    /// Pairs with the address typed in «Дополнительно».
    PairAddress,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::DeviceKind;

    #[test]
    fn a_newer_unnamed_choice_keeps_the_other_prefs() {
        // The compositor reads the whole settings file as one: an unknown
        // value here threw the user's every setting away.
        let p: BluetoothPrefs = serde_json::from_str(r#"{"unnamed":"nearby","near_first":false}"#).expect("an older reader keeps the prefs");
        assert_eq!(p.unnamed, Unnamed::SoundAndInput);
        assert!(!p.near_first);
    }

    #[test]
    fn the_page_and_its_choices_cross_the_wire_and_old_models_read() {
        let a = BluetoothAction::Open(BluetoothPage::Device("AA:BB".into()));
        assert_eq!(serde_json::to_string(&a).unwrap(), r#"{"open":{"device":"AA:BB"}}"#);
        let old: BluetoothModel = serde_json::from_str(r#"{"bluetooth":"unknown"}"#).unwrap_or_default();
        assert_eq!((old.page, old.prefs), (BluetoothPage::List, BluetoothPrefs::default()));
        assert!(BluetoothPrefs::default().near_first, "the nearest first, as the mock-up");
    }

    #[test]
    fn devices_without_a_name_show_as_chosen() {
        let shown = |u: Unnamed| [DeviceKind::Headset, DeviceKind::Mouse, DeviceKind::Phone].map(|k| u.shows(k));
        assert_eq!(shown(Unnamed::SoundAndInput), [true, true, false]);
        assert_eq!(shown(Unnamed::All), [true, true, true]);
        assert_eq!(shown(Unnamed::Hide), [false, false, false]);
    }
}
