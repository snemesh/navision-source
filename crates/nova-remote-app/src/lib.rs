// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Remote Navision's client app around `nova-remote-client`
//! (`docs/REMOTE.md`): the window and its loop ([`app`]), the GPU ([`gpu`]),
//! the connection on its own thread ([`net`]), a session's scene and
//! windows ([`live`], [`windows`]), NovaOS's apps' windows drawn from
//! their scenes ([`scenes`]), what keys and the mouse mean to the
//! server ([`keys`], [`input`]), the language the Mac types in for the
//! server's layout ([`language`]), the app's own pages ([`pages`], [`ui`]), an install with
//! «Развернуть» ([`deploying`]) and
//! a session's picture with no window, for checks ([`shot`]).

pub mod app;
pub mod audio;
pub mod clipboard;
pub mod deploying;
pub mod gpu;
pub mod h264;
// У3d: VideoToolbox through `FrameDecoder` (`h264.rs` does not declare them).
#[cfg(all(test, target_os = "macos"))]
#[path = "h264/tests.rs"]
mod h264_tests;
pub mod input;
pub mod keys;
pub mod language;
pub mod live;
pub mod net;
pub mod pages;
pub mod reveal;
pub mod scenes;
pub mod shot;
pub mod tap;
pub mod ui;
pub mod windows;
