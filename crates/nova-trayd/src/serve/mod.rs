// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The service: hello to the compositor, the watcher object and host name
//! on the bus, then one host thread that sleeps on a channel fed by the
//! request reader, the bus signal reader and the watcher object, handles
//! what comes ([`host`]) and writes the messages. A burst of item signals
//! is read once.

mod host;

use crate::{
    tray::Tray,
    event::Event,
    icon::{lookup::Lookup, Icons},
    sni::{bus::Bus, signals, Sni},
    watcher::object::WatcherObject,
};
use host::Host;
use nova_tray::wire::{Message, PROTOCOL};
use std::{
    io::{BufRead, Write},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use zbus::blocking::Connection;

/// How long item signals gather before the items are read again.
const GATHER: Duration = Duration::from_millis(15);

/// Serves on the connection `connect` makes with the watcher object on it
/// (`sni::bus::connect`) until `input` ends; the exit code.
pub fn serve(connect: impl FnOnce(WatcherObject) -> zbus::Result<Connection>, input: impl BufRead + Send + 'static, mut output: impl Write) -> i32 {
    let (events, inbox) = mpsc::channel();
    let reader = events.clone();
    if let Err(err) = std::thread::Builder::new().name("requests".into()).spawn(move || read(input, reader)) {
        tracing::error!(%err, "cannot read requests");
        return 1;
    }
    let services = Arc::new(Mutex::new(Vec::new()));
    // The watcher object is there before the connection is: no call to it is missed.
    let conn = match connect(WatcherObject::new(events.clone(), services.clone())) {
        Ok(conn) => conn,
        Err(err) => {
            tracing::error!(%err, "no session bus, or the watcher object cannot be served");
            return 1;
        }
    };
    // Signals are read before any rule asks for them, so none is missed.
    if let Err(err) = signals::spawn(&conn, events) {
        tracing::error!(%err, "cannot read the bus");
        return 1;
    }
    let host_name = format!("org.kde.StatusNotifierHost-{}", std::process::id());
    if let Err(err) = conn.request_name(host_name.as_str()) {
        tracing::warn!(%err, host_name, "cannot take the host name");
    }
    let tray = Tray::new(Sni::new(Bus::new(conn)), Icons::new(Lookup::system()));
    let mut host = Host::new(tray, services, host_name);
    if !nova_child::write_lines(&mut output, &host.start()) {
        return 0;
    }
    while let Ok(first) = inbox.recv() {
        let gather = matches!(first, Event::ItemChanged { .. } | Event::MenuChanged { .. });
        let mut batch = vec![first];
        if gather {
            let until = Instant::now() + GATHER;
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                match inbox.recv_timeout(left) {
                    // The compositor waits for nobody.
                    Ok(event @ Event::Request(_)) => {
                        batch.push(event);
                        break;
                    }
                    Ok(event) => batch.push(event),
                    Err(_) => break,
                }
            }
        }
        batch.extend(inbox.try_iter());
        let (messages, done) = host.handle(batch);
        if !nova_child::write_lines(&mut output, &messages) || done {
            break;
        }
    }
    0
}

/// The first line, before anything else can be said.
pub fn hello(output: &mut impl Write) -> bool {
    nova_child::write_lines(output, &[Message::Hello { protocol: PROTOCOL }])
}

/// The compositor's requests, until it closes stdin.
fn read(input: impl BufRead, events: mpsc::Sender<Event>) {
    nova_child::read_requests(input, |request| events.send(Event::Request(request)).is_ok());
    let _ = events.send(Event::InputClosed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_tray::wire::Request;

    #[test]
    fn requests_are_read_until_the_end() {
        let (tx, rx) = mpsc::channel();
        let input = "{\"kind\":\"configure\",\"icon_px\":48}\nnot json\n\n{\"kind\":\"open_menu\",\"id\":2}\n";
        read(std::io::Cursor::new(input), tx);
        let got: Vec<Event> = rx.try_iter().collect();
        assert_eq!(got, [Event::Request(Request::Configure { icon_px: 48, ink: None }), Event::Request(Request::OpenMenu { id: 2 }), Event::InputClosed]);
    }

    #[test]
    fn messages_go_as_lines() {
        let mut out = Vec::new();
        assert!(hello(&mut out));
        assert!(nova_child::write_lines(&mut out, &[Message::Gone { id: 1 }, Message::Gone { id: 2 }]));
        assert_eq!(String::from_utf8(out).unwrap(), "{\"kind\":\"hello\",\"protocol\":1}\n{\"kind\":\"gone\",\"id\":1}\n{\"kind\":\"gone\",\"id\":2}\n");
    }
}
