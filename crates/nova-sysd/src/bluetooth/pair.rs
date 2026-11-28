// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pairing under way, shared by the three who move it on: the source
//! (the user's answers), the agent object (BlueZ's questions) and the
//! pairing's own thread, which waits in `Pair` and then trusts and
//! connects the device. Each change pokes the source, so the state shows it.
//! While the computer is visible a device may start a pairing itself: it is
//! taken in ([`Pairs::adopt`]) and the user asked as for any other. A device
//! typed by its address that the search has not found yet waits as a
//! pairing without a path ([`Pairs::look_for`]).

use crate::{dbus, source::Poke};
use nova_system::{DeviceKind, PairStep, Pairing};
use std::{
    io::Read,
    sync::{Arc, Mutex},
};
use zbus::blocking::Connection;

const BLUEZ: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";

#[derive(Default)]
struct Inner {
    pairing: Option<Pairing>,
    /// The device's object path, as BlueZ's questions name it.
    path: Option<String>,
    /// The agent waits for the user's yes or no to a code.
    reply: Option<async_channel::Sender<bool>>,
    /// Object paths of paired devices: they may use their services.
    paired: Vec<String>,
    /// The computer is visible: a device may start a pairing.
    door: bool,
    poke: Option<Poke>,
}

/// The pairing, behind a lock no one holds for long.
#[derive(Default)]
pub struct Pairs(Mutex<Inner>);

