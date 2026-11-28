// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Music in the top bar: the players of the session — YouTube Music
//! (Pear Desktop), Spotify, a video in Firefox or Chrome — speak MPRIS on
//! the session bus; the `nova-mediad` service reads them there, a process
//! of its own, so that no D-Bus call and no cover decoding ever runs on the
//! compositor's main thread. This crate is what both sides share: a player
//! and its cover ([`player`]), the protocol ([`wire`]), the compositor's
//! end of it ([`link`]) and which player the bar shows ([`choice`]).

pub mod choice;
pub mod link;
pub mod player;
pub mod wire;

pub use choice::{position_after, Choice};
pub use link::{Event, Link, Watch};
pub use nova_child::Program;
pub use player::{Art, Can, Pixels, Player, Rating, Status};
pub use wire::Act;
