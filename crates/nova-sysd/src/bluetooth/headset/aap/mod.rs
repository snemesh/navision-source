// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! AirPods (and Beats that speak it) over Apple's accessory protocol: an
//! L2CAP channel to PSM 0x1001 held while the headset is connected and the
//! service lives. A thread of its own connects, says hello, asks for
//! notifications and then sleeps in `recv`: the AirPods tell every change by
//! themselves, nothing is polled. Each change pokes the Bluetooth source.

mod packet;

use super::{l2cap::Channel, Connected, Features};
use crate::source::Poke;
use nova_system::{Headset, HeadsetSet};
use packet::{Packet, Reading};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

/// The service AirPods announce for their protocol (BlueZ's `UUIDs`).
const UUID: &str = "74ec2172-0bad-4d01-8f77-997b2be0722a";
const PSM: u16 = 0x1001;
/// The longest packet heard is the device info, about 330 bytes.
const PACKET: usize = 2048;

/// Opens the protocol for a connected device that announces it.
pub fn open(device: &Connected, poke: &Poke) -> Option<Box<dyn Features>> {
    if !device.uuids.iter().any(|u| u.eq_ignore_ascii_case(UUID)) {
        return None;
    }
    let channel = match Channel::new() {
        Ok(c) => Arc::new(c),
        Err(err) => {
            tracing::warn!(%err, "headset: no L2CAP socket");
            return None;
        }
    };
    let shared = Arc::new(Shared { reading: Mutex::default(), ready: AtomicBool::new(false), closed: AtomicBool::new(false) });
    let (address, poke, chan, sh) = (device.address.clone(), poke.clone(), channel.clone(), shared.clone());
    if let Err(err) = nova_panic::spawn("airpods", move || talk(&address, &chan, &sh, &poke)) {
        tracing::warn!(%err, "headset: no thread for AirPods");
        return None;
    }
    Some(Box::new(AirPods { channel, shared }))
}

struct Shared {
    reading: Mutex<Reading>,
    /// The hello was answered: changes may be sent.
    ready: AtomicBool,
    /// The channel closed (or never opened).
    closed: AtomicBool,
}

struct AirPods {
    channel: Arc<Channel>,
    shared: Arc<Shared>,
}

impl Features for AirPods {
    fn headset(&self) -> Option<Headset> {
        // A closed channel tells nothing more: what it said may be stale.
        if self.shared.closed.load(Ordering::Acquire) {
            return None;
        }
        self.shared.reading.lock().ok()?.headset()
    }

    fn set(&mut self, set: HeadsetSet) -> Result<(), String> {
        if self.shared.closed.load(Ordering::Acquire) || !self.shared.ready.load(Ordering::Acquire) {
            return Err("Наушники ещё не на связи: подождите секунду или подключите их заново".into());
        }
        let packet = packet::set(set).ok_or("неизвестный режим")?;
        self.channel.send(&packet).map_err(|err| {
            tracing::warn!(%err, ?set, "headset: a change was not sent");
            format!("Наушники не приняли изменение: {err}")
        })
    }
}

impl Drop for AirPods {
    /// The device went away or the service ends: the thread's `recv` returns.
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
        self.channel.shut();
    }
}

/// The thread: connect, hello, then whatever the AirPods tell until the
/// channel closes.
fn talk(address: &str, channel: &Channel, shared: &Shared, poke: &Poke) {
    let done = |why: &str| {
        shared.closed.store(true, Ordering::Release);
        tracing::info!(address, why, "headset: AirPods channel closed");
        poke.poke();
    };
    if let Err(err) = channel.connect(address, PSM).and_then(|()| channel.send(&packet::HANDSHAKE)) {
        return done(&err.to_string());
    }
    let mut buf = vec![0u8; PACKET];
    loop {
        let n = match channel.recv(&mut buf) {
            Ok(0) => return done("closed by the device"),
            Ok(n) => n,
            Err(err) => return done(&err.to_string()),
        };
        if shared.closed.load(Ordering::Acquire) {
            return;
        }
        match packet::parse(&buf[..n]) {
            Packet::Hello => {
                for p in [&packet::FEATURES[..], &packet::NOTIFY[..]] {
                    if let Err(err) = channel.send(p) {
                        return done(&err.to_string());
                    }
                }
                shared.ready.store(true, Ordering::Release);
                tracing::info!(address, "headset: AirPods channel open");
            }
            p => {
                let changed = shared.reading.lock().map(|mut r| r.take(p)).unwrap_or(false);
                if changed && !poke.poke() {
                    return;
                }
            }
        }
    }
}
