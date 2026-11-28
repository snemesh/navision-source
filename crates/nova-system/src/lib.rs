// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system as NovaOS's control centre sees it: Wi‑Fi (with joining), Bluetooth (with pairing), sound,
//! brightness, batteries and what the computer draws, the media player, and programs being removed. D-Bus, PipeWire, DDC
//! and package managers run in the `nova-sysd` service, a process of its
//! own, started only while the control centre (or an agent) wants the state
//! or a removal is under way, so that a stall there cannot hold up a frame and
//! the compositor links none of it. This crate is what both sides share: the
//! state ([`state`]), the protocol ([`wire`]) and the compositor's end of it
//! ([`link`], with [`mirror`] showing changes before they are made).

pub mod audio_input;
pub mod bluetooth;
pub mod headset;
pub mod link;
pub mod media;
pub mod mirror;
pub mod packages;
pub mod sound;
pub mod state;
pub mod wifi;
pub mod wire;

pub use audio_input::{AudioInput, InputKind};
pub use link::{Event, Link, Watch};
pub use nova_child::Program;
pub use packages::{Origin, Package, Packages, Removal};
pub use state::{Battery, BatteryKind, Bluetooth, BluetoothSet, Brightness, Change, Charge, Device, DeviceKind, Distance, Domain, Draw, KindGroup, Nameless, PairStep, Pairing, FocusMode, JoinStep, Joining, KnownNetwork, Media, Network, Part, Playback, Passphrase, PowerProfile, Security, Sound, SystemState, Wifi};
pub use headset::{Cell, Headset, HeadsetSet, MicSide, NoiseMode, Wear};
pub use sound::{AudioOutput, OutputKind, PlayStream};
