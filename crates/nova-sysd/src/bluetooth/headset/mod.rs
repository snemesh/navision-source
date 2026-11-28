// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A headset's own features beside its sound — charge of each bud and the
//! case, noise control, switches — behind [`Features`], one adapter per
//! protocol ([`aap`] for AirPods). [`Headsets`] opens an adapter for each
//! connected device that speaks one, and drops it when the device goes or
//! the service ends: nothing is held for a headset that is not there.

mod aap;
mod l2cap;

use crate::source::Poke;
use nova_system::{Device, Headset, HeadsetSet};
use std::collections::HashMap;

/// A connected device as BlueZ tells it: enough to pick an adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connected {
    pub address: String,
    /// The services it announces.
    pub uuids: Vec<String>,
}

/// One headset's protocol, open while it is connected.
pub trait Features: Send {
    /// What it told so far; `None` before it told anything.
    fn headset(&self) -> Option<Headset>;
    /// Asks it to set a feature; it tells back once made.
    fn set(&mut self, set: HeadsetSet) -> Result<(), String>;
}

/// Each adapter: opens itself for a device that speaks its protocol.
type Open = fn(&Connected, &Poke) -> Option<Box<dyn Features>>;
const ADAPTERS: &[Open] = &[aap::open];

/// The adapters open now, by address.
#[derive(Default)]
pub struct Headsets {
    open: HashMap<String, Option<Box<dyn Features>>>,
}

impl Headsets {
    /// Opens adapters for newly connected devices and drops those of devices
    /// gone. A device tried once is not tried again until it reconnects:
    /// a headset that does not answer is not knocked on at every change.
    pub fn sync(&mut self, connected: &[Connected], poke: Option<&Poke>) {
        self.open.retain(|address, _| connected.iter().any(|c| c.address == *address));
        let Some(poke) = poke else { return };
        for c in connected {
            if !self.open.contains_key(&c.address) {
                let adapter = ADAPTERS.iter().find_map(|open| open(c, poke));
                self.open.insert(c.address.clone(), adapter);
            }
        }
    }

    /// Puts what each headset told into its device.
    pub fn fill(&self, devices: &mut [Device]) {
        for d in devices.iter_mut().filter(|d| d.connected) {
            d.headset = self.open.get(&d.address).and_then(|a| a.as_ref()).and_then(|a| a.headset());
        }
    }

    pub fn set(&mut self, address: &str, set: HeadsetSet) -> Result<(), String> {
        let adapter = self.open.get_mut(address).and_then(|a| a.as_mut()).ok_or("Эти наушники не сообщают о своих функциях")?;
        if !adapter.headset().is_some_and(|h| h.offers(set)) {
            return Err("Наушники не сообщали о такой функции".into());
        }
        adapter.set(set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::NoiseMode;
    use std::sync::{Arc, Mutex};

    struct Told(Arc<Mutex<Vec<HeadsetSet>>>);

    impl Features for Told {
        fn headset(&self) -> Option<Headset> {
            Some(Headset { noise: Some(NoiseMode::Cancel), modes: vec![NoiseMode::Cancel, NoiseMode::Transparency], ..Default::default() })
        }
        fn set(&mut self, set: HeadsetSet) -> Result<(), String> {
            self.0.lock().unwrap().push(set);
            Ok(())
        }
    }

    #[test]
    fn features_go_to_their_device_and_only_offered_ones_are_asked() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut h = Headsets::default();
        h.open.insert("AA".into(), Some(Box::new(Told(asked.clone()))));
        h.open.insert("BB".into(), None);
        let dev = |a: &str, connected| Device { address: a.into(), connected, ..Default::default() };
        let mut devices = [dev("AA", true), dev("BB", true), dev("CC", false)];
        h.fill(&mut devices);
        assert_eq!(devices.iter().map(|d| d.headset.is_some()).collect::<Vec<_>>(), [true, false, false]);
        assert!(h.set("AA", HeadsetSet::Noise(NoiseMode::Transparency)).is_ok());
        assert!(h.set("AA", HeadsetSet::Noise(NoiseMode::Adaptive)).is_err(), "not offered");
        assert!(h.set("AA", HeadsetSet::Conversation(true)).is_err(), "not told");
        assert!(h.set("BB", HeadsetSet::Conversation(true)).is_err(), "speaks no protocol");
        assert_eq!(*asked.lock().unwrap(), [HeadsetSet::Noise(NoiseMode::Transparency)]);
        h.sync(&[Connected { address: "BB".into(), uuids: Vec::new() }], None);
        assert_eq!(h.open.len(), 1, "the gone device's adapter is dropped, the tried one kept");
    }
}
