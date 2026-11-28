// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Owner-terminated TLS adapter and opaque kernel-socket relay, entirely test-local.
pub(crate) mod certs;
pub(crate) mod policy;
pub(crate) mod adapter;
pub(crate) mod sockets;
mod tests;
mod attacks;

pub(crate) const PROFILE: &str = "nova-phone-fixture-tls13-d1";
pub(crate) const EPOCH: &str = "public-fixture-epoch-A";
pub(crate) const NAME: &str = "owner.fixture.invalid";
pub(super) type Result<T> = std::io::Result<T>;
pub(super) fn fail(reason: &str) -> std::io::Error { std::io::Error::other(reason) }
