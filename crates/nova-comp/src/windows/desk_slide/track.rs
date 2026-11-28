// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where fingers on a touchpad take the desktops: how far they went, how
//! fast they went as they lifted, where the strip stands under them and
//! the desktop to settle on. The code is `nova-shell-live`'s
//! ([`nova_shell_live::desks::slide`]), so Remote Navision's client leads
//! the strip with the same numbers as the compositor.

pub use nova_shell_live::desks::slide::{follow, release, Tracker};
