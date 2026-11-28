// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a NovaOS program's log goes: stderr, which the session gathers
//! into NovaOS's log (and which stays clear of stdout, the protocol of a
//! service). The filter comes from the program's variable: `RUST_LOG` for
//! apps, which the session sets for all of them; `NOVA_LOG` for services,
//! so the session's filter does not flood them.

/// The variable apps read their filter from.
pub const APP: &str = "RUST_LOG";
/// The variable services read their filter from.
pub const SERVICE: &str = "NOVA_LOG";

/// Sends this program's log to stderr, filtered by `$var` or else by
/// `default` (`info`, `nova_sysd=info`). Call once, first thing in `main`.
pub fn init(var: &str, default: &str) {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env(var).unwrap_or_else(|_| default.into()))
        .init();
}
