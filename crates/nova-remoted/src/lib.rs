// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-remoted`: the door of a GPU-less NovaOS to a Remote Navision
//! client (`docs/REMOTE.md`). It listens on UDP (QUIC), lets in a client
//! that brings a token from `nova-remote attach` or its ticket, and passes
//! between the client and the compositor (`nova-comp --backend remote`):
//! windows' pixels as tiles, the shell's scene, input. Started on demand by
//! `nova-remote attach`; leaves after [`hub::LINGER`] with no client.
//!
//! It is a process of its own so that the network and the codecs never run
//! in the compositor: if it crashes, the compositor holds the windows as
//! with no client, and the next `attach` starts a new one. It sees every
//! key the client sends, so it is in the trusted base (`scripts/tcb-paths`);
//! it runs as the user, never as root.
//!
//! The daemon as a library: [`serve`] runs it (the binary parses its
//! arguments, the tests start it in-process).

pub mod apps;
pub mod auth;
pub mod blobs;
mod client;
pub mod desk;
mod door;
mod feed;
pub mod hub;
mod identity;
mod pack;
pub mod pace;
pub mod scenes;
pub mod sound;
mod surfaces;
pub mod video;

use anyhow::Context;
use nova_remote_link::quinn;
use std::{
    io::Write,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    os::fd::FromRawFd,
    path::PathBuf,
};

/// UDP ports tried in turn without `--port`, as mosh tries 60000–61000: a
/// firewall rule for the range lets every user's daemon through.
const PORTS: std::ops::RangeInclusive<u16> = 60100..=60199;

/// The environment variable naming the descriptor to write a line to once
/// the daemon listens (`nova-remote attach` waits on it).
pub const READY_VAR: &str = "NOVA_REMOTED_READY";

/// Where the daemon listens and whom it serves.
pub struct Options {
    /// A UDP port; `None` tries [`PORTS`].
    pub port: Option<u16>,
    pub bind: IpAddr,
    /// The compositor's feed socket.
    pub feed: PathBuf,
    /// Where `nova-remote attach` asks.
    pub door: PathBuf,
    /// The sound for a client that hears it.
    pub sound: sound::Source,
}

/// The options of the command line.
pub fn options() -> anyhow::Result<Options> {
    let mut o = Options {
        port: None,
        bind: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        feed: nova_remote_feed::feed_for(std::env::var_os("WAYLAND_DISPLAY").as_deref()),
        door: nova_remote_feed::door_path(),
        sound: sound::Source::PwRecord,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--port" => o.port = Some(value()?.parse()?),
            "--bind" => o.bind = value()?.parse()?,
            "--feed" => o.feed = value()?.into(),
            "--door" => o.door = value()?.into(),
            _ => anyhow::bail!("nova-remoted [--port N] [--bind ADDR] [--feed SOCKET] [--door SOCKET]"),
        }
    }
    Ok(o)
}

fn host() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string()).unwrap_or_else(|_| "server".into())
}

/// The first port of `ports` this machine lets us have.
fn bind(identity: &nova_remote_link::cert::Identity, ip: IpAddr, ports: impl Iterator<Item = u16>) -> anyhow::Result<quinn::Endpoint> {
    let mut last = None;
    for port in ports {
        match nova_remote_link::server::endpoint(SocketAddr::new(ip, port), identity) {
            Ok(endpoint) => return Ok(endpoint),
            Err(err) => last = Some(err),
        }
    }
    Err(last.map_or_else(|| anyhow::anyhow!("no port to try"), anyhow::Error::from)).context("no free UDP port")
}

/// Run the daemon until it is told to stop or has been idle past
/// [`hub::LINGER`]; `listening` hears the UDP port once it listens.
pub async fn serve(opts: Options, listening: impl FnOnce(u16)) -> anyhow::Result<()> {
    let host = host();
    let identity = identity::load_or_create(&host).context("the server's certificate")?;
    let endpoint = match opts.port {
        Some(port) => bind(&identity, opts.bind, std::iter::once(port)),
        None => bind(&identity, opts.bind, PORTS),
    }
    .or_else(|_| bind(&identity, IpAddr::from([0, 0, 0, 0]), opts.port.map_or(PORTS, |p| p..=p)))?;
    let port = endpoint.local_addr()?.port();
    let (events, rx) = tokio::sync::mpsc::unbounded_channel();
    door::listen(&opts.door, events.clone()).with_context(|| format!("the attach socket {}", opts.door.display()))?;
    tracing::info!(port, fingerprint = %identity.fingerprint(), door = %opts.door.display(), feed = %opts.feed.display(), "remote: listening");
    ready();
    listening(port);

    let accept = events.clone();
    let ep = endpoint.clone();
    tokio::spawn(async move {
        while let Some(incoming) = ep.accept().await {
            let accept = accept.clone();
            // A connection's hello is read on its own task: a client that
            // connects and says nothing holds only itself, until its time
            // for the hello is over (`server::HELLO_WITHIN`).
            tokio::spawn(async move {
                match nova_remote_link::server::hello(incoming).await {
                    Ok(pending) => {
                        let _ = accept.send(hub::Event::Hello(Box::new(pending)));
                    }
                    Err(err) => tracing::info!(%err, "remote: a connection did not say hello"),
                }
            });
        }
    });
    let quit = events.clone();
    tokio::spawn(async move {
        let mut term = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(term) => term,
            Err(_) => return,
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        let _ = quit.send(hub::Event::Quit);
    });
    let setup = hub::Setup { port, fingerprint: identity.fingerprint(), host, feed_path: opts.feed, sound: opts.sound };
    hub::Hub::new(setup, events).run(rx).await;
    let _ = std::fs::remove_file(&opts.door);
    endpoint.close(0u32.into(), b"stopping");
    Ok(())
}

/// Tell `nova-remote attach` that the daemon listens: a line on the
/// descriptor it passed, closed after.
fn ready() {
    let Some(fd) = std::env::var(READY_VAR).ok().and_then(|v| v.parse::<i32>().ok()) else { return };
    // SAFETY: the descriptor `nova-remote attach` opened for this and named
    // in the environment; taken once, closed by the drop.
    let mut pipe = unsafe { std::fs::File::from_raw_fd(fd) };
    let _ = pipe.write_all(b"ready\n");
}
