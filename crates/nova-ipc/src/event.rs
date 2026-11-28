// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the compositor pushes to subscribed clients when windows or
//! workspaces change, or the voice speaks; and what it pushes to the client
//! that listens to the user ([`Event::Heard`], [`Event::Hearing`],
//! [`Event::Voice`], [`Event::Level`], [`Event::Listening`]).

use crate::{ListenState, SpeechEnd, WindowInfo};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A window appeared; an app's window once it has committed its first
    /// state, so its title and app id are known.
    WindowOpened { window: WindowInfo },
    WindowClosed { id: u64 },
    /// Keyboard focus moved; `None` when no window has it (an empty workspace).
    WindowFocused { id: Option<u64> },
    WindowTitleChanged { id: u64, title: String },
    /// A window went to another workspace.
    WindowMoved { id: u64, workspace: usize },
    WorkspaceSwitched { workspace: usize },
    /// Speech `utterance` ([`crate::Message::Speech`]) is heard now.
    SpeechStarted { utterance: u64 },
    /// Speech `utterance` is over: read to the end, stopped or cut off.
    SpeechEnded {
        utterance: u64,
        #[serde(default)]
        reason: SpeechEnd,
    },
    /// Speech `utterance` paused, or was stopped, with `chars` characters of
    /// its text heard (all the text given to it, counted from its start):
    /// as its voice says where each character sounds, else reckoned at the
    /// voice's pace (`exact` false: a guess to hedge). For a stopped one
    /// it comes after its [`Event::SpeechEnded`].
    SpeechHeard {
        utterance: u64,
        chars: u32,
        #[serde(default)]
        exact: bool,
    },
    /// Speech `utterance` could not be read; why, in words for the user.
    SpeechFailed { utterance: u64, reason: String },
    /// A phrase the user said in a conversation (to the listening client
    /// only, subscribed or not).
    Heard { text: String },
    /// The phrase being said now, not finished yet (to the listening client
    /// only): `text` is all of it so far, `tail` its end that may still
    /// change. The client tells the user talking over speech by it.
    Hearing {
        text: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        tail: String,
    },
    /// A voice began (`on`) or ended on the conversation's microphone, as a
    /// voice activity detector hears it, words or not (to the listening
    /// client only). With the echo cancelled it is the user's: the client
    /// stops its speech by it at once.
    Voice { on: bool },
    /// The user's own voice began (`on`) or ended over what the speakers
    /// play, as the voice service's double-talk detector tells it from what
    /// the echo canceller left of them (to the listening client only). The
    /// client stops its speech by it at once; it ends a second and a half
    /// after the voice, its words heard by then.
    Near { on: bool },
    /// How loud the conversation's microphone is, 0–1 (to the listening
    /// client only, a few times a second while it listens).
    Level { level: f32 },
    /// The conversation's microphone changed (to the listening client and
    /// subscribers): `echo` says whether the speakers are taken out of it
    /// (`cancelled`, or `text_only` when they cannot be); `reason` why it
    /// stopped by itself.
    Listening {
        state: ListenState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        echo: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The model of the Settings section the client watches changed (to
    /// that client only, [`crate::Request::SettingsModel`] with `watch`).
    SettingsChanged { model: Box<crate::SectionModel> },
    /// The installed programs or a removal changed (to subscribers):
    /// [`crate::Request::AppList`] lists them as they are now.
    AppsChanged,
    /// An event of a newer compositor.
    #[serde(other)]
    Unknown,
}
