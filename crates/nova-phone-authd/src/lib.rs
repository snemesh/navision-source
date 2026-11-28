// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phone's registration authority: who may register a device with this computer, as pure state behind ports.
//!
//! Plan: docs/phone/b2-production-plan.md, D-A and P4; the automaton and its rules: docs/phone/b2-pairing-automata.md.
//! The production adapters of the ports are here too: [`FileKey`] (the root key), [`DiskRegistry`] (the registry and
//! the producer of the D-C feed) and [`Kernel`] (randomness), over one private directory — `/var/lib/novaos/phone`
//! when installed (docs/phone/b2-authd-adapters.md). The service around them (D-Bus door, polkit question) is
//! installed only with the user's consent.
mod fresh;
mod pairing;
mod pending;
mod ports;
mod registry;
mod root_key;

pub use fresh::Kernel;
pub use pairing::{Activation, Limits, Pairings, Wanted};
pub use pending::Pending;
pub use ports::{Fresh, Known, Registration, Registry, RootKey, View};
pub use registry::{init, open, Clock, DiskRegistry, SystemClock, OWNER_FILE, REGISTRY_FILE};
pub use root_key::{FileKey, KEY_FILE};

#[cfg(test)]
mod pairing_tests;
#[cfg(test)]
mod recovery_tests;
#[cfg(any(test, feature = "testing"))]
#[doc(hidden)]
pub mod testing;
