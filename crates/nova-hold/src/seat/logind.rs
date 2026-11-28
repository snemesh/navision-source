// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session's devices from systemd-logind: [`Logind`] is what the seat
//! asks of it, [`Login1`] the adapter over the system bus. This process is
//! the session's controller (`TakeControl`): logind keeps the console in
//! graphics mode and the GPU's file open for as long as it lives, whichever
//! compositor comes and goes.

use std::{
    os::fd::OwnedFd,
    sync::mpsc::Sender,
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::OwnedObjectPath,
};

/// What the seat asks of logind.
pub trait Logind: Send {
    /// A descriptor of device `major:minor`; true if the session is not
    /// active yet (its [`Signal::Resume`] follows).
    fn take_device(&self, major: u32, minor: u32) -> Result<(OwnedFd, bool), String>;
    fn release_device(&self, major: u32, minor: u32) -> Result<(), String>;
    /// The device is no longer used after its [`Signal::Pause`].
    fn pause_complete(&self, major: u32, minor: u32) -> Result<(), String>;
    /// Go to virtual terminal `vt`.
    fn switch_to(&self, vt: u32) -> Result<(), String>;
    /// Stop being the controller: logind takes the console back.
    fn release_control(&self) -> Result<(), String>;
    /// The session is on screen now.
    fn active(&self) -> Result<bool, String>;
}

/// What logind tells about the devices.
#[derive(Debug)]
pub enum Signal {
    /// Another console takes them; `ack`: logind waits for
    /// [`Logind::pause_complete`].
    Pause { major: u32, minor: u32, ack: bool },
    /// The device is no longer ours: we released it, or it was unplugged.
    /// Says nothing about the session — logind sends it for every
    /// `ReleaseDevice`, after the call returns.
    Gone { major: u32, minor: u32 },
    /// Ours again, with a descriptor to use from now on.
    Resume { major: u32, minor: u32, fd: OwnedFd },
}

const BUS: &str = "org.freedesktop.login1";

/// logind on the system bus, for this process's session.
pub struct Login1 {
    session: Proxy<'static>,
    seat: Proxy<'static>,
}

impl Login1 {
    /// Become the controller of this process's session; its signals go to
    /// `signals` (and `wake` is called after each). Fails if the session
    /// has a controller already — the compositor before us, not gone yet.
    pub fn take_control(signals: Sender<Signal>, wake: impl Fn() + Send + 'static) -> Result<(Self, bool), String> {
        let bus = Connection::system().map_err(|e| format!("system bus: {e}"))?;
        let manager = Proxy::new(&bus, BUS, "/org/freedesktop/login1", "org.freedesktop.login1.Manager").map_err(|e| e.to_string())?;
        let path: OwnedObjectPath = manager.call("GetSessionByPID", &(std::process::id())).map_err(|e| format!("our session: {e}"))?;
        let session = Proxy::new_owned(bus.clone(), BUS.to_owned(), path.clone(), "org.freedesktop.login1.Session".to_owned()).map_err(|e| e.to_string())?;
        let (seat_id, seat_path): (String, OwnedObjectPath) = session.get_property("Seat").map_err(|e| format!("our seat: {e}"))?;
        let vt: u32 = session.get_property("VTNr").map_err(|e| format!("our console: {e}"))?;
        // An SSH login, a test, CI: no monitor and keyboard to hold.
        if !on_console(&seat_id, vt) {
            return Err("not a session on a console (no seat or no VT)".into());
        }
        let seat = Proxy::new_owned(bus.clone(), BUS.to_owned(), seat_path, "org.freedesktop.login1.Seat".to_owned()).map_err(|e| e.to_string())?;
        let active: bool = session.get_property("Active").map_err(|e| format!("whether the session is active: {e}"))?;
        // Subscribed before taking control: no pause can come in between.
        let stream = session.receive_all_signals().map_err(|e| format!("logind's signals: {e}"))?;
        let () = session.call("TakeControl", &(false)).map_err(|e| format!("TakeControl: {e}"))?;
        std::thread::Builder::new()
            .name("nova-hold-logind".into())
            .spawn(move || {
                for msg in stream {
                    let Some(signal) = read_signal(&msg) else { continue };
                    if signals.send(signal).is_err() {
                        return;
                    }
                    wake();
                }
            })
            .map_err(|e| format!("logind's signal thread: {e}"))?;
        Ok((Self { session, seat }, active))
    }
}

/// A session the seat is worth holding for: on a seat, on a VT.
fn on_console(seat: &str, vt: u32) -> bool {
    !seat.is_empty() && vt > 0
}

fn read_signal(msg: &zbus::Message) -> Option<Signal> {
    let header = msg.header();
    let body = msg.body();
    match header.member()?.as_str() {
        "PauseDevice" => {
            let (major, minor, kind): (u32, u32, String) = body.deserialize().ok()?;
            Some(match kind.as_str() {
                "gone" => Signal::Gone { major, minor },
                kind => Signal::Pause { major, minor, ack: kind == "pause" },
            })
        }
        "ResumeDevice" => {
            let (major, minor, fd): (u32, u32, zbus::zvariant::OwnedFd) = body.deserialize().ok()?;
            Some(Signal::Resume { major, minor, fd: fd.into() })
        }
        _ => None,
    }
}

impl Logind for Login1 {
    fn take_device(&self, major: u32, minor: u32) -> Result<(OwnedFd, bool), String> {
        let (fd, inactive): (zbus::zvariant::OwnedFd, bool) = self.session.call("TakeDevice", &(major, minor)).map_err(|e| format!("TakeDevice {major}:{minor}: {e}"))?;
        Ok((fd.into(), inactive))
    }

    fn release_device(&self, major: u32, minor: u32) -> Result<(), String> {
        self.session.call::<_, _, ()>("ReleaseDevice", &(major, minor)).map_err(|e| format!("ReleaseDevice {major}:{minor}: {e}"))
    }

    fn pause_complete(&self, major: u32, minor: u32) -> Result<(), String> {
        self.session.call::<_, _, ()>("PauseDeviceComplete", &(major, minor)).map_err(|e| format!("PauseDeviceComplete {major}:{minor}: {e}"))
    }

    fn switch_to(&self, vt: u32) -> Result<(), String> {
        self.seat.call::<_, _, ()>("SwitchTo", &(vt)).map_err(|e| format!("SwitchTo {vt}: {e}"))
    }

    fn active(&self) -> Result<bool, String> {
        self.session.get_property("Active").map_err(|e| format!("whether the session is active: {e}"))
    }

    fn release_control(&self) -> Result<(), String> {
        self.session.call::<_, _, ()>("ReleaseControl", &()).map_err(|e| format!("ReleaseControl: {e}"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_console_sessions_hold_the_seat() {
        assert!(super::on_console("seat0", 1));
        assert!(!super::on_console("", 0), "SSH");
        assert!(!super::on_console("seat0", 0), "a seat without a VT");
    }
}
