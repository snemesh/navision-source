// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Other programs as NovaOS starts and shows them: the installed apps
//! ([`apps`]) read off the main thread ([`scan`]), hidden or removed for
//! «Программы» ([`manage`]), NovaOS's own windows by name
//! ([`own_windows`]), the dock's names and icons ([`names`], a
//! Windows program's from its .exe: [`wine_name`]),
//! starting them so they outlive the compositor ([`launch`]), and their
//! look kept like NovaOS's — GTK and the other toolkits ([`look`]), the
//! terminal ([`term_look`]); their Wayland connection — how far a program
//! may lag behind its events and who was cut off why ([`wire`]).
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod apps;
pub(crate) mod launch;
pub(crate) mod look;
pub(crate) mod manage;
pub(crate) mod names;
pub(crate) mod own_windows;
pub(crate) mod scan;
pub(crate) mod term_look;
pub(crate) mod wine_name;
pub(crate) mod wire;
