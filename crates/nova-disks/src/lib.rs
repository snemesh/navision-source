// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Disk utility model for NovaOS («Диски»).
//!
//! Drives, volumes, operations and their risks, no drawing: the window
//! renders a [`Snapshot`] and turns clicks into [`Op`]s. It never touches a
//! disk itself: [`Disks`] runs a [`DiskSource`] on a worker thread (udisks2
//! on the system bus, or the [`fake`] server), re-reads when the source
//! signals a change, runs each operation on a thread of its own and sends
//! everything back as [`Event`]s.
//!
//! ```no_run
//! let (disks, events) = nova_disks::Disks::start(nova_disks::open(), || { /* wake the loop */ });
//! for event in events.iter() {
//!     if let nova_disks::Event::Snapshot(snap) = event {
//!         println!("{} drives", snap.drives.len());
//!         break;
//!     }
//! }
//! # drop(disks);
//! ```

pub mod alias;
pub mod bench;
pub mod fake;
pub mod image;
mod jobs;
pub mod layout;
pub mod model;
pub mod op;
pub mod parttype;
pub mod resize;
mod service;
mod source;
pub mod tabs;
mod udisks;

pub use layout::{drive_segments, segments, Piece, Segment, Span};
pub use model::{Connection, Content, Crypto, Drive, FsSupport, Health, HealthKind, Identity, Job, ObjectId, Partition, ResizeCaps, Rotation, SelfTest, Smart, Snapshot, TableKind, Usage, Volume};
pub use jobs::{Progress, Tracker};
pub use op::{steps, Danger, Erase, FormatSpec, ImageError, ImageOp, Op, OpError, Outcome, Secret, SelfTestKind};
pub use service::{Disks, Event, OpId, COALESCE};
pub use source::{open, DiskSource, OpRunner, Wake, FAKE_ENV};
pub use udisks::Udisks;
