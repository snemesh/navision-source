// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-wifid`: NovaOS's root service that searches for Wi‑Fi networks and
//! joins them, so that nothing on the user's side needs root. D-Bus starts
//! it on the first call to `org.novaos.Wifi1` on the system bus
//! (`session/org.novaos.Wifi1.service`, `nova-wifid.service`); it asks
//! polkit about every caller ([`polkit`]), does one job at a time on a
//! thread of its own ([`service`]) through a [`backend::Backend`] — netplan
//! and its wpa_supplicant here — and ends after a few idle seconds. The
//! protocol is the `nova-wifi` crate.
//!
//! `--session` serves the session bus instead and `--fake` pretends
//! ([`backend::fake`]), letting everyone in: both for trying the service
//! and its clients without root.

mod backend;
mod polkit;
mod service;
mod wpa;

use backend::{netplan, Backend};
use std::sync::{atomic::AtomicBool, mpsc, Arc};
use zbus::blocking::connection;

fn main() {
    nova_panic::install_default();
    nova_log::init(nova_log::SERVICE, "nova_wifid=info");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(other) = args.iter().find(|a| !matches!(a.as_str(), "--session" | "--fake")) {
        eprintln!("nova-wifid: unknown argument {other}; it takes --session and --fake");
        std::process::exit(2);
    }
    let session = args.iter().any(|a| a == "--session");
    let fake = args.iter().any(|a| a == "--fake");

    let (jobs, inbox) = mpsc::channel();
    let object = service::Wifi::new(jobs, Arc::new(AtomicBool::new(false)));
    let builder = if session { connection::Builder::session() } else { connection::Builder::system() };
    let conn = match builder.and_then(|b| b.name(nova_wifi::BUS_NAME)).and_then(|b| b.serve_at(nova_wifi::PATH, object)).and_then(|b| b.build()) {
        Ok(conn) => conn,
        Err(err) => {
            tracing::error!(%err, name = nova_wifi::BUS_NAME, "cannot serve on the bus");
            std::process::exit(1);
        }
    };
    let (backend, authority): (Box<dyn Backend>, Box<dyn polkit::Authority>) = if fake {
        (Box::new(backend::fake::Fake::new()), Box::new(polkit::AllowAll))
    } else {
        // polkit and networkd are on the system bus, whichever bus is served.
        let system = if session { connection::Builder::system().and_then(|b| b.build()) } else { Ok(conn.clone()) };
        match system {
            Ok(system) => (Box::new(netplan::NetplanWpa::new(netplan::Paths::system(), Some(netplan::networkd::Networkd::new(system.clone())))), Box::new(polkit::Polkit::new(system))),
            Err(err) => {
                tracing::error!(%err, "no system bus");
                std::process::exit(1);
            }
        }
    };
    tracing::info!(fake, session, "serving {}", nova_wifi::BUS_NAME);
    let bus = conn.clone();
    service::work(backend, authority, inbox, service::IDLE, move || {
        if let Err(err) = bus.release_name(nova_wifi::BUS_NAME) {
            tracing::warn!(%err, "cannot give up the bus name");
        }
    });
    tracing::info!("idle, stopping");
    std::process::exit(0);
}
