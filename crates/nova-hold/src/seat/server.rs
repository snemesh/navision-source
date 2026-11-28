// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The seat's own thread: the seatd socket the compositor connects to,
//! logind's signals, and a request to give the seat up. It sleeps in
//! `poll` until one of them has something; nothing ticks.

use super::{
    logind::{Login1, Logind, Signal},
    wire, Seat,
};
use std::{
    io::{self, Read},
    os::{
        fd::{AsFd, AsRawFd},
        unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread::JoinHandle,
};

/// A client's requests are a few bytes each; one that sends more without
/// a whole request in it speaks something else.
const MAX_PENDING: usize = 4096;

/// The seat, served to the compositor while this lives.
pub struct Holder {
    path: PathBuf,
    give_up: Sender<Sender<()>>,
    wake: UnixStream,
    thread: Option<JoinHandle<()>>,
}

impl Holder {
    /// Take the session's control from logind and serve its devices at
    /// `<socket>.seat` in `runtime`, next to the Wayland socket it goes
    /// with. Fails, and leaves logind to the compositor, if any of it
    /// cannot be done.
    pub fn start(runtime: &Path, socket: &str) -> Result<Self, String> {
        let acks = wire::client_acks().ok_or("cannot tell which libseat the compositor loads")?;
        let path = runtime.join(format!("{socket}.seat"));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|e| format!("{}: {e}", path.display()))?;
        let (wake, woken) = UnixStream::pair().map_err(|e| format!("wake pipe: {e}"))?;
        woken.set_nonblocking(true).map_err(|e| e.to_string())?;
        let (signals, signals_rx) = mpsc::channel();
        let waker = wake.try_clone().map_err(|e| e.to_string())?;
        let (logind, active) = Login1::take_control(signals, move || {
            let _ = io::Write::write_all(&mut &waker, &[1]);
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&path);
        })?;
        let (give_up, give_up_rx) = mpsc::channel();
        let seat = Seat::new(logind, active, acks);
        let thread = std::thread::Builder::new()
            .name("nova-hold-seat".into())
            .spawn(move || serve(seat, listener, woken, signals_rx, give_up_rx, our_child))
            .map_err(|e| format!("the seat's thread: {e}"))?;
        Ok(Self { path, give_up, wake, thread: Some(thread) })
    }

    /// `SEATD_SOCK` for the compositor.
    pub fn socket(&self) -> &Path {
        &self.path
    }
}

impl Drop for Holder {
    /// The session's control goes back to logind; returns once it has.
    fn drop(&mut self) {
        let (done, wait) = mpsc::channel();
        if self.give_up.send(done).is_ok() && io::Write::write_all(&mut &self.wake, &[1]).is_ok() {
            let _ = wait.recv();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// `welcome`: whether a connecting client may have the seat.
fn serve<L: Logind>(mut seat: Seat<L>, listener: UnixListener, woken: UnixStream, signals: Receiver<Signal>, give_up: Receiver<Sender<()>>, welcome: fn(&UnixStream) -> bool) {
    let mut client: Option<(UnixStream, Vec<u8>)> = None;
    loop {
        let mut fds = vec![poll_fd(listener.as_fd()), poll_fd(woken.as_fd())];
        if let Some((stream, _)) = &client {
            fds.push(poll_fd(stream.as_fd()));
        }
        // SAFETY: `fds` holds pollfds of descriptors alive across the call.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) };
        if n < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            crate::note::note!("nova-hold: the seat stops: poll: {}", io::Error::last_os_error());
            seat.give_up();
            return;
        }
        if fds[1].revents != 0 {
            let mut drain = [0u8; 64];
            while matches!((&woken).read(&mut drain), Ok(n) if n > 0) {}
            if let Ok(done) = give_up.try_recv() {
                crate::note::note!("nova-hold: the seat goes back to logind");
                seat.give_up();
                let _ = done.send(());
                return;
            }
            while let Ok(signal) = signals.try_recv() {
                let out = seat.signal(signal);
                deliver(&mut client, &mut seat, out);
            }
        }
        if client.is_some() && fds.get(2).is_some_and(|f| f.revents != 0) {
            read_client(&mut client, &mut seat);
        }
        if fds[0].revents != 0 {
            match listener.accept() {
                // One that closed its seat is done with it, though its end of
                // the socket may stay open a while: a child the compositor
                // forked holds a copy until it execs (#2172). It does not keep
                // the next compositor out.
                Ok((stream, _)) if (client.is_none() || !seat.is_open()) && welcome(&stream) => client = Some((stream, Vec::new())),
                // Another program, or a second client while one holds the seat: refused.
                Ok(_) => {}
                Err(err) => crate::note::note!("nova-hold: the seat cannot accept: {err}"),
            }
        }
    }
}

fn poll_fd(fd: std::os::fd::BorrowedFd) -> libc::pollfd {
    libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }
}

/// Requests of the client as they come; it is gone at the end of its stream.
fn read_client<L: Logind>(client: &mut Option<(UnixStream, Vec<u8>)>, seat: &mut Seat<L>) {
    let Some((stream, buf)) = client else { return };
    let mut chunk = [0u8; 512];
    let n = match stream.read(&mut chunk) {
        Ok(n) => n,
        Err(err) if err.kind() == io::ErrorKind::Interrupted => return,
        Err(_) => 0,
    };
    if n == 0 {
        seat.client_gone();
        *client = None;
        return;
    }
    buf.extend_from_slice(&chunk[..n]);
    loop {
        let Some((_, buf)) = client.as_mut() else { return };
        match wire::parse(buf) {
            Ok(Some((request, used))) => {
                buf.drain(..used);
                let out = seat.request(request);
                deliver(client, seat, out);
            }
            Ok(None) if buf.len() <= MAX_PENDING => return,
            Ok(None) | Err(_) => {
                crate::note::note!("nova-hold: the seat's client speaks something else; it is let go");
                seat.client_gone();
                *client = None;
                return;
            }
        }
    }
}

fn deliver<L: Logind>(client: &mut Option<(UnixStream, Vec<u8>)>, seat: &mut Seat<L>, out: Vec<super::Out>) {
    let Some((stream, _)) = client else { return };
    for o in out {
        if let Err(err) = wire::send(stream.as_fd(), &wire::encode(&o.reply), o.fd.as_ref().map(|f| f.as_fd())) {
            crate::note::note!("nova-hold: the seat's client is gone: {err}");
            seat.client_gone();
            *client = None;
            return;
        }
    }
}

/// The client is the compositor this process started (its child), not
/// another program of the user's.
fn our_child(stream: &UnixStream) -> bool {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED fills a ucred of `len` bytes.
    let r = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    r == 0 && parent_of(cred.pid) == Some(std::process::id())
}

fn parent_of(pid: i32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parent_in_stat(&stat)
}

/// The fourth field of `/proc/PID/stat`; the name in parentheses may hold
/// spaces and parentheses itself.
fn parent_in_stat(stat: &str) -> Option<u32> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seat::fake::Fake;
    use std::sync::{Arc, Mutex};

