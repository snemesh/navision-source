// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Bluetooth through BlueZ: the adapter's power, its devices and the search
//! for new ones from its object tree ([`tree`]), the radio switch from
//! rfkill, and pairing — on a thread of its own, with NovaOS's agent
//! ([`agent`]) answering BlueZ's questions through the pairing state
//! ([`pair`]). While searching it also tells which Apple keyboards are on a
//! cable ([`cable`]): they do not show until unplugged. Connected headsets
//! that speak a protocol of their own (AirPods) tell their charge and noise
//! control through [`headset`]. It also tells when PipeWire cannot carry
//! sound to Bluetooth ([`sound`]). The computer's name, being visible, a
//! device's auto-connect, the search over again and the adapter's reset are
//! [`nova_system::BluetoothSet`]s ([`Bluez::set`]). Without BlueZ there is
//! nothing to connect to, so the part is missing.

mod agent;
mod cable;
mod headset;
mod ident;
mod pair;
mod sound;
mod tree;

use crate::{
    dbus,
    rfkill::{self, Radio},
    source::{Poke, Source, Update},
};
use nova_system::{bluetooth::VISIBLE_SECS, BluetoothSet, Change, Domain, PairStep, Pairing, Part};
use pair::Pairs;
use std::{sync::Arc, time::Duration};
use tree::{Objects, ADAPTER, DEVICE};
use zbus::blocking::Connection;

const BLUEZ: &str = "org.bluez";

pub struct Bluez {
    bus: Option<Connection>,
    pairs: Arc<Pairs>,
    /// The search was asked for: it starts again when the radio comes on.
    discover: bool,
    /// The order devices nearby were found in.
    order: Vec<String>,
    /// The BlueZ the agent is registered with (its unique name).
    agent_for: Option<String>,
    /// Connected headsets' own protocols (AirPods'), open while they are connected.
    headsets: headset::Headsets,
    /// What tells the source to read again; the headsets' threads poke it.
    poke: Option<Poke>,
    /// The adapter was reset: it is powered once BlueZ has it back.
    revive: bool,
}

impl Bluez {
    pub fn new(bus: Option<Connection>) -> Self {
        Self { bus, pairs: Arc::default(), discover: false, order: Vec::new(), agent_for: None, headsets: Default::default(), poke: None, revive: false }
    }

    fn bus(&self) -> Result<&Connection, String> {
        self.bus.as_ref().ok_or_else(|| "no system bus".into())
    }

    fn objects(&self) -> Option<Objects> {
        let bus = self.bus.as_ref()?;
        if !dbus::has_owner(bus, BLUEZ) {
            return None;
        }
        dbus::call(bus, BLUEZ, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &()).ok()
    }

    fn adapter(&self) -> Result<String, String> {
        self.objects().as_ref().and_then(tree::adapter_path).map(|p| p.as_str().to_owned()).ok_or_else(|| "нет адаптера Bluetooth".into())
    }