impl Pairs {
    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut inner)
    }

    /// Changes the pairing and pokes the source to show it.
    fn change<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let (r, poke) = self.with(|i| (f(i), i.poke.clone()));
        if let Some(poke) = poke {
            poke.poke();
        }
        r
    }

    pub fn watch(&self, poke: Poke) {
        self.with(|i| i.poke = Some(poke));
    }

    pub fn snapshot(&self) -> Option<Pairing> {
        self.with(|i| i.pairing.clone())
    }

    pub fn set_paired(&self, paired: Vec<String>) {
        self.with(|i| i.paired = paired);
    }

    pub fn path(&self) -> Option<String> {
        self.with(|i| i.path.clone())
    }

    /// Pairing with the device at `path` starts; one before it is let go.
    pub fn start(&self, path: &str, pairing: Pairing) {
        self.change(|i| {
            i.reply = None;
            i.path = Some(path.to_owned());
            i.pairing = Some(pairing);
        });
    }

    /// Pairing with a device not found yet, typed by its address: it waits
    /// for the search, without a path, until found or let go.
    pub fn look_for(&self, pairing: Pairing) {
        self.change(|i| {
            i.reply = None;
            i.path = None;
            i.pairing = Some(pairing);
        });
    }

    /// The device looked for by its address was found but did not pair:
    /// the reason shows, and it is not looked for any more.
    pub fn look_failed(&self, reason: String) {
        self.change(|i| {
            if let Some(p) = i.pairing.as_mut().filter(|_| i.path.is_none()) {
                p.step = PairStep::Failed { reason };
            }
        });
    }

    /// The device looked for by its address, if one is.
    pub fn looked_for(&self) -> Option<String> {
        self.with(|i| i.pairing.as_ref().filter(|p| i.path.is_none() && !p.incoming && p.step == PairStep::Waiting).map(|p| p.address.clone()))
    }

    /// Whether devices may start a pairing: the computer is visible.
    pub fn set_door(&self, open: bool) {
        self.with(|i| i.door = open);
    }

    /// A device the computer is not pairing asks BlueZ to pair: taken in
    /// while the computer is visible and no other pairing is under way,
    /// to be asked about. Its kind, if taken.
    pub fn adopt(&self, path: &str) -> Option<DeviceKind> {
        self.change(|i| {
            if !i.door || i.pairing.is_some() {
                return None;
            }
            i.path = Some(path.to_owned());
            i.pairing = Some(Pairing { incoming: true, ..Pairing::default() });
            Some(DeviceKind::Other)
        })
    }

    /// The pairing of `path` was started by the device.
    pub fn incoming(&self, path: &str) -> bool {
        self.with(|i| i.path.as_deref() == Some(path) && i.pairing.as_ref().is_some_and(|p| p.incoming))
    }

    /// The device that started a pairing, as the tree tells it: its
    /// address, name and kind, once known. `paired` ends the pairing.
    pub fn found_incoming(&self, path: &str, address: &str, name: &str, kind: DeviceKind, paired: bool) {
        self.change(|i| {
            if i.path.as_deref() != Some(path) {
                return;
            }
            let Some(p) = i.pairing.as_mut().filter(|p| p.incoming) else { return };
            (p.address, p.name, p.kind) = (address.to_owned(), name.to_owned(), kind);
            if paired && !matches!(p.step, PairStep::Confirm { .. }) {
                i.pairing = None;
                i.path = None;
                i.reply = None;
            }
        });
    }

    /// The device at `path` is the one being paired: its kind, if so.
    pub fn ours(&self, path: &str) -> Option<DeviceKind> {
        self.with(|i| i.pairing.as_ref().filter(|_| i.path.as_deref() == Some(path)).map(|p| p.kind))
    }

    /// The device at `path` is paired, or being paired.
    pub fn known(&self, path: &str) -> bool {
        self.with(|i| i.paired.iter().any(|p| p == path) || i.path.as_deref() == Some(path))
    }

    /// The pairing of `path` is at `step`, unless it was let go.
    pub fn step(&self, path: &str, step: PairStep) {
        self.change(|i| {
            if i.path.as_deref() == Some(path) {
                if let Some(p) = &mut i.pairing {
                    p.step = step;
                }
            }
        });
    }

    /// Shows `code` and waits for the user; `None` when `path` is not ours.
    pub fn ask(&self, path: &str, code: String) -> Option<async_channel::Receiver<bool>> {
        self.change(|i| {
            let pairing = i.pairing.as_mut().filter(|_| i.path.as_deref() == Some(path))?;
            pairing.step = PairStep::Confirm { code };
            let (tx, rx) = async_channel::bounded(1);
            i.reply = Some(tx);
            Some(rx)
        })
    }

    /// The user's answer to a code; false when none was asked.
    pub fn answer(&self, yes: bool) -> bool {
        self.change(|i| {
            let Some(reply) = i.reply.take() else { return false };
            if yes {
                if let Some(p) = &mut i.pairing {
                    p.step = PairStep::Waiting;
                }
            }
            reply.try_send(yes).is_ok()
        })
    }

    /// BlueZ gave up a question (it timed out): the agent's wait ends. A
    /// pairing the device started has nothing more to wait for: it failed.
    pub fn cancelled(&self) {
        self.change(|i| {
            i.reply = None;
            if let Some(p) = i.pairing.as_mut().filter(|p| p.incoming) {
                p.step = PairStep::Failed { reason: "Устройство прервало сопряжение".into() };
                return;
            }
            if let Some(p) = i.pairing.as_mut().filter(|p| p.step != PairStep::Waiting && !matches!(p.step, PairStep::Failed { .. })) {
                p.step = PairStep::Waiting;
            }
        });
    }

    /// The user let the pairing go: whatever comes back from it is ignored.
    pub fn dismiss(&self) {
        self.change(|i| *i = Inner { paired: std::mem::take(&mut i.paired), poke: i.poke.take(), door: i.door, ..Inner::default() });
    }

    /// The pairing of `path` is over: gone when it worked, a reason when not.
    pub(super) fn finish(&self, path: &str, result: Result<(), String>) {
        self.change(|i| {
            if i.path.as_deref() != Some(path) || i.pairing.is_none() {
                return;
            }
            i.reply = None;
            match result {
                Ok(()) => {
                    i.pairing = None;
                    i.path = None;
                }
                Err(reason) => {
                    if let Some(p) = &mut i.pairing {
                        p.step = PairStep::Failed { reason };
                    }
                }
            }
        });
    }
}

