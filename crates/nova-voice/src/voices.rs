// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The voices a provider offers, as the voice page lists them: built-in
//! ones ([`VoiceInfo`]) and voices made from a recording ([`ClonedVoice`]).

use serde::{Deserialize, Serialize};

/// Where a cloned voice is in its making.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloneStatus {
    /// The provider is working on it.
    #[default]
    Processing,
    /// It reads.
    Ready,
    /// It could not be made ([`ClonedVoice::error`] says why).
    Failed,
}

/// A voice made from a recording of a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClonedVoice {
    /// What [`Voice::voice`](crate::wire::Voice::voice) names it by.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub status: CloneStatus,
    /// Why it failed, for the user.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// One voice a provider reads with, for a picker.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceInfo {
    /// What [`Voice::voice`](crate::wire::Voice::voice) names it by.
    pub id: String,
    /// How it is shown when not its id (`Eve` for `eve`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// `male`, `female`, or empty when the provider does not say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gender: String,
    /// In the engine's words (Soniox describes each voice in English).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Languages it speaks best (`ru`…); empty: any the provider speaks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// The models it reads with; empty: all of the provider's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}

impl VoiceInfo {
    /// What the page shows it as.
    pub fn shown(&self) -> &str {
        if self.name.is_empty() { &self.id } else { &self.name }
    }

    /// It reads with `model` (empty: the provider's default, which all do).
    pub fn reads_with(&self, model: &str) -> bool {
        model.is_empty() || self.models.is_empty() || self.models.iter().any(|m| m == model)
    }
}
