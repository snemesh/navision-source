// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голосовой ввод: dictation, its key and timing, the engine
//! that hears, the Soniox key and the dictionary.

use crate::Field;
use serde::{Deserialize, Serialize};

/// What Голосовой ввод shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct VoiceModel {
    pub enabled: bool,
    /// A Soniox key is saved; it is being typed, with something in it; the
    /// keyring is at work.
    pub configured: bool,
    pub editing: bool,
    pub has_input: bool,
    pub busy: bool,
    pub status: String,
    /// Caption of the dictation key, e.g. «Правый ⌘».
    pub trigger_label: String,
    /// Waiting for a key press to assign as the dictation key.
    pub capturing: bool,
    pub hands_free: bool,
    pub hold_ms: u32,
    pub pause_s: u32,
    /// The engines that may hear dictation, by name; the chosen one (whose
    /// key the section shows) and its line.
    pub engines: Vec<String>,
    pub engine: usize,
    pub engine_note: String,
    /// «Словарь», a row here and a page over the section when open.
    pub dict: DictModel,
}

/// The dictionary as the compositor keeps it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DictModel {
    /// Shown in place of the section.
    pub open: bool,
    /// Each word and how it is heard (spellings joined), oldest first.
    pub rows: Vec<(String, String)>,
    pub word: Field,
    pub heard: Field,
    /// What the last change did, or a hint.
    pub note: String,
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceAction {
    /// The Soniox key: type a new one, paste it, save it, delete it.
    EditKey,
    PasteKey,
    SaveKey,
    DeleteKey,
    /// Start waiting for the next key press to become the dictation key.
    CaptureTrigger,
    /// Hold threshold: index into the hold steps.
    Hold(usize),
    /// Pause before finalizing: index into the pause steps.
    Pause(usize),
    /// The engine that hears: index into [`VoiceModel::engines`].
    Engine(usize),
    /// «Словарь».
    Dict(DictAction),
}

/// What the dictionary's controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DictAction {
    Open,
    Close,
    /// Add the word in the fields.
    Add,
    /// Remove the word at this index of [`DictModel::rows`].
    Remove(usize),
}
