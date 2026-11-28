// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-phoned`: the phone's network process. Two modes, neither public:
//! `--relay` — the opaque relay of production transport (bytes between TCP on
//! 127.0.0.1 and the owner's TLS door, no authority, `docs/phone/b2-relay.md`);
//! `--test-loopback` — the older test-only bridge to agentd's phone socket.
use std::process::ExitCode;

mod loopback;
mod relay;

fn main() -> ExitCode {
    nova_panic::install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("--test-loopback") => loopback::run(&args[1..]),
        Some("--relay") => relay::run(&args[1..]),
        _ => Err(std::io::Error::other("usage: nova-phoned --relay … | --test-loopback PORT --isolated-agent-socket PATH")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nova-phoned: {e}");
            ExitCode::FAILURE
        }
    }
}
