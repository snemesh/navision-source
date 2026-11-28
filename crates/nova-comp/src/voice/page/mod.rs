// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голос on `NovaState`: the page itself — its tab, keys,
//! fields, samples and cloned voices — is `nova_voice_shell::page`;
//! [`glue`] puts it on the compositor, [`input`] takes the keys the
//! Settings app sends, [`pick`] asks Files for a sample.

mod glue;
mod input;
mod pick;

pub use nova_voice_shell::page::*;
