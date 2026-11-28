// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use nova_phone::app::{*, client::*};
#[path = "../d1_artifact/support.rs"]
mod support;
mod owner;
mod calls;
mod stream;
mod decisions;
mod manage;
mod activity;
mod companion;
mod voices;
pub use support::*;
pub use owner::*;
