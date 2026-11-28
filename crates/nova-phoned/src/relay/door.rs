// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The owner's door: how the relay hands the owner a new connection over its
//! one inherited descriptor, and what the owner says back. Behind traits, so a
//! seqpacket door or a door where the owner hands out descriptors can replace
//! the SCM_RIGHTS adapter here without touching the relay.
//!
//! Wire of [`ScmDoor`] (a connected `AF_UNIX`/`SOCK_STREAM` socket), fixed
//! 9-byte records, tag + big-endian u64 connection id:
//! - relay → owner `C id` with one descriptor (SCM_RIGHTS): the owner's end of
//!   a fresh socketpair carrying that connection's bytes, untouched;
//! - owner → relay `A id`: the owner admitted `id` (TLS and its proof done), so
//!   the pre-authentication deadline no longer applies.
//!
//! The owner ends a connection — refusal, revoke, its own close — by closing its
//! end: the relay then cuts the TCP connection whole (no half-close from the
//! owner's side; TLS has close_notify for an orderly end). Closing the door ends
//! the relay. Sending waits a bounded time ([`DOOR_SEND_LIMIT`]): an owner that
//! stops reading its door is a failed owner, and the relay leaves.

use std::{
    io::{self, Read},
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::{Duration, Instant},
};

use super::admission::Id;

/// One record on the door.
pub const RECORD: usize = 9;
/// Tag of «new connection» (relay → owner).
pub const CONNECTION: u8 = b'C';
/// Tag of «admitted» (owner → relay).
pub const ADMITTED: u8 = b'A';

/// How long one record may wait for room on the door. The owner is a local
/// process that reads its door on a thread of its own: a record is taken in
/// microseconds, and the socket buffer holds many. Room missing for 10 s means
/// the owner stopped reading (hung, stopped, or hostile to its own relay) —
/// even a machine busy with a build or `apt upgrade` schedules a reader within
/// that. Then the relay says so and leaves, cutting every connection; the owner
/// starts it again when it is able to serve. `--door-limit-secs` overrides it.
pub const DOOR_SEND_LIMIT: Duration = Duration::from_secs(10);

/// What the owner said.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Admitted(Id),
    /// A record of another kind: a newer owner; ignored, never parsed further.
    Unknown(u8),
}

/// Handing new connections to the owner.
pub trait Door: Send {
    /// Give the owner `end`, its side of connection `id`, waiting for room at
    /// most the door's limit; `TimedOut` when the owner did not take it.
    fn hand(&mut self, id: Id, end: UnixStream) -> io::Result<()>;
    /// What shuts the door both ways from any thread (the relay leaving): a
    /// blocked [`Door::hand`] and the reader of [`Events`] return at once.
    fn stopper(&self) -> io::Result<Box<dyn Fn() + Send + Sync>>;
}

/// What the owner says, read on its own thread.
pub trait Events: Send {
    /// The next event; `None` when the door closed or failed — the relay ends.
    fn next(&mut self) -> Option<Event>;
}

pub fn encode(tag: u8, id: Id) -> [u8; RECORD] {
    let mut record = [0; RECORD];
    record[0] = tag;
    record[1..].copy_from_slice(&id.to_be_bytes());
    record
}

pub fn decode(record: [u8; RECORD]) -> Event {
    let id = Id::from_be_bytes(record[1..].try_into().expect("8 bytes"));
    match record[0] {
        ADMITTED => Event::Admitted(id),
        other => Event::Unknown(other),
    }
}

/// The door as one inherited unix stream socket, descriptors by SCM_RIGHTS.
pub struct ScmDoor {
    door: UnixStream,
    limit: Duration,
}

/// The reading half of [`ScmDoor`].
pub struct ScmEvents(UnixStream);

impl ScmDoor {
    /// Both halves of `door`.
    pub fn split(door: UnixStream, limit: Duration) -> io::Result<(Self, ScmEvents)> {
        let events = door.try_clone()?;
        Ok((Self { door, limit }, ScmEvents(events)))
    }
}

/// Wait until `fd` has room to write, at most until `deadline`.
fn writable(fd: std::os::fd::RawFd, limit: Duration) -> io::Result<()> {
    let deadline = Instant::now() + limit;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            let what = format!("the owner did not take a connection from its door within {} s", limit.as_secs_f32());
            return Err(io::Error::new(io::ErrorKind::TimedOut, what));
        }
        let mut fds = [libc::pollfd { fd, events: libc::POLLOUT, revents: 0 }];
        let ms = left.as_millis().clamp(1, libc::c_int::MAX as u128) as libc::c_int;
        // SAFETY: one pollfd for a descriptor the door owns.
        match unsafe { libc::poll(fds.as_mut_ptr(), 1, ms) } {
            // Room, or the peer is gone: the send below tells which.
            n if n > 0 => return Ok(()),
            0 => {}
            _ => {
                let err = io::Error::last_os_error();
                if err.kind() != io::ErrorKind::Interrupted {
                    return Err(err);
                }
            }
        }
    }
}

