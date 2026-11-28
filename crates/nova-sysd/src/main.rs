// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-sysd`: the system state of NovaOS's control centre — Wi‑Fi,
//! Bluetooth, sound, brightness, batteries and the watts, the media player — and the removal of programs, as
//! a service. The compositor
//! starts it as a child while the state is wanted and talks to it through
//! stdin and stdout ([`nova_system::wire`]); D-Bus, PipeWire and DDC live here,
//! so a stall in them cannot hold up a frame. The service ends when its stdin
//! does and, through the parent-death signal, when NovaOS is killed.
//!
//! Each part comes from a [`source::Source`], an adapter on a thread of its own:
//! networkd and rfkill for Wi‑Fi (joining through `nova-wifid`), BlueZ for Bluetooth, PipeWire for sound,
//! DDC/CI for brightness, UPower for batteries, RAPL for what the computer
//! draws, power-profiles-daemon for
//! the power profile, apt, snap and flatpak for removing programs, MPRIS for
//! the media player. `--fake` (or `--fake=desktop`)
//! swaps them for a fixed system that changes only when asked, for checks.

mod bluetooth;
mod brightness;
mod dbus;
mod draw;
mod fake;
mod media;
mod nl80211;
mod packages;
mod power;
mod profile;
mod program;
mod rfkill;
mod serve;
mod sound;
mod source;
mod wifi;

use source::Source;
use std::io::BufReader;

fn real() -> Vec<Box<dyn Source>> {
    let bus = dbus::system();
    vec![
        Box::new(wifi::NetworkdWifi::new(bus.clone(), Box::new(wifi::Wifid::new()))),
        Box::new(bluetooth::Bluez::new(bus.clone())),
        Box::new(sound::PipeWire::new()),
        Box::new(brightness::Ddc::new()),
        Box::new(power::UPower::new(bus.clone())),
        Box::new(profile::PowerProfiles::new(bus)),
        Box::new(packages::Removals::new()),
        Box::new(media::Mpris::new(dbus::session())),
        Box::new(draw::Rapl::new()),
    ]
}

fn main() {
    nova_panic::install_default();
    nova_log::init(nova_log::SERVICE, "nova_sysd=info");
    let fake = std::env::args().skip(1).find_map(|a| a.strip_prefix("--fake").map(|s| s.trim_start_matches('=').to_owned()));
    let sources = match fake.as_deref().map(fake::Shape::parse) {
        None => real(),
        Some(Some(shape)) => fake::sources(shape),
        Some(None) => {
            eprintln!("nova-sysd: --fake takes laptop or desktop");
            std::process::exit(2);
        }
    };
    let (input, output) = match nova_child::take_stdio() {
        Ok(pipes) => pipes,
        Err(err) => {
            tracing::error!(%err, "cannot take stdin and stdout");
            std::process::exit(1);
        }
    };
    serve::serve(sources, BufReader::new(input), output);
    // The sources' threads may sit in a D-Bus call or a child program: leave them.
    std::process::exit(0);
}
