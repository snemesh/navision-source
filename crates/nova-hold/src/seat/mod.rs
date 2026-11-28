// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The seat this process holds for the compositor, so that the monitor
//! stays lit across its restarts (docs/adr/0001-screen-stays-on-restart.md,
//! variant b).
//!
//! This process is logind's controller of the session ([`logind`]); the
//! compositor asks it for its devices over the seatd protocol ([`wire`],
//! libseat's `seatd` backend, `SEATD_SOCK`). When a compositor goes, the
//! console stays in graphics mode and no other program gets the GPU: its
//! last frame stays on screen ([`card`]) until the next compositor, with a
//! GPU file of its own, flips its first.
//!
//! [`Seat`] is the bookkeeping, without sockets or the bus: what the client
//! asks, what logind tells, what goes back. [`server`] runs it.

mod card;
pub mod logind;
pub mod server;
mod wire;

use logind::{Logind, Signal};
use std::{
    collections::HashMap,
    os::fd::{AsFd, OwnedFd},
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
};
pub use wire::{Reply, Request};

/// The GPU's major device number (`DRM_MAJOR`).
const DRM_MAJOR: u32 = 226;

/// What goes back to the client: a reply and the descriptor it carries.
#[derive(Debug)]
pub struct Out {
    pub reply: Reply,
    pub fd: Option<OwnedFd>,
}

impl From<Reply> for Out {
    fn from(reply: Reply) -> Self {
        Self { reply, fd: None }
    }
}

/// A device the client opened.
struct Device {
    major: u32,
    minor: u32,
    fd: OwnedFd,
    /// Opened this many times (seatd counts too).
    opens: u32,
}

/// The session's seat for one client at a time.
pub struct Seat<L> {
    logind: L,
    /// The session is on screen (not another console).
    active: bool,
    /// A client has the seat open.
    open: bool,
    devices: HashMap<i32, Device>,
    next_id: i32,
    /// [`Reply::DisableSeat`] sent, its acknowledgement awaited.
    disabling: bool,
    /// The session came back while it was being disabled.
    enable_after: bool,
    /// Pauses logind waits to hear are complete.
    paused: Vec<(u32, u32)>,
    /// GPU files of compositors that are gone, kept open so that the
    /// kernel neither restores its console nor drops their last frame,
    /// until the next compositor has a GPU file of its own.
    retired: Vec<OwnedFd>,
    /// The folders whose devices are handed out.
    folders: &'static [&'static str],
    /// The client waits for replies to disable and switch (libseat 0.9).
    acks: bool,
}

/// GPUs and input devices: what a compositor opens through libseat.
const FOLDERS: &[&str] = &["/dev/dri", "/dev/input"];

impl<L: Logind> Seat<L> {
    /// `acks`: the client waits for replies to disable and switch
    /// ([`wire::client_acks`]).
    pub fn new(logind: L, active: bool, acks: bool) -> Self {
        Self { logind, active, open: false, devices: HashMap::new(), next_id: 1, disabling: false, enable_after: false, paused: Vec::new(), retired: Vec::new(), folders: FOLDERS, acks }
    }

    /// A client has the seat open: it has not closed it nor gone away.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The client's request: what goes back to it.
    pub fn request(&mut self, request: Request) -> Vec<Out> {
        match request {
            Request::OpenSeat => {
                if self.open {
                    return vec![Reply::Error(libc::EBUSY).into()];
                }
                self.open = true;
                // Asked, not remembered: between two clients nothing of
                // ours was taken, so no pause or resume told us.
                match self.logind.active() {
                    Ok(active) => self.active = active,
                    Err(err) => crate::note::note!("nova-hold: {err}"),
                }
                crate::note::note!("nova-hold: a compositor opens the seat (active {})", self.active);
                let mut out = vec![Reply::SeatOpened("seat0".into()).into()];
                if self.active {
                    out.push(Reply::EnableSeat.into());
                }
                out
            }
            Request::CloseSeat => {
                self.client_gone();
                vec![Reply::SeatClosed.into()]
            }
            Request::OpenDevice(path) => match self.open_device(&path) {
                Ok((id, fd)) => vec![Out { reply: Reply::DeviceOpened(id), fd: Some(fd) }],
                Err(errno) => vec![Reply::Error(errno).into()],
            },
            Request::CloseDevice(id) => match self.close_device(id) {
                Ok(()) => vec![Reply::DeviceClosed.into()],
                Err(errno) => vec![Reply::Error(errno).into()],
            },
            Request::DisableSeat => {
                if !self.disabling {
                    return vec![Reply::Error(libc::EINVAL).into()];
                }
                self.disabling = false;
                self.complete_pauses();
                let mut out = if self.acks { vec![Reply::SeatDisabled.into()] } else { Vec::new() };
                if std::mem::take(&mut self.enable_after) {
                    out.push(Reply::EnableSeat.into());
                }
                out
            }
            Request::SwitchSession(vt) => {
                let reply = match u32::try_from(vt).map_err(|e| e.to_string()).and_then(|vt| self.logind.switch_to(vt)) {
                    Ok(()) => Reply::SessionSwitched,
                    Err(err) => {
                        crate::note::note!("nova-hold: {err}");
                        Reply::Error(libc::EIO)
                    }
                };
                if self.acks {
                    vec![reply.into()]
                } else {
                    Vec::new()
                }
            }
            Request::Ping => vec![Reply::Pong.into()],
        }
    }