    /// Powers the first adapter on or off. Right after the radio is switched
    /// on BlueZ may not have the adapter back yet: it is tried for a second.
    fn power(&self, on: bool) -> Result<(), String> {
        let bus = self.bus()?;
        let mut last = String::from("no Bluetooth adapter");
        for _ in 0..10 {
            if let Ok(path) = self.adapter() {
                match dbus::set_prop(bus, BLUEZ, &path, ADAPTER, "Powered", on) {
                    Ok(()) => return Ok(()),
                    Err(err) => last = err,
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(last)
    }

    /// Starts or stops the search. Searching, the computer also takes
    /// pairings devices start themselves. BlueZ stops a search when the
    /// service's connection closes, so it never outlives NovaOS's wish.
    fn search(&self, on: bool) -> Result<(), String> {
        let bus = self.bus()?;
        let adapter = self.adapter()?;
        let _ = dbus::set_prop(bus, BLUEZ, &adapter, ADAPTER, "Pairable", on);
        let method = if on { "StartDiscovery" } else { "StopDiscovery" };
        match dbus::call::<_, ()>(bus, BLUEZ, &adapter, ADAPTER, method, &()) {
            // Already searching, or nothing to stop.
            Err(err) if err.contains("InProgress") || (!on && (err.contains("NotReady") || err.contains("No discovery started"))) => Ok(()),
            other => other,
        }
    }

    /// The agent is BlueZ's, registered again if BlueZ restarted.
    fn agent(&mut self) -> Result<(), String> {
        let bus = self.bus()?;
        let owner = dbus::call::<_, String>(bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetNameOwner", &(BLUEZ,))?;
        if self.agent_for.as_deref() != Some(owner.as_str()) {
            agent::register(bus, &owner, self.pairs.clone())?;
            self.agent_for = Some(owner);
        }
        Ok(())
    }

    /// Pairs with `address`. One the search has not found (typed by its
    /// address) is looked for: it pairs once it shows, or the pairing is
    /// let go — there is no deadline but the user's.
    fn pair(&mut self, address: &str) -> Result<(), String> {
        let objects = self.objects().ok_or("BlueZ не запущен")?;
        let Some(path) = tree::device_path(&objects, address) else {
            self.pairs.look_for(Pairing { address: address.to_owned(), name: address.to_owned(), ..Default::default() });
            return if self.discover { Ok(()) } else { self.search(true) };
        };
        let mut props = dbus::props(self.bus()?, BLUEZ, &path, DEVICE).unwrap_or_default();
        let name = dbus::take::<String>(&mut props, "Alias").unwrap_or_else(|| address.to_owned());
        let (kind, _) = ident::of(&mut props);
        self.agent()?;
        self.pairs.start(&path, Pairing { address: address.to_owned(), name, kind, step: PairStep::Waiting, incoming: false });
        pair::run(self.bus()?.clone(), path, self.pairs.clone())
    }

    /// What the tree says of the pairings it moves on: a device looked for
    /// by its address has shown (it pairs now), one that started pairing
    /// itself is named, or paired.
    fn follow_pairing(&mut self, objects: &Objects) {
        if let Some(address) = self.pairs.looked_for() {
            if tree::device_path(objects, &address).is_some() {
                if let Err(err) = self.pair(&address) {
                    tracing::info!(%err, address, "bluetooth: the device looked for did not pair");
                    // Said once, not tried again on every signal.
                    self.pairs.look_failed(pair::words(&err));
                }
            }
        }
        let Some(path) = self.pairs.path().filter(|p| self.pairs.incoming(p)) else { return };
        let props = objects.iter().find(|(p, _)| p.as_str() == path).and_then(|(_, i)| i.get(DEVICE));
        let Some(props) = props.and_then(|p| p.iter().map(|(k, v)| Some((k.clone(), v.try_clone().ok()?))).collect::<Option<dbus::Props>>()) else {
            // The device is gone from the tree: nothing left to pair.
            self.pairs.dismiss();
            return;
        };
        let mut props = props;
        let address = dbus::take::<String>(&mut props, "Address").unwrap_or_default();
        let name = dbus::take::<String>(&mut props, "Alias").unwrap_or_else(|| address.clone());
        let paired = dbus::take::<bool>(&mut props, "Paired") == Some(true);
        let (kind, _) = ident::of(&mut props);
        if paired {
            // Paired from its side: it may connect by itself, as one paired from here.
            if let Ok(bus) = self.bus() {
                let _ = dbus::set_prop(bus, BLUEZ, &path, DEVICE, "Trusted", true);
            }
        }
        self.pairs.found_incoming(&path, &address, &name, kind, paired);
    }

    /// The computer's name and visibility, a device's auto-connect, the
    /// search over again, the adapter switched off and on.
    fn set(&mut self, set: BluetoothSet) -> Result<(), String> {
        let bus = self.bus()?.clone();
        match set {
            BluetoothSet::Name(name) => dbus::set_prop(&bus, BLUEZ, &self.adapter()?, ADAPTER, "Alias", name.trim().to_owned()),
            BluetoothSet::Visible(on) => {
                let adapter = self.adapter()?;
                if on {
                    // A device pairing from its side asks NovaOS's agent.
                    self.agent()?;
                    dbus::set_prop(&bus, BLUEZ, &adapter, ADAPTER, "DiscoverableTimeout", VISIBLE_SECS)?;
                    dbus::set_prop(&bus, BLUEZ, &adapter, ADAPTER, "Pairable", true)?;
                }
                self.pairs.set_door(on);
                dbus::set_prop(&bus, BLUEZ, &adapter, ADAPTER, "Discoverable", on)
            }
            BluetoothSet::AutoConnect { address, on } => {
                let objects = self.objects().ok_or("BlueZ не запущен")?;
                let path = tree::device_path(&objects, &address).ok_or_else(|| format!("нет устройства {address}"))?;
                dbus::set_prop(&bus, BLUEZ, &path, DEVICE, "Trusted", on)
            }
            BluetoothSet::Rescan => {
                self.order.clear();
                let _ = self.search(false);
                self.search(true)
            }
            BluetoothSet::Reset => self.reset(),
        }
    }

    /// Off and on again: BlueZ powers the adapter down, the radio switch
    /// (when there is one) takes the controller down to its reset and back
    /// — what brings back an adapter that stopped answering (#1423) — then
    /// it is powered and searches again if it searched. A controller that
    /// loads its firmware again takes its time: it is powered when BlueZ
    /// has it back ([`Self::revive`]), not after a guessed wait.
    fn reset(&mut self) -> Result<(), String> {
        if let Ok(adapter) = self.adapter() {
            let _ = dbus::set_prop(self.bus()?, BLUEZ, &adapter, ADAPTER, "Powered", false);
        }
        if rfkill::state(Radio::Bluetooth).is_some() {
            rfkill::set(Radio::Bluetooth, false)?;
            rfkill::set(Radio::Bluetooth, true)?;
        }
        self.order.clear();
        self.revive = true;
        self.revive();
        Ok(())
    }

    /// After a reset: the adapter powered (and searching, if it searched)
    /// as soon as BlueZ has it; until then each change BlueZ or the radio
    /// switch tells tries again — nothing waits or polls in between.
    fn revive(&mut self) {
        if !self.revive {
            return;
        }
        let (Ok(bus), Ok(adapter)) = (self.bus().cloned(), self.adapter()) else { return };
        match dbus::set_prop(&bus, BLUEZ, &adapter, ADAPTER, "Powered", true) {
            Ok(()) => {
                self.revive = false;
                tracing::info!("bluetooth: the adapter is back after its reset");
                if self.discover {
                    if let Err(err) = self.search(true) {
                        tracing::info!(%err, "bluetooth: no search after the reset");
                    }
                }
            }
            Err(err) => tracing::debug!(%err, "bluetooth: the adapter is not back yet"),
        }
    }

    /// No to the code, or the pairing let go: BlueZ stops what it does.
    fn let_go(&self) {
        if !self.pairs.answer(false) {
            let failed = self.pairs.snapshot().is_some_and(|p| matches!(p.step, PairStep::Failed { .. }));
            if let (Some(path), Some(bus), false) = (self.pairs.path(), &self.bus, failed) {
                let _ = dbus::call::<_, ()>(bus, BLUEZ, &path, DEVICE, "CancelPairing", &());
            }
        }
        self.pairs.dismiss();
    }

    fn forget(&self, address: &str) -> Result<(), String> {
        let objects = self.objects().ok_or("BlueZ не запущен")?;
        let path = tree::device_path(&objects, address).ok_or_else(|| format!("нет устройства {address}"))?;
        let adapter = tree::adapter_path(&objects).ok_or("нет адаптера Bluetooth")?;
        let device = zbus::zvariant::ObjectPath::try_from(path.as_str()).map_err(|e| e.to_string())?;
        dbus::call::<_, ()>(self.bus()?, BLUEZ, adapter.as_str(), ADAPTER, "RemoveDevice", &(device,))
    }
}

impl Source for Bluez {
    fn domain(&self) -> Domain {
        Domain::Bluetooth
    }

    fn read(&mut self) -> Update {
        self.revive();
        let switch = rfkill::state(Radio::Bluetooth);
        let objects = self.objects();
        if let Some(objects) = &objects {
            self.follow_pairing(objects);
        }
        let Some(read) = objects.and_then(|objects| tree::describe(objects, switch, &mut self.order)) else {
            self.headsets.sync(&[], None);
            return Update::Bluetooth(Part::Missing);
        };
        self.headsets.sync(&read.connected, self.poke.as_ref());
        self.pairs.set_paired(read.paired);
        let mut bluetooth = read.bluetooth;
        // BlueZ turns visibility off by itself after its timeout.
        self.pairs.set_door(bluetooth.discoverable);
        self.headsets.fill(&mut bluetooth.devices);
        bluetooth.pairing = self.pairs.snapshot();
        if bluetooth.discovering {
            bluetooth.cabled = cable::apple_inputs();
        }
        // A look into PipeWire's plugin folders: «Дополнительно» tells it.
        bluetooth.plugin_missing = sound::plugin_missing();
        bluetooth.no_sound = bluetooth.devices.iter().any(|d| d.kind.plays_sound()) && bluetooth.plugin_missing;
        Update::Bluetooth(Part::Ready(bluetooth))
    }

    fn watch(&mut self, poke: Poke) {
        self.poke = Some(poke.clone());
        rfkill::watch(poke.clone());
        self.pairs.watch(poke.clone());
        if let Some(bus) = &self.bus {
            // BlueZ's devices live under /org/bluez; new ones are announced at /.
            dbus::watch(bus, BLUEZ, "/org/bluez", &poke);
            if let Ok(rule) = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface("org.freedesktop.DBus.ObjectManager")
                .and_then(|b| b.path("/"))
                .map(|b| b.build())
            {
                dbus::watch_rule(bus, rule, poke, "bluez objects");
            }
        }
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        match change {
            Change::Bluetooth(true) => {
                // A soft-blocked radio has to be let go first; no rfkill is fine.
                if rfkill::state(Radio::Bluetooth).is_some_and(|s| s.soft) {
                    rfkill::set(Radio::Bluetooth, true)?;
                }
                self.power(true)?;
                if self.discover {
                    self.search(true)?;
                }
                Ok(None)
            }
            Change::Bluetooth(false) => self.power(false).map(|()| None),
            Change::Device { address, connect } => {
                let bus = self.bus()?;
                let objects = self.objects().ok_or("BlueZ не запущен")?;
                let path = tree::device_path(&objects, &address).ok_or_else(|| format!("нет устройства {address}"))?;
                let method = if connect { "Connect" } else { "Disconnect" };
                dbus::call::<_, ()>(bus, BLUEZ, &path, DEVICE, method, &()).map(|()| None).map_err(|e| pair::words(&e))
            }
            Change::Discover(on) => {
                self.discover = on;
                if !on && self.pairs.looked_for().is_some() {
                    // The search ends: the device typed by its address was not found.
                    self.pairs.dismiss();
                }
                let bus = self.bus()?;
                let powered = self.adapter().ok().and_then(|a| dbus::props(bus, BLUEZ, &a, ADAPTER).ok()).and_then(|mut p| dbus::take::<bool>(&mut p, "Powered"));
                if on && powered != Some(true) {
                    // Remembered: it starts with the radio.
                    return Ok(None);
                }
                self.search(on).map(|()| None)
            }
            Change::Pair { address } => self.pair(&address).map(|()| None),
            Change::Confirm(true) => {
                self.pairs.answer(true);
                Ok(None)
            }
            Change::Confirm(false) => {
                self.let_go();
                Ok(None)
            }
            Change::Forget { address } => self.forget(&address).map(|()| None),
            // The headset tells back once made, and that pokes a read.
            Change::Headset { address, set } => self.headsets.set(&address, set).map(|()| None),
            Change::BluetoothSet(set) => self.set(set).map(|()| None).map_err(|e| pair::words(&e)),
            other => Err(format!("{other:?} is not Bluetooth's")),
        }
    }
}
