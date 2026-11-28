// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a panic leaves behind.
//!
//! Every panic is reported: the message, the thread, where it happened and
//! a backtrace (the default hook prints one only with `RUST_BACKTRACE`).
//! What it ends then is [`nova_panic`]'s rule. A helper thread started by
//! [`nova_panic::spawn`] fails only its job. A panic anywhere else — the
//! main event loop, which holds all Wayland state, above all — aborts the
//! process right after the report, before unwinding could leave a half-dead
//! compositor; `nova-hold` then starts NovaOS again.

use std::{fmt::Display, io::Write, panic::Location};

/// Report every panic to stderr (the session log); end the process unless
/// the panic is a worker's.
pub fn install_panic_hook() {
    nova_panic::install(|info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current();
        let time = stamp(jiff::Timestamp::now());
        let text = report(&time, thread.name().unwrap_or("<unnamed>"), nova_panic::message(info.payload()), info.location(), &backtrace);
        // Straight to stderr: the logging machinery may be what panicked.
        let mut err = std::io::stderr().lock();
        let _ = err.write_all(text.as_bytes());
        let _ = err.flush();
    });
}

/// When, in UTC to the microsecond: «2026-10-24T12:00:00.000000Z».
fn stamp(t: jiff::Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%S%.6fZ").to_string()
}

/// One greppable `PANIC` line, then the backtrace.
fn report(time: &dyn Display, thread: &str, message: &str, location: Option<&Location<'_>>, backtrace: &dyn Display) -> String {
    let at = location.map_or_else(|| "an unknown location".to_owned(), |l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
    format!("{time} PANIC nova-comp: thread '{thread}' panicked at {at}: {message}\nbacktrace:\n{backtrace}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_utc_to_the_microsecond() {
        let at = |ns: i128| stamp(jiff::Timestamp::from_nanosecond(1_792_888_200_000_000_000 + ns).unwrap());
        assert_eq!(at(0), "2026-10-25T00:30:00.000000Z");
        assert_eq!(at(123_456_789), "2026-10-25T00:30:00.123456Z", "cut, not rounded");
        assert_eq!(at(-1), "2026-10-25T00:29:59.999999Z");
    }

    #[test]
    fn report_names_thread_place_and_backtrace() {
        let here = Location::caller();
        let text = report(&"2026-10-24T12:00:00.000000Z", "main", "boom", Some(here), &"   0: nova_comp::main");
        let first = text.lines().next().unwrap();
        assert_eq!(first, format!("2026-10-24T12:00:00.000000Z PANIC nova-comp: thread 'main' panicked at {}:{}:{}: boom", here.file(), here.line(), here.column()));
        assert!(text.contains("\nbacktrace:\n   0: nova_comp::main\n"), "{text}");
        assert!(report(&"t", "voice", "x", None, &"").contains("panicked at an unknown location: x"));
    }
}