    fn open_device(&mut self, path: &Path) -> Result<(i32, OwnedFd), i32> {
        let errno = |e: std::io::Error| e.raw_os_error().unwrap_or(libc::ENOENT);
        // Resolved first: `/dev/input/../sda` is not an input device.
        let path = path.canonicalize().map_err(errno)?;
        if !self.folders.iter().any(|f| path.starts_with(f)) {
            return Err(libc::EPERM);
        }
        let meta = std::fs::metadata(&path).map_err(errno)?;
        if !meta.file_type().is_char_device() {
            return Err(libc::ENODEV);
        }
        self.open_checked(libc::major(meta.rdev()), libc::minor(meta.rdev()))
    }

    /// Device `major:minor`, taken from logind on its first open.
    fn open_checked(&mut self, major: u32, minor: u32) -> Result<(i32, OwnedFd), i32> {
        if let Some((&id, dev)) = self.devices.iter_mut().find(|(_, d)| (d.major, d.minor) == (major, minor)) {
            dev.opens += 1;
            return dev.fd.try_clone().map(|fd| (id, fd)).map_err(|e| e.raw_os_error().unwrap_or(libc::EIO));
        }
        let (fd, _inactive) = self.logind.take_device(major, minor).map_err(|err| {
            crate::note::note!("nova-hold: {err}");
            libc::EACCES
        })?;
        if major == DRM_MAJOR && !self.retired.is_empty() {
            // The new compositor has its own GPU file: the old ones go,
            // and with them all they held but the frame on screen.
            self.retired.clear();
        }
        let copy = fd.try_clone().map_err(|e| e.raw_os_error().unwrap_or(libc::EIO))?;
        let id = self.next_id;
        self.next_id += 1;
        self.devices.insert(id, Device { major, minor, fd, opens: 1 });
        Ok((id, copy))
    }

    fn close_device(&mut self, id: i32) -> Result<(), i32> {
        let dev = self.devices.get_mut(&id).ok_or(libc::EBADF)?;
        dev.opens -= 1;
        if dev.opens == 0 {
            let dev = self.devices.remove(&id).expect("found above");
            if let Err(err) = self.logind.release_device(dev.major, dev.minor) {
                crate::note::note!("nova-hold: {err}");
            }
        }
        Ok(())
    }

    /// The client closed the seat or went away (a restart, a crash): its
    /// GPU's frame stays on screen and its file open until the next
    /// compositor's; its other devices go back to logind.
    pub fn client_gone(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.disabling = false;
        self.enable_after = false;
        self.complete_pauses();
        for (_, dev) in self.devices.drain() {
            if dev.major == DRM_MAJOR {
                let left = card::leave_on_screen(dev.fd.as_fd());
                crate::note::note!("nova-hold: the compositor is gone; {left} monitor(s) keep its last frame");
            }
            if let Err(err) = self.logind.release_device(dev.major, dev.minor) {
                crate::note::note!("nova-hold: {err}");
            }
            if dev.major == DRM_MAJOR {
                self.retired.push(dev.fd);
            }
        }
    }

