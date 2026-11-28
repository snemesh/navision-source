// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system tray: programs without a window (Telegram closed «to the
//! tray», Discord, Steam, nm-applet) live as icons in NovaOS's top bar. They
//! speak StatusNotifierItem and `com.canonical.dbusmenu` on the session bus;
//! the `nova-trayd` service is the watcher and the host there, a process of
//! its own, so that no D-Bus call and no icon decoding ever runs on the
//! compositor's main thread, and a crash of it loses the icons, not the
//! session. This crate is what both sides share: an icon ([`item`]), its
//! menu ([`menu`]), the protocol ([`wire`]) and the compositor's end of it
//! ([`link`]).

pub mod item;
pub mod link;
pub mod menu;
pub mod wire;

pub use item::{Item, Pixels, Status};
pub use link::{Event, Link, Watch};
pub use menu::{Menu, MenuItem, Toggle};
pub use nova_child::Program;
