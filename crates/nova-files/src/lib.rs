// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File manager model for NovaOS ("Файлы").
//!
//! State and file system operations, no drawing: the shell renders a
//! [`Pane`] and turns clicks and keys into calls on [`FilesApp`]. The shell
//! draws every window from one thread, so the window never touches the disk
//! there: listings, sizes, previews and every copy, move or trash run on
//! background threads (see `io`), and [`FilesApp::pump`] picks their
//! answers up without waiting.

mod app;
mod entry;
mod io;
mod listing;
mod name;
mod only;
mod par;
pub mod ops;
mod pane;
pub mod pins;
mod sort;
mod order_store;
pub mod tags;
mod watch;
#[cfg(test)]
mod scale;

pub use entry::{Entry, Kind, OBJECTS};
pub use app::{choice_label, clash_text, Confirm, Effect, FilesApp, Focus, Key, Menu, MenuItem, MenuOn, Mods, Perm, Place, Preview, Props, SidebarKey, SideRow, Sub, TagFor, TagMark, Tucked, View, PERMS, XDG};
pub use ops::Info;
pub use nova_edit::Field;
pub use io::Waker;
pub use only::{glob, Only};
pub use pane::Pane;
pub use sort::{Sort, SortBy};
pub use app::{Accept, NewFolder, PickMode, Picker};
