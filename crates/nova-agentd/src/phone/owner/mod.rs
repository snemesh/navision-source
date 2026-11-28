// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Production owner side of the phone contract, behind ports: nothing here holds a key, a registry file or a clock;
//! sockets only as the streams handed to `streams::Sockets`. Built into the daemon with the cargo feature `phone-owner`;
//! it starts only when the user switched phone access on (`start`): docs/phone/b2-owner-adapter.md.
pub(crate) mod admission;
#[cfg(test)]
pub(crate) mod authd_stand;
pub(crate) mod budget;
pub(crate) mod bus;
#[cfg(feature = "phone-owner")]
pub(crate) mod cli;
pub(crate) mod cutoff;
pub(crate) mod delivery;
pub(crate) mod delivery_store;
pub(crate) mod door;
pub(crate) mod feed;
pub(crate) mod frame;
pub(crate) mod gate;
pub(crate) mod keys;
pub(crate) mod guard;
pub(crate) mod layout;
pub(crate) mod pair;
pub(crate) mod ports;
#[cfg(test)]
pub(crate) mod queue;
pub(crate) mod relay;
pub(crate) mod run;
pub(crate) mod start;
pub(crate) mod streams;
pub(crate) mod tls;
#[cfg(test)]
pub(crate) mod tls_client;

#[cfg(test)]
#[path = "composed_tests.rs"]
pub(crate) mod composed_tests;
