// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-remoted`: the door of a GPU-less NovaOS to a Remote Navision
//! client; what it does is in the library ([`nova_remoted`]).
//!
//! `nova-remoted [--port N] [--bind ADDR] [--feed SOCKET] [--door SOCKET]`

fn main() -> anyhow::Result<()> {
    nova_panic::install_default();
    nova_log::init(nova_log::SERVICE, "info");
    let opts = nova_remoted::options()?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    runtime.block_on(nova_remoted::serve(opts, |_| {}))
}
