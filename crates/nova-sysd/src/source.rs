// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A source of one part of the system state: the trait every adapter
//! implements (networkd or NetworkManager for Wi‑Fi, PipeWire for sound, DDC
//! for brightness…), and what it reports.

use nova_system::{Battery, Bluetooth, Brightness, Change, Domain, Draw, Media, Packages, Part, PowerProfile, Sound, SystemState, Wifi};
use std::sync::mpsc::Sender;

/// One part of the state, as a source read it.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Wifi(Part<Wifi>),
    Bluetooth(Part<Bluetooth>),
    Sound(Part<Sound>),
    Brightness(Part<Brightness>),
    Batteries(Part<Vec<Battery>>),
    Profile(Part<PowerProfile>),
    Packages(Part<Packages>),
    Media(Part<Media>),
    Draw(Part<Draw>),
}

impl Update {
    pub fn put(self, state: &mut SystemState) {
        match self {
            Update::Wifi(p) => state.wifi = p,
            Update::Bluetooth(p) => state.bluetooth = p,
            Update::Sound(p) => state.sound = p,
            Update::Brightness(p) => state.brightness = p,
            Update::Batteries(p) => state.batteries = p,
            Update::Profile(p) => state.profile = p,
            Update::Packages(p) => state.packages = p,
            Update::Media(p) => state.media = p,
            Update::Draw(p) => state.draw = p,
        }
    }

    /// The part missing: no source for it on this computer.
    pub fn missing(domain: Domain) -> Update {
        match domain {
            Domain::Wifi => Update::Wifi(Part::Missing),
            Domain::Bluetooth => Update::Bluetooth(Part::Missing),
            Domain::Sound => Update::Sound(Part::Missing),
            Domain::Brightness => Update::Brightness(Part::Missing),
            Domain::Batteries => Update::Batteries(Part::Missing),
            Domain::Profile => Update::Profile(Part::Missing),
            Domain::Packages => Update::Packages(Part::Missing),
            Domain::Media => Update::Media(Part::Missing),
            Domain::Draw => Update::Draw(Part::Missing),
        }
    }
}

/// What a source's thread is asked to do.
#[derive(Debug)]
pub enum Job {
    /// The part may have changed: read it again.
    Poke,
    /// Make change `id`.
    Set(u64, Change),
}

/// Tells a source's thread that its part may have changed.
#[derive(Clone)]
pub struct Poke(pub(crate) Sender<Job>);

impl Poke {
    /// False once the source is gone: the watcher may stop.
    pub fn poke(&self) -> bool {
        self.0.send(Job::Poke).is_ok()
    }
}

/// Tells the service how a change is going while the source still makes it
/// (a removal's progress): the state goes out without waiting for the change.
pub struct Tell(Box<dyn Fn(Update) -> bool + Send>);

impl Tell {
    pub fn new(tell: impl Fn(Update) -> bool + Send + 'static) -> Self {
        Self(Box::new(tell))
    }

    /// False once the service is gone.
    pub fn tell(&self, update: Update) -> bool {
        (self.0)(update)
    }
}

/// One part of the system behind an adapter. Each source runs on a thread of
/// its own, so a source that blocks (D-Bus, a child program, a slow monitor)
/// holds up nothing else.
pub trait Source: Send + 'static {
    fn domain(&self) -> Domain;

    /// Reads the part now; may block.
    fn read(&mut self) -> Update;

    /// Starts whatever tells it the part may have changed (signal
    /// subscriptions, a monitor program), each calling [`Poke::poke`]. A
    /// source that cannot tell starts nothing: it is read once, then after
    /// each change it makes.
    fn watch(&mut self, poke: Poke);

    /// Hands over what tells the progress of a long change; a source whose
    /// changes are quick keeps nothing.
    fn tell(&mut self, _tell: Tell) {}

    /// Makes a change of its domain; may block. `Ok(Some(update))` when the
    /// result is known without reading again (a monitor reads back slowly).
    fn apply(&mut self, change: Change) -> Result<Option<Update>, String>;
}
