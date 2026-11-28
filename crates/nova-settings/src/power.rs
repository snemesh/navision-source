// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Питание, as data: the power profile the control centre
//! switches, what the computer draws from the mains and the batteries of the
//! computer and its devices. The profile's control is the shared
//! `SettingsAction::System`; the page asks for nothing of its own.

use nova_system::{Battery, PowerProfile};
use serde::{Deserialize, Serialize};

/// How much is known of a part of Питание: what `nova_system::Part` says,
/// without its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Known {
    /// Not heard yet: the service has just started.
    #[default]
    Unknown,
    /// This computer has nothing for it (no power-profiles-daemon, no meter
    /// the user may read).
    Missing,
    Ready,
}

impl Known {
    pub fn of<T>(p: &nova_system::Part<T>) -> Self {
        match p {
            nova_system::Part::Unknown => Known::Unknown,
            nova_system::Part::Missing => Known::Missing,
            nova_system::Part::Ready(_) => Known::Ready,
        }
    }
}

/// What Питание shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerModel {
    /// The profile power-profiles-daemon has; none: no daemon (or not heard yet).
    pub profile: Option<PowerProfile>,
    /// Whether the profile is known, missing or not heard yet.
    pub profiles: Known,
    /// The meter (RAPL): whether there is one the user may read.
    pub meter: Known,
    /// Watts the processor with its graphics draws; none until the meter has
    /// read twice.
    pub watts: Option<u32>,
    /// The batteries: the computer's own (`system`) first, then its devices'.
    pub batteries: Vec<Battery>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_without_fields_has_no_profile() {
        assert_eq!(serde_json::from_str::<PowerModel>("{}").unwrap(), PowerModel::default());
        let m = PowerModel { profile: Some(PowerProfile::Saver), profiles: Known::Ready, watts: Some(38), ..Default::default() };
        assert_eq!(serde_json::from_str::<PowerModel>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
        assert_eq!(serde_json::from_str::<PowerModel>(r#"{"profile":"balanced"}"#).unwrap().profiles, Known::Unknown, "an old model");
    }

    #[test]
    fn known_follows_the_part() {
        assert_eq!(Known::of(&nova_system::Part::<u8>::Unknown), Known::Unknown);
        assert_eq!(Known::of(&nova_system::Part::<u8>::Missing), Known::Missing);
        assert_eq!(Known::of(&nova_system::Part::Ready(1)), Known::Ready);
    }
}