impl Door for ScmDoor {
    fn hand(&mut self, id: Id, end: UnixStream) -> io::Result<()> {
        // Only this thread writes the door, so room seen by poll stays: a stream
        // socket reports POLLOUT with three quarters of its buffer free, far
        // more than one 9-byte record, and the blocking send cannot stall.
        writable(self.door.as_raw_fd(), self.limit)?;
        nova_keep::fds::send_fd(&self.door, &encode(CONNECTION, id), end.as_raw_fd())
        // `end` closes here: from now on only the owner holds it.
    }

    fn stopper(&self) -> io::Result<Box<dyn Fn() + Send + Sync>> {
        let door = self.door.try_clone()?;
        Ok(Box::new(move || drop(door.shutdown(std::net::Shutdown::Both))))
    }
}

impl Events for ScmEvents {
    fn next(&mut self) -> Option<Event> {
        // A plain read: a descriptor the owner might attach is discarded and
        // closed by the kernel, the relay never takes one from the door.
        let mut record = [0; RECORD];
        self.0.read_exact(&mut record).ok().map(|()| decode(record))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn records_round_trip_and_unknown_tags_stay_unknown() {
        assert_eq!(decode(encode(ADMITTED, 7)), Event::Admitted(7));
        assert_eq!(decode(encode(b'X', u64::MAX)), Event::Unknown(b'X'));
        assert_eq!(encode(CONNECTION, 1), [b'C', 0, 0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn owner_gets_a_working_end_and_admits_it() {
        let (relay, mut owner) = UnixStream::pair().unwrap();
        let (mut door, mut events) = ScmDoor::split(relay, DOOR_SEND_LIMIT).unwrap();
        let (mut ours, end) = UnixStream::pair().unwrap();
        door.hand(5, end).unwrap();
        let mut record = [0; RECORD];
        let (n, fd) = nova_keep::fds::recv_fd(&owner, &mut record).unwrap();
        assert_eq!((n, record), (RECORD, encode(CONNECTION, 5)));
        let mut theirs = UnixStream::from(fd.expect("a descriptor came with the record"));
        ours.write_all(b"ping").unwrap();
        let mut got = [0; 4];
        theirs.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"ping");
        owner.write_all(&encode(ADMITTED, 5)).unwrap();
        assert_eq!(events.next(), Some(Event::Admitted(5)));
        drop(owner);
        assert_eq!(events.next(), None, "a closed door ends the events");
    }

    #[test]
    fn a_torn_record_is_the_end_not_a_guess() {
        let (relay, mut owner) = UnixStream::pair().unwrap();
        let (_door, mut events) = ScmDoor::split(relay, DOOR_SEND_LIMIT).unwrap();
        owner.write_all(&[ADMITTED, 0, 0]).unwrap();
        drop(owner);
        assert_eq!(events.next(), None);
    }

    #[test]
    fn handing_on_a_closed_door_fails() {
        let (relay, owner) = UnixStream::pair().unwrap();
        drop(owner);
        let (mut door, _events) = ScmDoor::split(relay, DOOR_SEND_LIMIT).unwrap();
        assert!(door.hand(1, UnixStream::pair().unwrap().0).is_err());
    }

    #[test]
    fn an_owner_that_stops_reading_times_out_within_the_limit() {
        let (relay, _owner) = UnixStream::pair().unwrap();
        // The smallest buffer the kernel allows: a few records fill it.
        let size: libc::c_int = 1;
        // SAFETY: an int option on a socket this test owns.
        unsafe { libc::setsockopt(relay.as_raw_fd(), libc::SOL_SOCKET, libc::SO_SNDBUF, (&raw const size).cast(), 4) };
        let limit = Duration::from_millis(200);
        let (mut door, _events) = ScmDoor::split(relay, limit).unwrap();
        let started = Instant::now();
        let err = (0..10_000).find_map(|id| door.hand(id, UnixStream::pair().unwrap().0).err()).expect("the door filled up");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        let took = started.elapsed();
        assert!(took >= limit && took < limit * 10, "{took:?}");
    }

    #[test]
    fn half_closed_door_fails_the_next_hand() {
        let (relay, owner) = UnixStream::pair().unwrap();
        owner.shutdown(std::net::Shutdown::Read).unwrap();
        let (mut door, _events) = ScmDoor::split(relay, DOOR_SEND_LIMIT).unwrap();
        assert!(door.hand(1, UnixStream::pair().unwrap().0).is_err());
    }
}
