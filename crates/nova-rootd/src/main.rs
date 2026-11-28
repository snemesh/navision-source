// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-rootd`: NovaOS's root broker. D-Bus starts it on the first call to
//! `org.novaos.Root1` on the system bus (`session/org.novaos.Root1.service`,
//! `nova-rootd.service`, installed by `scripts/install-root`); `nova-sudo`
//! hands it a command, polkit asks the user in NovaOS's dialog, which
//! shows the command whole ([`authority`]), and the command runs as root
//! ([`job`]). It ends after [`IDLE`] with no command asked about or
//! running. `docs/ROOT.md` has the design.
//!
//! `--session` serves the session bus (`DBUS_SESSION_BUS_ADDRESS`) and
//! `--fake-allow` / `--fake-deny` answer in place of polkit: for checks and
//! tests, without root and without asking anyone.

mod authority;
mod caller;
mod command;
mod job;
mod service;

use service::{Event, Root};
use std::{
    sync::{atomic::AtomicUsize, atomic::Ordering, mpsc, Arc},
    time::Duration,
};
use zbus::blocking::connection;

/// The service ends after this long with nothing to do.
const IDLE: Duration = Duration::from_secs(10);

fn main() {
    // Never with a library preloaded into it: it runs commands as root.
    nova_envguard::guard("nova-rootd");
    nova_panic::install_default();
    nova_log::init(nova_log::SERVICE, "nova_rootd=info");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(other) = args.iter().find(|a| !matches!(a.as_str(), "--session" | "--fake-allow" | "--fake-deny")) {
        eprintln!("nova-rootd: unknown argument {other}; it takes --session, --fake-allow and --fake-deny");
        std::process::exit(2);
    }
    let session = args.iter().any(|a| a == "--session");
    let fake = args.iter().find_map(|a| match a.as_str() {
        "--fake-allow" => Some(true),
        "--fake-deny" => Some(false),
        _ => None,
    });
    let authority: Arc<dyn authority::Authority> = match fake {
        Some(allow) => Arc::new(authority::Fixed(allow)),
        // polkit and logind are on the system bus; a question may take the
        // user as long as they like.
        None => match connection::Builder::system().and_then(|b| b.method_timeout(Duration::from_secs(u64::from(u32::MAX))).build()) {
            Ok(system) => Arc::new(authority::Polkit::new(system)),
            Err(err) => {
                tracing::error!(%err, "no system bus");
                std::process::exit(1);
            }
        },
    };
    let (events, heard) = mpsc::channel();
    let running = Arc::new(AtomicUsize::new(0));
    let object = Root::new(authority, running.clone(), events);
    let builder = if session { connection::Builder::session() } else { connection::Builder::system() };
    let conn = match builder.and_then(|b| b.name(nova_root::BUS_NAME)).and_then(|b| b.serve_at(nova_root::PATH, object)).and_then(|b| b.build()) {
        Ok(conn) => conn,
        Err(err) => {
            tracing::error!(%err, name = nova_root::BUS_NAME, "cannot serve on the bus");
            std::process::exit(1);
        }
    };
    tracing::info!(session, ?fake, "serving {}", nova_root::BUS_NAME);
    wait_idle(&heard, &running);
    // Calls that came in while the name went are let finish.
    if let Err(err) = conn.release_name(nova_root::BUS_NAME) {
        tracing::warn!(%err, "cannot give up the bus name");
    }
    wait_idle(&heard, &running);
    tracing::info!("idle, stopping");
    std::process::exit(0);
}

/// Sleeps until no command has been asked about or run for [`IDLE`]: with
/// commands under way it waits for their end without a timer.
fn wait_idle(heard: &mpsc::Receiver<Event>, running: &AtomicUsize) {
    loop {
        let event = if running.load(Ordering::SeqCst) == 0 { heard.recv_timeout(IDLE) } else { heard.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected) };
        match event {
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) if running.load(Ordering::SeqCst) == 0 => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}
