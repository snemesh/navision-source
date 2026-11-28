// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A stand-in logind for `scripts/check-lock`: on the bus of
//! `DBUS_SYSTEM_BUS_ADDRESS` it answers `GetSessionByPID` with one session,
//! emits that session's `Lock` or `Unlock` for each line `lock` / `unlock`
//! on its standard input, and prints `hint true|false` for each
//! `SetLockedHint`. A line `sleep` / `wake` emits the manager's
//! `PrepareForSleep(true)` / `(false)`; it prints `inhibit WHAT MODE` for
//! each inhibitor taken and `released` once its descriptor is closed (the
//! sleep need not wait any longer). It prints `ready` once it holds the name.

use std::io::{BufRead, Write};
use zbus::{blocking::connection::Builder, object_server::SignalEmitter, zvariant::OwnedObjectPath};

const SESSION: &str = "/org/freedesktop/login1/session/_1";

struct Manager;

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    #[zbus(name = "GetSessionByPID")]
    fn get_session_by_pid(&self, _pid: u32) -> OwnedObjectPath {
        OwnedObjectPath::try_from(SESSION).expect("a valid path")
    }

    fn inhibit(&self, what: &str, _who: &str, _why: &str, mode: &str) -> zbus::fdo::Result<zbus::zvariant::OwnedFd> {
        let (mut ours, theirs) = std::io::pipe().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        say(&format!("inhibit {what} {mode}"));
        std::thread::spawn(move || {
            // The end of the pipe: the session closed its descriptor.
            let _ = std::io::Read::read(&mut ours, &mut [0u8; 1]);
            say("released");
        });
        Ok(std::os::fd::OwnedFd::from(theirs).into())
    }

    #[zbus(signal)]
    async fn prepare_for_sleep(emitter: &SignalEmitter<'_>, start: bool) -> zbus::Result<()>;
}

fn say(line: &str) {
    println!("{line}");
    let _ = std::io::stdout().flush();
}

struct Session;

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl Session {
    fn set_locked_hint(&self, locked: bool) {
        println!("hint {locked}");
        let _ = std::io::stdout().flush();
    }

    #[zbus(signal)]
    async fn lock(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn unlock(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

fn main() -> zbus::Result<()> {
    let address = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").expect("DBUS_SYSTEM_BUS_ADDRESS");
    let bus = Builder::address(address.as_str())?
        .serve_at("/org/freedesktop/login1", Manager)?
        .serve_at(SESSION, Session)?
        .name("org.freedesktop.login1")?
        .build()?;
    println!("ready");
    let _ = std::io::stdout().flush();
    let emitter = SignalEmitter::new(bus.inner(), SESSION)?;
    let manager = SignalEmitter::new(bus.inner(), "/org/freedesktop/login1")?;
    for line in std::io::stdin().lock().lines() {
        match line.map_err(|e| zbus::Error::Failure(e.to_string()))?.trim() {
            "lock" => zbus::block_on(Session::lock(&emitter))?,
            "unlock" => zbus::block_on(Session::unlock(&emitter))?,
            "sleep" => zbus::block_on(Manager::prepare_for_sleep(&manager, true))?,
            "wake" => zbus::block_on(Manager::prepare_for_sleep(&manager, false))?,
            _ => {}
        }
    }
    Ok(())
}
