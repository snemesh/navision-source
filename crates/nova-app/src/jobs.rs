// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How many jobs a window's threads are still at, counted by the window's
//! [`Waker`](crate::Waker): `nova-jobs`, here under its old name so that the
//! programs keep `nova_app::jobs`. A thread takes a [`Job`] while it works
//! for the window and lets it go once its answer is sent and the window
//! woken ([`spawn`] does both); the prints of a window's tests
//! (`prints::Frames::quiet`, behind the `prints` feature) wait for the count
//! to reach zero.

pub use nova_jobs::{first_word, in_flight, spawn, wait_idle, Job};
