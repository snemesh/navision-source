// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Remote Navision client without its window and its network: what
//! it keeps of each screen's scene ([`replica`]) and of each of NovaOS's
//! own apps' windows ([`apps`]), the pictures the scenes
//! show ([`bitmaps`]), the servers the person added ([`servers`]), how a
//! connection starts over SSH ([`bootstrap`]), how the server side is put
//! on a machine from the app ([`deploy`]) and how it goes on, drops
//! and comes back ([`session`]); the parts it draws itself to answer the
//! pointer at once, the dock and a dragged window ([`local`]). The app
//! (`Remote Navision.app`) puts a window, a GPU (`nova-render-wgpu`) and
//! QUIC (`nova-remote-link`) around it; everything here is tested without
//! them (`docs/REMOTE.md`).

pub mod apps;
pub mod bitmaps;
pub mod bootstrap;
pub mod cursor;
pub mod deploy;
pub mod local;
pub mod replica;
pub mod servers;
pub mod session;

pub use bitmaps::Bitmaps;
pub use replica::{Applied, Local, Replica};
pub use servers::{Server, Servers};
pub use session::{Session, State};
