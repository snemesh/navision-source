// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-trayd`: NovaOS's system tray as a service. Programs without a
//! window put icons in the tray over StatusNotifierItem on the session bus;
//! this process is the watcher they register with and the host that reads
//! them, and tells the compositor about them in JSON lines on stdout
//! ([`nova_tray::wire`]), taking clicks and menu requests on stdin. No
//! D-Bus call and no icon decoding runs in the compositor, and a program
//! that hangs or a crash here costs the icons, not the session.
//!
//! The tray itself ([`tray`]) knows nothing of D-Bus: icons come from a
//! [`tray::Source`] — the SNI adapter ([`sni`]) now, an XEmbed one could
//! follow — and are drawn by a [`tray::Decode`]r ([`icon`]).

mod tray;
mod dbusmenu;
mod event;
mod icon;
mod serve;
mod sni;
mod tooltip;
mod watcher;

use std::io::BufReader;

const HELP: &str = "\
nova-trayd: the system tray service of NovaOS.

Started by the compositor: requests come as JSON lines on stdin, icons and
menus go out as JSON lines on stdout (nova_tray::wire); logs go to stderr
(NOVA_LOG sets the filter). The service ends when stdin does.
";

fn main() {
    nova_panic::install_default();
    if std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return;
    }
    nova_log::init(nova_log::SERVICE, "nova_trayd=info");
    let (input, mut output) = match nova_child::take_stdio() {
        Ok(pipes) => pipes,
        Err(err) => {
            tracing::error!(%err, "cannot take stdin and stdout");
            std::process::exit(1);
        }
    };
    if !serve::hello(&mut output) {
        std::process::exit(0);
    }
    let code = serve::serve(|object| sni::bus::connect(watcher::object::PATH, object), BufReader::new(input), output);
    // Threads may sit in a bus call: leave them.
    std::process::exit(code);
}
