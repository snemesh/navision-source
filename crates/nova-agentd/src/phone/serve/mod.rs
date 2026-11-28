// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the phone owner serves for profile 1 — paged reads with retained captures and signed cursors, Entries
//! captures, the Watch stream — independent of how the connection was admitted. Used by the production owner
//! (`owner::run`) and by the test owner (`d1_fixture`).
pub(crate) mod cursor;
pub(crate) mod watch;
pub(crate) mod hub;
pub(crate) mod media_store;
pub(crate) mod session_files;
pub(crate) mod placement;
pub(crate) mod preview;
pub(crate) mod capture;
pub(crate) mod links;
pub(crate) mod places;
pub(crate) mod site;
mod opaque;
pub(crate) mod activity;
pub(crate) mod redact;
