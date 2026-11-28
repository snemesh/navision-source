// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The owner's end of the relay's door (`docs/phone/b2-relay.md`): `C id` records arrive with one descriptor each —
//! the owner's end of that connection's byte stream — and the owner answers `A id` once it admitted the connection.
//! The relay is an attacker in the confined-relay model (D-D), so what it hands over is checked, never trusted: a
//! record without exactly one descriptor (none, several, or a control part the kernel truncated), a descriptor that is
//! not a connected `AF_UNIX`/`SOCK_STREAM` socket, or an unknown tag is dropped (every descriptor closed); a torn
//! record ends the door.
use std::{io::{self, Write}, os::{fd::{AsRawFd, OwnedFd}, unix::net::UnixStream}};

const RECORD: usize = 9;
const CONNECTION: u8 = b'C';
const ADMITTED: u8 = b'A';

pub(crate) struct Door(UnixStream);

impl Door {
    pub fn new(door: UnixStream) -> Self { Self(door) }

    /// The next connection the relay hands over; `None` when the door closed (or tore a record).
    pub fn next(&mut self) -> io::Result<Option<(u64, UnixStream)>> {
        loop {
            // Every fragment of the record is read with its descriptors: the contract is one descriptor for the whole
            // record, wherever the relay attached it (review 584).
            let mut record = [0u8; RECORD];
            let (mut filled, mut fds, mut truncated) = (0, Vec::new(), false);
            while filled < RECORD {
                let received = nova_keep::fds::recv_fds(&self.0, &mut record[filled..])?;
                if received.len == 0 { return Ok(None); }
                filled += received.len;
                fds.extend(received.fds);
                truncated |= received.truncated;
            }
            let fd = if fds.len() == 1 && !truncated { fds.pop() } else { None };
            let id = u64::from_be_bytes(record[1..].try_into().expect("8 bytes"));
            match (record[0], fd) {
                (CONNECTION, Some(fd)) => match stream(fd) {
                    Ok(stream) => return Ok(Some((id, stream))),
                    Err(e) => tracing::warn!("phone owner: connection {id} from the relay is not a unix stream: {e}"),
                },
                (CONNECTION, None) => tracing::warn!("phone owner: connection {id} from the relay without exactly one stream"),
                _ => {}
            }
        }
    }

    /// Tells the relay that connection `id` is admitted (TLS and its proof done).
    pub fn admitted(&mut self, id: u64) -> io::Result<()> {
        let mut record = [0u8; RECORD];
        record[0] = ADMITTED;
        record[1..].copy_from_slice(&id.to_be_bytes());
        self.0.write_all(&record)
    }
}

/// `fd` as a stream, only if it is a connected unix stream socket.
fn stream(fd: OwnedFd) -> io::Result<UnixStream> {
    let option = |name| -> io::Result<libc::c_int> {
        let mut value: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: a valid descriptor and an int-sized out buffer.
        let r = unsafe { libc::getsockopt(fd.as_raw_fd(), libc::SOL_SOCKET, name, (&mut value as *mut libc::c_int).cast(), &mut len) };
        if r < 0 { Err(io::Error::last_os_error()) } else { Ok(value) }
    };
    if option(libc::SO_DOMAIN)? != libc::AF_UNIX || option(libc::SO_TYPE)? != libc::SOCK_STREAM || option(libc::SO_ACCEPTCONN)? != 0 {
        return Err(io::Error::other("not a connected AF_UNIX/SOCK_STREAM socket"));
    }
    let stream = UnixStream::from(fd);
    stream.peer_addr()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// `bytes` with every descriptor of `fds` in one SCM_RIGHTS message (more than one: what a hostile relay may do).
    fn send_many(sock: &UnixStream, bytes: &[u8], fds: &[std::os::fd::RawFd]) {
        let size = std::mem::size_of_val(fds) as u32;
        // SAFETY: CMSG_SPACE is a pure computation.
        let mut space = vec![0u64; unsafe { libc::CMSG_SPACE(size) } as usize / 8 + 1];
        let mut iov = libc::iovec { iov_base: bytes.as_ptr() as *mut _, iov_len: bytes.len() };
        // SAFETY: a zeroed msghdr is valid; every pointer set below outlives the call; `space` has room for one
        // cmsghdr with `fds`.
        unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = space.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(size) as _;
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(size) as _;
            std::ptr::copy_nonoverlapping(fds.as_ptr(), libc::CMSG_DATA(cmsg).cast(), fds.len());
            assert_eq!(libc::sendmsg(sock.as_raw_fd(), &msg, 0), bytes.len() as isize);
        }
    }

    #[test]
    fn only_a_connection_record_with_a_unix_stream_is_taken() {
        let (owner, relay) = UnixStream::pair().unwrap();
        let mut door = Door::new(owner);
        let record = |tag: u8, id: u64| { let mut r = vec![tag]; r.extend(id.to_be_bytes()); r };
        // Without a descriptor; with a datagram socket; with a listening socket; two streams; 32 (truncated); a record in
        // two fragments with a descriptor each; an unknown tag; then the real one.
        (&relay).write_all(&record(CONNECTION, 1)).unwrap();
        let datagram = std::os::unix::net::UnixDatagram::pair().unwrap().0;
        nova_keep::fds::send_fd(&relay, &record(CONNECTION, 2), datagram.as_raw_fd()).unwrap();
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.join("l")).unwrap();
        nova_keep::fds::send_fd(&relay, &record(CONNECTION, 3), listener.as_raw_fd()).unwrap();
        let (good, mut peer) = UnixStream::pair().unwrap();
        send_many(&relay, &record(CONNECTION, 6), &[good.as_raw_fd(), good.as_raw_fd()]);
        send_many(&relay, &record(CONNECTION, 7), &[good.as_raw_fd(); 32]);
        // One record in two fragments, each with a descriptor: two for the record, refused.
        let split = record(CONNECTION, 8);
        send_many(&relay, &split[..1], &[good.as_raw_fd()]);
        send_many(&relay, &split[1..], &[good.as_raw_fd()]);
        nova_keep::fds::send_fd(&relay, &record(b'Z', 4), good.as_raw_fd()).unwrap();
        nova_keep::fds::send_fd(&relay, &record(CONNECTION, 5), good.as_raw_fd()).unwrap();
        let (id, mut stream) = door.next().unwrap().unwrap();
        assert_eq!(id, 5);
        stream.write_all(b"x").unwrap();
        let mut got = [0u8; 1];
        peer.read_exact(&mut got).unwrap();
        door.admitted(5).unwrap();
        let mut answer = [0u8; RECORD];
        (&relay).read_exact(&mut answer).unwrap();
        assert_eq!(answer, record(ADMITTED, 5).as_slice());
        (&relay).write_all(&[CONNECTION, 0, 0]).unwrap();
        drop(relay);
        assert!(door.next().unwrap().is_none(), "a torn record ends the door");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