    /// What logind told: what goes to the client, if there is one.
    pub fn signal(&mut self, signal: Signal) -> Vec<Out> {
        // Each one, for the next time a seat goes wrong: they are few.
        crate::note::note!("nova-hold: logind says {signal:?} (client {}, active {})", if self.open { "open" } else { "none" }, self.active);
        match signal {
            Signal::Gone { major, minor } => {
                // A device we gave back (a compositor went), or one pulled
                // out: the client hears of the latter from udev.
                crate::note::note!("nova-hold: device {major}:{minor} is gone");
                Vec::new()
            }
            Signal::Pause { major, minor, ack } if !self.holds(major, minor) => {
                // Not the client's (any more): nothing to stop.
                if ack {
                    if let Err(err) = self.logind.pause_complete(major, minor) {
                        crate::note::note!("nova-hold: {err}");
                    }
                }
                Vec::new()
            }
            Signal::Pause { major, minor, ack } => {
                self.active = false;
                if ack {
                    self.paused.push((major, minor));
                }
                if !self.open {
                    self.complete_pauses();
                    return Vec::new();
                }
                self.enable_after = false;
                if self.disabling {
                    return Vec::new();
                }
                self.disabling = true;
                crate::note::note!("nova-hold: the compositor is told to let go of its devices");
                vec![Reply::DisableSeat.into()]
            }
            Signal::Resume { major, minor, fd } => {
                if let Some(dev) = self.devices.values_mut().find(|d| (d.major, d.minor) == (major, minor)) {
                    dev.fd = fd;
                }
                if major != DRM_MAJOR || self.active {
                    return Vec::new();
                }
                self.active = true;
                if !self.open {
                    Vec::new()
                } else if self.disabling {
                    self.enable_after = true;
                    Vec::new()
                } else {
                    vec![Reply::EnableSeat.into()]
                }
            }
        }
    }

    fn holds(&self, major: u32, minor: u32) -> bool {
        self.devices.values().any(|d| (d.major, d.minor) == (major, minor))
    }

    fn complete_pauses(&mut self) {
        for (major, minor) in std::mem::take(&mut self.paused) {
            if let Err(err) = self.logind.pause_complete(major, minor) {
                crate::note::note!("nova-hold: {err}");
            }
        }
    }

