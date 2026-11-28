// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Experimental R0 mechanics. Public known test keys, no live identities or listeners.
pub(crate) mod codec;
pub(crate) mod crypto;
mod vectors;
mod owner;
mod consumer;

pub(crate) type Id = [u8; 32];
pub(crate) type Result<T> = std::result::Result<T, &'static str>;
pub(crate) const ZERO: Id = [0; 32];

pub(crate) fn hash(bytes: &[u8]) -> Id {
    ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().try_into().unwrap()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn unhex(text: &str) -> Vec<u8> {
    assert_eq!(text.len() % 2, 0);
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

pub(crate) fn id(tag: u8) -> Id { [tag; 32] }
