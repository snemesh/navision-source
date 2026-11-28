// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Actual signed TLS-to-Hub test gateway. Compiled ONLY in unit test executable; no daemon/client factory.
mod ledger;
mod gateway;
pub(crate) use crate::phone::serve::cursor;
mod watch;
mod reads;
mod client_port;
mod media;
mod targets;
#[cfg(test)]
mod control;
#[cfg(test)]
mod targets_tests;
#[cfg(test)]
mod media_tests;
#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod watch_tests;
#[cfg(test)]
mod cursor_tests;
pub(crate) mod tests;
#[cfg(test)]
pub(crate) mod serve;
#[path = "../../../../nova-phone/tests/tls_owner/mod.rs"]
pub(crate) mod tls;
#[path = "../../../../nova-phone/tests/d1_artifact/support.rs"]
pub(crate) mod keys;
use nova_phone::app::*;
use ring::rand::{SecureRandom,SystemRandom};
use std::{io, sync::Arc};
fn error(reason:impl std::fmt::Display)->io::Error {io::Error::other(reason.to_string())}
fn fresh()->Id {let mut id=[0;32];SystemRandom::new().fill(&mut id).unwrap();id}
pub(crate) type OwnerControl=Box<dyn FnOnce(&mut crate::hub::Hub)->std::result::Result<(),String>+Send>;
pub(crate) use gateway::{Gateway, Fault};
pub(crate) use reads::{read_in_actor, Read, Guard};
pub(crate) use crate::phone::serve::hub::{drain, durable};
pub(crate) use gateway::owner_sign;
pub(crate) use client_port::{Keys, Rng};
pub(crate) use cursor::Captured;

/// The owner's `Respond` port over the PUBLIC fixture response key (the one the fixture declaration endorses).
pub(crate) struct FixtureOwner;
impl crate::phone::owner::ports::Respond for FixtureOwner {
    fn sign(&self, document: Document) -> std::result::Result<Signed, &'static str> { owner_sign(document).map_err(|_| "owner test key") }
}
