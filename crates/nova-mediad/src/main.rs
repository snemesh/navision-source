// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-mediad`: NovaOS's music service. The players of the session —
//! YouTube Music (Pear Desktop), Spotify, a video in a browser — speak
//! MPRIS on the session bus; this process reads them there and tells the
//! compositor about them in JSON lines on stdout ([`nova_media::wire`]),
//! with their covers decoded, taking play, pause, next and the rest on
//! stdin. No D-Bus call, no fetch and no decoding runs in the compositor,
//! and a player that hangs or a crash here costs the music capsule, not
//! the session.
//!
//! The core ([`media`]) knows nothing of D-Bus: players come from a
//! [`media::source::Source`] — MPRIS ([`mpris`]) now — covers from a
//! [`art::fetch::Fetch`] on a worker of their own ([`art`]), and 👍 and 👎
//! from a [`rating::Rater`] on another ([`rating`]: YouTube Music's API).

mod art;
mod event;
mod media;
mod mpris;
mod rating;
mod serve;

use std::io::BufReader;

const HELP: &str = "\
nova-mediad: the music service of NovaOS.

Started by the compositor: requests come as JSON lines on stdin, players
and covers go out as JSON lines on stdout (nova_media::wire); logs go to
stderr (NOVA_LOG sets the filter). The service ends when stdin does.
";

fn main() {
    nova_panic::install_default();
    if std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return;
    }
    nova_log::init(nova_log::SERVICE, "nova_mediad=info");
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
    let conn = match mpris::connect() {
        Ok(conn) => conn,
        Err(err) => {
            tracing::error!(%err, "no session bus");
            std::process::exit(1);
        }
    };
    let code = serve::serve(conn, BufReader::new(input), output);
    // Threads may sit in a bus call: leave them.
    std::process::exit(code);
}
