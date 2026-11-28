// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What wakes the service, from whichever thread it comes.

use crate::art::Job;
use nova_media::{wire::Request, Art, Rating};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A line of the compositor's.
    Request(Request),
    /// The compositor closed stdin: time to go.
    InputClosed,
    /// Player name `name` has a new owner (empty: it left).
    Owner { name: String, owner: String },
    /// Properties of a player of `sender` changed.
    Changed { sender: String },
    /// A player of `sender` jumped to `position` microseconds.
    Seeked { sender: String, position: i64 },
    /// A cover the worker read.
    Art { job: Job, art: Art },
    /// Player `id`'s rating, as its own API told it (`None`: it takes none).
    Rated { id: u64, rating: Option<Rating> },
}
