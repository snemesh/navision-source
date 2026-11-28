// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Out-of-band fault control of the SERVED fixture (revision 2): a second loopback listener a test uses to make
//! the owner decide something mid-operation — today only `revoke`, the cutoff of a live Watch. It is a fixture
//! lever, not a protocol: no keys, no signed frames, nothing a production owner would expose. One text line per
//! TCP connection in, one JSON line back. Test executable only.
use super::*;
use std::{io::{BufRead, BufReader, Write}, net::TcpListener, thread, time::Duration};

/// A local test tool writes its one short line at once; a silent connection is dropped after this so it cannot
/// hold the (sequential) control listener. It bounds nothing else: the owner's decision itself is not timed.
const CONTROL_IO: Duration = Duration::from_secs(10);
/// Longest accepted command line.
const LINE_MAX: u64 = 64;
pub(super) const COMMANDS: [&str; 2] = ["status", "revoke"];

/// Run one command on the owner. `revoke` is the owner's real revoke path (persisted authority, Hub actor turn that
/// shuts the device's sockets and closes its write gate) and is terminal for this fixture run.
pub(super) fn command(gateway: &Gateway, line: &str) -> serde_json::Value {
    match line.trim() {
        "status" => {}
        "revoke" => if gateway.live() { if let Err(e) = gateway.revoke() { return serde_json::json!({"ok": false, "error": e.to_string()}); } },
        _ => return serde_json::json!({"ok": false, "error": "unknown command", "commands": COMMANDS}),
    }
    serde_json::json!({"ok": true, "live": gateway.live(), "grant": gateway.grant()})
}

/// Serve control connections one at a time until the process ends; the thread sleeps in `accept` between them.
pub(super) fn listen(gateway: Arc<Gateway>, listener: TcpListener) -> io::Result<thread::JoinHandle<()>> {
    thread::Builder::new().name("nova-d1-serve-control".into()).spawn(move || {
        for tcp in listener.incoming() {
            let Ok(mut tcp) = tcp else { continue };
            if tcp.set_read_timeout(Some(CONTROL_IO)).is_err() || tcp.set_write_timeout(Some(CONTROL_IO)).is_err() { continue; }
            let mut line = String::new();
            let Ok(reader) = tcp.try_clone() else { continue };
            if BufReader::new(std::io::Read::take(reader, LINE_MAX)).read_line(&mut line).is_err() { continue; }
            let answer = command(&gateway, &line);
            eprintln!("d1-serve: control {:?} -> {answer}", line.trim());
            let _ = writeln!(tcp, "{answer}");
        }
    })
}