    /// The system's libseat, through its `seatd` backend, against our seat
    /// with a fake logind: the protocol as libseat really speaks it.
    #[test]
    fn libseat_opens_the_seat_takes_a_device_and_lets_go_on_a_pause() {
        let dir = std::env::temp_dir().join(format!("nova-hold-seat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("seat");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let (wake, woken) = UnixStream::pair().unwrap();
        woken.set_nonblocking(true).unwrap();
        let (signals, signals_rx) = mpsc::channel();
        let (give_up, give_up_rx) = mpsc::channel();
        let fake = Fake::default();
        let mut seat = Seat::new(fake.clone(), true, wire::client_acks().expect("libseat"));
        seat.folders = &["/dev/null"];
        let server = std::thread::spawn(move || serve(seat, listener, woken, signals_rx, give_up_rx, |_| true));

        // SAFETY: no other test reads these variables, and libseat reads
        // them once, in this thread, as it opens the seat.
        unsafe {
            std::env::set_var("LIBSEAT_BACKEND", "seatd");
            std::env::set_var("SEATD_SOCK", &path);
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let mut client = libseat::Seat::open(move |seat, event| {
            seen.lock().unwrap().push(format!("{event:?}"));
            if matches!(event, libseat::SeatEvent::Disable) {
                seat.disable().unwrap();
            }
        })
        .expect("libseat opens our seat");
        // libseat 0.8 may read the enable after the seat's reply, in a
        // packet of its own: wait for it rather than look once.
        let seen = |n: usize| events.lock().map(|e| e.len() >= n).unwrap_or(true);
        while !seen(1) {
            client.dispatch(-1).unwrap();
        }
        assert_eq!(client.name(), "seat0");
        // Copied out first: a failed assert must not poison the lock.
        let got = events.lock().unwrap().clone();
        assert_eq!(got, ["Enable"], "the session is active");

        let device = client.open_device(&"/dev/null").expect("a device through our seat");
        use std::os::fd::AsFd;
        assert!(device.as_fd().as_raw_fd() >= 0);
        assert_eq!(fake.calls(), ["take 1:3"]);

        // Another console takes the session: libseat hears, lets go, says so.
        signals.send(Signal::Pause { major: 1, minor: 3, ack: true }).unwrap();
        io::Write::write_all(&mut &wake, &[1]).unwrap();
        while !seen(2) {
            client.dispatch(-1).unwrap();
        }
        let got = events.lock().unwrap().clone();
        assert_eq!(got[1], "Disable");
        client.close_device(device).unwrap();
        assert_eq!(fake.calls(), ["paused 1:3", "release 1:3"]);

        drop(client);

        // The next compositor opens the seat; logind's "gone" for the devices
        // of the one before come after it, as they did live on 2026-10-27
        // (the screen froze: the compositor was disabled and never enabled).
        let next_events = Arc::new(Mutex::new(Vec::new()));
        let seen_next = next_events.clone();
        let mut next = libseat::Seat::open(move |_, event| seen_next.lock().unwrap().push(format!("{event:?}"))).expect("the next compositor opens the seat");
        while next_events.lock().map(|e| e.is_empty()).unwrap_or(false) {
            next.dispatch(-1).unwrap();
        }
        signals.send(Signal::Gone { major: 1, minor: 3 }).unwrap();
        signals.send(Signal::Pause { major: 1, minor: 3, ack: true }).unwrap();
        io::Write::write_all(&mut &wake, &[1]).unwrap();
        // A request's round trip: the server read the signals before it.
        let device = next.open_device(&"/dev/null").expect("a device for the next compositor");
        next.dispatch(0).unwrap();
        let got = next_events.lock().unwrap().clone();
        assert_eq!(got, ["Enable"], "the next compositor stays enabled");
        next.close_device(device).unwrap();
        drop(next);

        let (done, wait) = mpsc::channel();
        give_up.send(done).unwrap();
        io::Write::write_all(&mut &wake, &[1]).unwrap();
        wait.recv().unwrap();
        server.join().unwrap();
        assert_eq!(fake.calls().last().map(String::as_str), Some("release control"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A request as libseat writes it; an error if the server let go.
    fn request(stream: &UnixStream, opcode: u16) -> io::Result<()> {
        let mut bytes = opcode.to_ne_bytes().to_vec();
        bytes.extend_from_slice(&0u16.to_ne_bytes());
        io::Write::write_all(&mut &*stream, &bytes)
    }

    /// The opcode of the next message; `None` at the end of the stream.
    fn reply(stream: &UnixStream) -> Option<u16> {
        let mut head = [0u8; 4];
        (&*stream).read_exact(&mut head).ok()?;
        let mut body = vec![0u8; u16::from_ne_bytes([head[2], head[3]]) as usize];
        (&*stream).read_exact(&mut body).ok()?;
        Some(u16::from_ne_bytes([head[0], head[1]]))
    }

    /// The compositor closes its seat and exits while a child it forked has
    /// not exec'd yet: its end of the socket lives on in that child, and the
    /// next compositor connects before the server reads its end (#2172).
    #[test]
    fn a_client_that_closed_its_seat_does_not_keep_the_next_one_out() {
        const SEAT_OPENED: u16 = 0x8001;
        const SEAT_CLOSED: u16 = 0x8002;
        let dir = std::env::temp_dir().join(format!("nova-hold-next-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("seat");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let (wake, woken) = UnixStream::pair().unwrap();
        woken.set_nonblocking(true).unwrap();
        let (_signals, signals_rx) = mpsc::channel();
        let (give_up, give_up_rx) = mpsc::channel();
        let fake = Fake::default();
        *fake.1.lock().unwrap() = false;
        let seat = Seat::new(fake.clone(), false, true);
        let server = std::thread::spawn(move || serve(seat, listener, woken, signals_rx, give_up_rx, |_| true));

        let before = UnixStream::connect(&path).unwrap();
        request(&before, 1).unwrap();
        assert_eq!(reply(&before), Some(SEAT_OPENED));
        request(&before, 2).unwrap();
        assert_eq!(reply(&before), Some(SEAT_CLOSED));
        // `before` stays open, as the forked child's copy of it does.
        let next = UnixStream::connect(&path).unwrap();
        request(&next, 1).unwrap();
        assert_eq!(reply(&next), Some(SEAT_OPENED), "the next compositor has the seat");
        // While it holds the seat, another one is still refused.
        let third = UnixStream::connect(&path).unwrap();
        // Let go of at once: its request may find the socket closed already.
        let _ = request(&third, 1);
        assert_eq!(reply(&third), None, "a second client while one holds the seat");
        drop(before);

        let (done, wait) = mpsc::channel();
        give_up.send(done).unwrap();
        io::Write::write_all(&mut &wake, &[1]).unwrap();
        wait.recv().unwrap();
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_parent_is_read_past_the_name() {
        assert_eq!(super::parent_in_stat("1234 (nova-comp) S 77 1234 1234 0"), Some(77));
        assert_eq!(super::parent_in_stat("9 (a) b) c) R 5 9"), Some(5));
        assert_eq!(super::parent_in_stat("garbage"), None);
    }

    #[test]
    fn this_process_is_its_childs_parent() {
        let me = std::process::id();
        let parent = super::parent_of(me as i32).expect("our own stat");
        assert_ne!(parent, me);
    }
}