    /// Let go of everything and of the session's control: logind takes the
    /// console back, and compositors open their devices through it again.
    pub fn give_up(&mut self) {
        self.client_gone();
        self.retired.clear();
        if let Err(err) = self.logind.release_control() {
            crate::note::note!("nova-hold: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use fake::Fake;

    fn replies(out: Vec<Out>) -> Vec<Reply> {
        out.into_iter().map(|o| o.reply).collect()
    }

    /// `/dev/null` stands for a device logind would give: 1:3.
    fn seat(active: bool) -> (Seat<Fake>, Fake) {
        let fake = Fake::default();
        *fake.1.lock().unwrap() = active;
        (Seat::new(fake.clone(), active, true), fake)
    }

    /// A device of `seat` as the GPU, so the GPU's handover runs on it.
    fn as_gpu(seat: &mut Seat<Fake>, id: i32) {
        seat.devices.get_mut(&id).unwrap().major = DRM_MAJOR;
    }

    #[test]
    fn an_active_seat_is_enabled_as_it_opens() {
        let (mut s, _) = seat(true);
        assert_eq!(replies(s.request(Request::OpenSeat)), [Reply::SeatOpened("seat0".into()), Reply::EnableSeat]);
        assert_eq!(replies(s.request(Request::OpenSeat)), [Reply::Error(libc::EBUSY)], "one client at a time");
        let (mut s, _) = seat(false);
        assert_eq!(replies(s.request(Request::OpenSeat)), [Reply::SeatOpened("seat0".into())], "enabled when it comes back");
    }

    #[test]
    fn only_gpus_and_input_devices_are_handed_out() {
        let (mut s, fake) = seat(true);
        s.request(Request::OpenSeat);
        assert_eq!(replies(s.request(Request::OpenDevice("/etc/passwd".into()))), [Reply::Error(libc::EPERM)]);
        assert_eq!(replies(s.request(Request::OpenDevice("/dev/input/../null".into()))), [Reply::Error(libc::EPERM)], "resolved first");
        assert_eq!(replies(s.request(Request::OpenDevice("/dev/input/nothing-here".into()))), [Reply::Error(libc::ENOENT)]);
        assert!(fake.calls().is_empty(), "logind was not asked");
    }

    #[test]
    fn a_device_opened_twice_is_taken_once_and_released_with_its_last_close() {
        let (mut s, fake) = seat(true);
        s.request(Request::OpenSeat);
        // /dev/null is under neither folder; open it the way the server would.
        let (a, _) = s.open_null();
        let (b, _) = s.open_null();
        assert_eq!(a, b);
        assert_eq!(fake.calls(), ["take 1:3"]);
        assert_eq!(replies(s.request(Request::CloseDevice(a))), [Reply::DeviceClosed]);
        assert!(fake.calls().is_empty());
        assert_eq!(replies(s.request(Request::CloseDevice(a))), [Reply::DeviceClosed]);
        assert_eq!(fake.calls(), ["release 1:3"]);
        assert_eq!(replies(s.request(Request::CloseDevice(a))), [Reply::Error(libc::EBADF)]);
    }

    #[test]
    fn a_console_switch_waits_for_the_client_to_let_go() {
        let (mut s, fake) = seat(true);
        s.request(Request::OpenSeat);
        let (gpu, _) = s.open_null();
        as_gpu(&mut s, gpu);
        fake.calls();
        assert_eq!(replies(s.signal(Signal::Pause { major: DRM_MAJOR, minor: 3, ack: true })), [Reply::DisableSeat]);
        assert_eq!(replies(s.signal(Signal::Pause { major: 13, minor: 64, ack: false })), [], "asked once");
        assert!(fake.calls().is_empty(), "logind waits");
        assert_eq!(replies(s.request(Request::DisableSeat)), [Reply::SeatDisabled]);
        assert_eq!(fake.calls(), ["paused 226:3"]);
        let back = std::fs::File::open("/dev/null").unwrap().into();
        assert_eq!(replies(s.signal(Signal::Resume { major: DRM_MAJOR, minor: 3, fd: back })), [Reply::EnableSeat]);
    }

    #[test]
    fn coming_back_before_letting_go_enables_after_the_acknowledgement() {
        let (mut s, _) = seat(true);
        s.request(Request::OpenSeat);
        let (gpu, _) = s.open_null();
        as_gpu(&mut s, gpu);
        s.signal(Signal::Pause { major: DRM_MAJOR, minor: 3, ack: true });
        let back = std::fs::File::open("/dev/null").unwrap().into();
        assert_eq!(replies(s.signal(Signal::Resume { major: DRM_MAJOR, minor: 3, fd: back })), []);
        assert_eq!(replies(s.request(Request::DisableSeat)), [Reply::SeatDisabled, Reply::EnableSeat]);
    }

    #[test]
    fn an_older_libseat_gets_no_reply_to_what_it_does_not_wait_for() {
        let fake = Fake::default();
        let mut s = Seat::new(fake.clone(), true, false);
        s.request(Request::OpenSeat);
        let (gpu, _) = s.open_null();
        as_gpu(&mut s, gpu);
        fake.calls();
        s.signal(Signal::Pause { major: DRM_MAJOR, minor: 3, ack: true });
        assert_eq!(replies(s.request(Request::DisableSeat)), [], "0.8 does not read it");
        assert_eq!(replies(s.request(Request::SwitchSession(7))), []);
        assert_eq!(fake.calls(), ["paused 226:3", "vt 7"]);
    }

    #[test]
    fn pauses_with_no_client_are_completed_at_once() {
        let (mut s, fake) = seat(true);
        assert!(s.signal(Signal::Pause { major: DRM_MAJOR, minor: 3, ack: true }).is_empty());
        assert_eq!(fake.calls(), ["paused 226:3"]);
        let back = std::fs::File::open("/dev/null").unwrap().into();
        assert!(s.signal(Signal::Resume { major: DRM_MAJOR, minor: 3, fd: back }).is_empty());
        assert_eq!(replies(s.request(Request::OpenSeat)), [Reply::SeatOpened("seat0".into()), Reply::EnableSeat]);
    }

    #[test]
    fn the_gpu_file_of_a_gone_compositor_stays_open_until_the_next_takes_its_own() {
        let (mut s, fake) = seat(true);
        s.request(Request::OpenSeat);
        let (gpu, _) = s.open_null();
        as_gpu(&mut s, gpu);
        fake.calls();
        s.client_gone();
        assert_eq!(fake.calls(), ["release 226:3"], "back to logind");
        assert_eq!(s.retired.len(), 1, "but still open: the console stays out");
        s.request(Request::OpenSeat);
        s.retired_gpu_taken();
        assert!(s.retired.is_empty());
    }

    /// 2026-10-27, live: logind answers each ReleaseDevice of the gone
    /// compositor with PauseDevice "gone", and they came after the next one
    /// had opened the seat — it was disabled and never enabled again.
    #[test]
    fn devices_given_back_do_not_pause_the_next_compositor() {
        let (mut s, fake) = seat(true);
        s.request(Request::OpenSeat);
        let (gpu, _) = s.open_null();
        as_gpu(&mut s, gpu);
        s.client_gone();
        assert_eq!(replies(s.request(Request::OpenSeat)), [Reply::SeatOpened("seat0".into()), Reply::EnableSeat]);
        s.open_checked(DRM_MAJOR, 1).unwrap();
        fake.calls();
        assert_eq!(replies(s.signal(Signal::Gone { major: DRM_MAJOR, minor: 3 })), []);
        assert_eq!(replies(s.signal(Signal::Gone { major: 13, minor: 64 })), []);
        // A late pause of a device the client no longer has: answered, not passed on.
        assert_eq!(replies(s.signal(Signal::Pause { major: 13, minor: 65, ack: true })), []);
        assert_eq!(fake.calls(), ["paused 13:65"]);
        assert!(s.active, "the session is still on screen");
        // A real pause of what it holds still disables it.
        assert_eq!(replies(s.signal(Signal::Pause { major: DRM_MAJOR, minor: 1, ack: true })), [Reply::DisableSeat]);
    }

    #[test]
    fn a_seat_opened_while_another_console_has_the_screen_waits_for_it() {
        let (mut s, fake) = seat(true);
        *fake.1.lock().unwrap() = false;
        assert_eq!(replies(s.request(Request::OpenSeat)), [Reply::SeatOpened("seat0".into())], "logind is asked, not the memory");
    }

    #[test]
    fn a_pause_waiting_when_the_client_goes_is_completed() {
        let (mut s, fake) = seat(true);
        s.request(Request::OpenSeat);
        s.signal(Signal::Pause { major: DRM_MAJOR, minor: 3, ack: true });
        s.client_gone();
        assert_eq!(fake.calls(), ["paused 226:3"]);
    }

    #[test]
    fn giving_up_hands_the_session_back() {
        let (mut s, fake) = seat(true);
        s.request(Request::OpenSeat);
        s.open_null();
        fake.calls();
        s.give_up();
        assert_eq!(fake.calls(), ["release 1:3", "release control"]);
    }

    impl Seat<Fake> {
        /// Open /dev/null (1:3) past the folder check.
        fn open_null(&mut self) -> (i32, OwnedFd) {
            self.open_checked(1, 3).unwrap()
        }

        /// A compositor's GPU open, past the folder check.
        fn retired_gpu_taken(&mut self) {
            let (id, _) = self.open_checked(DRM_MAJOR, 1).unwrap();
            assert!(id > 0);
        }
    }
}

/// logind as a list of what it was asked, for the tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::logind::Logind;
    use std::{
        os::fd::OwnedFd,
        sync::{Arc, Mutex},
    };

    /// What it was asked, and whether the session is active.
    #[derive(Clone)]
    pub struct Fake(Arc<Mutex<Vec<String>>>, pub Arc<Mutex<bool>>);

    impl Default for Fake {
        fn default() -> Self {
            Self(Arc::default(), Arc::new(Mutex::new(true)))
        }
    }

    impl Fake {
        /// What it was asked since the last call.
        pub fn calls(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }

        fn note(&self, call: String) {
            self.0.lock().unwrap().push(call);
        }
    }

    impl Logind for Fake {
        /// `/dev/null` stands for every device.
        fn take_device(&self, major: u32, minor: u32) -> Result<(OwnedFd, bool), String> {
            self.note(format!("take {major}:{minor}"));
            Ok((std::fs::File::open("/dev/null").unwrap().into(), false))
        }
        fn release_device(&self, major: u32, minor: u32) -> Result<(), String> {
            self.note(format!("release {major}:{minor}"));
            Ok(())
        }
        fn pause_complete(&self, major: u32, minor: u32) -> Result<(), String> {
            self.note(format!("paused {major}:{minor}"));
            Ok(())
        }
        fn switch_to(&self, vt: u32) -> Result<(), String> {
            self.note(format!("vt {vt}"));
            Ok(())
        }
        fn release_control(&self) -> Result<(), String> {
            self.note("release control".into());
            Ok(())
        }
        fn active(&self) -> Result<bool, String> {
            Ok(*self.1.lock().unwrap())
        }
    }
}