/// Pairs with the device at `path` on a thread of its own: `Pair` waits for
/// the device and the user, then the device is trusted (it may connect by
/// itself from now on) and connected.
pub fn run(bus: Connection, path: String, pairs: Arc<Pairs>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("bluetooth pairing".into())
        .spawn(move || {
            let paired = match dbus::call::<_, ()>(&bus, BLUEZ, &path, DEVICE, "Pair", &()) {
                Err(err) if !err.contains("AlreadyExists") => Err(err),
                _ => Ok(()),
            };
            let result = paired.and_then(|()| {
                dbus::set_prop(&bus, BLUEZ, &path, DEVICE, "Trusted", true)?;
                // An input device often connects by itself once paired.
                if let Err(err) = dbus::call::<_, ()>(&bus, BLUEZ, &path, DEVICE, "Connect", &()) {
                    if !err.contains("AlreadyConnected") && !err.contains("InProgress") {
                        tracing::info!(%err, path, "paired, but not connected");
                    }
                }
                Ok(())
            });
            if let Err(err) = &result {
                tracing::info!(%err, path, "pairing failed");
            }
            pairs.finish(&path, result.map_err(|e| words(&e)));
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// A BlueZ error in words for the user.
pub fn words(err: &str) -> String {
    let says = |name: &str| err.contains(name);
    if says("AuthenticationFailed") {
        "Код не подошёл. Попробуйте ещё раз".into()
    } else if says("AuthenticationRejected") {
        "Устройство отказалось от сопряжения".into()
    } else if says("AuthenticationCanceled") {
        "Сопряжение отменено".into()
    } else if says("AuthenticationTimeout") || says("ConnectionAttemptFailed") || says("Page Timeout") || says("NoReply") || says("Timeout") {
        "Устройство не ответило. Проверьте, что оно включено и ждёт сопряжения".into()
    } else if says("NotReady") {
        "Bluetooth выключен".into()
    } else if says("InProgress") {
        "Сопряжение уже идёт".into()
    } else {
        format!("Не получилось: {}", err.rsplit(": ").next().unwrap_or(err))
    }
}

/// A six-digit code to type on a keyboard, from the kernel's randomness.
pub fn code() -> String {
    let mut bytes = [0u8; 4];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    let n = match read {
        Ok(()) => u32::from_le_bytes(bytes),
        // Not secret, only unguessable enough for a minute: the clock will do.
        Err(_) => std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos()),
    };
    format!("{:06}", n % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyboard() -> Pairing {
        Pairing { address: "AA".into(), name: "Magic Keyboard".into(), kind: DeviceKind::Keyboard, step: PairStep::Waiting, incoming: false }
    }

    #[test]
    fn a_device_pairs_from_its_side_only_while_the_computer_is_visible() {
        let pairs = Pairs::default();
        assert_eq!(pairs.adopt("/dev_PH"), None, "hidden: nobody is taken in");
        pairs.set_door(true);
        assert_eq!(pairs.adopt("/dev_PH"), Some(DeviceKind::Other));
        assert!(pairs.incoming("/dev_PH") && pairs.ours("/dev_PH").is_some());
        assert_eq!(pairs.adopt("/dev_XX"), None, "one pairing at a time");
        pairs.found_incoming("/dev_PH", "AA:BB", "iPhone", DeviceKind::Phone, false);
        let rx = pairs.ask("/dev_PH", "112233".into()).unwrap();
        let p = pairs.snapshot().unwrap();
        assert_eq!((p.name.as_str(), p.kind, p.incoming), ("iPhone", DeviceKind::Phone, true));
        pairs.found_incoming("/dev_PH", "AA:BB", "iPhone", DeviceKind::Phone, true);
        assert!(pairs.snapshot().is_some(), "paired already, but the user has not said yes");
        assert!(pairs.answer(true));
        assert_eq!(rx.try_recv(), Ok(true));
        pairs.found_incoming("/dev_PH", "AA:BB", "iPhone", DeviceKind::Phone, true);
        assert_eq!(pairs.snapshot(), None, "paired: over");
        pairs.adopt("/dev_PH");
        pairs.cancelled();
        assert!(matches!(pairs.snapshot().unwrap().step, PairStep::Failed { .. }), "the device gave up");
        pairs.dismiss();
        assert!(pairs.adopt("/dev_PH").is_some(), "the door stays open after a dismissal");
    }

    #[test]
    fn a_device_typed_by_address_waits_for_the_search() {
        let pairs = Pairs::default();
        pairs.look_for(Pairing { address: "AA:BB".into(), name: "AA:BB".into(), ..Default::default() });
        assert_eq!(pairs.looked_for().as_deref(), Some("AA:BB"));
        pairs.start("/dev_AA_BB", keyboard());
        assert_eq!(pairs.looked_for(), None, "found: paired as any other");
        pairs.look_for(Pairing { address: "CC:DD".into(), name: "CC:DD".into(), ..Default::default() });
        pairs.look_failed("Bluetooth выключен".into());
        assert_eq!(pairs.looked_for(), None, "a failure is said once, not tried again");
    }

    #[test]
    fn a_code_is_asked_answered_and_the_pairing_ends() {
        let pairs = Pairs::default();
        pairs.start("/dev_AA", keyboard());
        assert_eq!(pairs.ours("/dev_AA"), Some(DeviceKind::Keyboard));
        assert!(pairs.ask("/dev_BB", "1".into()).is_none(), "not ours");
        let rx = pairs.ask("/dev_AA", "123456".into()).unwrap();
        assert_eq!(pairs.snapshot().unwrap().step, PairStep::Confirm { code: "123456".into() });
        assert!(pairs.answer(true));
        assert_eq!(rx.try_recv(), Ok(true));
        assert_eq!(pairs.snapshot().unwrap().step, PairStep::Waiting);
        assert!(!pairs.answer(true), "nothing asked any more");
        pairs.finish("/dev_AA", Ok(()));
        assert_eq!(pairs.snapshot(), None);
    }

    #[test]
    fn a_failure_stays_until_dismissed_and_a_dismissed_pairing_stays_gone() {
        let pairs = Pairs::default();
        pairs.set_paired(vec!["/dev_01".into()]);
        pairs.start("/dev_AA", keyboard());
        pairs.step("/dev_AA", PairStep::Type { code: "024680".into(), typed: 3 });
        pairs.finish("/dev_AA", Err("Код не подошёл".into()));
        assert_eq!(pairs.snapshot().unwrap().step, PairStep::Failed { reason: "Код не подошёл".into() });
        pairs.dismiss();
        assert_eq!(pairs.snapshot(), None);
        assert!(pairs.known("/dev_01"), "paired devices outlive a pairing");
        pairs.start("/dev_AA", keyboard());
        pairs.dismiss();
        pairs.finish("/dev_AA", Err("Сопряжение отменено".into()));
        assert_eq!(pairs.snapshot(), None, "what comes back after a cancel is not shown");
    }

    #[test]
    fn errors_in_words_and_codes_of_six_digits() {
        assert_eq!(words("org.bluez.Error.AuthenticationFailed: Authentication Failed"), "Код не подошёл. Попробуйте ещё раз");
        assert!(words("org.bluez.Error.ConnectionAttemptFailed: Page Timeout").starts_with("Устройство не ответило"));
        assert_eq!(words("org.bluez.Error.Failed: Input/output error"), "Не получилось: Input/output error");
        let c = code();
        assert!(c.len() == 6 && c.chars().all(|ch| ch.is_ascii_digit()), "{c}");
    }
}
