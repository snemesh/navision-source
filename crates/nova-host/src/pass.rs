// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A line with open files over a Unix socket (`SCM_RIGHTS`): the client's
//! stdin, stdout and stderr go with its ask, so the command writes straight
//! into the agent's pipes.

use std::{
    io,
    os::{
        fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd},
        unix::net::UnixStream,
    },
};

/// Files one message carries, at most.
pub(crate) const MAX_FDS: usize = 3;

/// Room for [`MAX_FDS`] descriptors' control message, aligned for it.
#[repr(C, align(8))]
struct Room([u8; 64]);

/// Send `line` with `fds` attached to its first byte.
pub fn send(stream: &UnixStream, line: &[u8], fds: &[BorrowedFd]) -> io::Result<()> {
    assert!(fds.len() <= MAX_FDS && !line.is_empty());
    let mut room = Room([0; 64]);
    let raw: Vec<RawFd> = fds.iter().map(|f| f.as_raw_fd()).collect();
    let size = std::mem::size_of_val(raw.as_slice()) as u32;
    let mut iov = libc::iovec { iov_base: line.as_ptr() as *mut _, iov_len: line.len() };
    // SAFETY: msghdr is plain data; every pointer in it outlives the call,
    // and the control room holds CMSG_SPACE(size) bytes (asserted).
    let sent = unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        if !raw.is_empty() {
            let space = libc::CMSG_SPACE(size) as usize;
            assert!(space <= room.0.len());
            msg.msg_control = room.0.as_mut_ptr().cast();
            msg.msg_controllen = space;
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(size) as usize;
            std::ptr::copy_nonoverlapping(raw.as_ptr().cast::<u8>(), libc::CMSG_DATA(cmsg), size as usize);
        }
        libc::sendmsg(stream.as_raw_fd(), &msg, libc::MSG_NOSIGNAL)
    };
    if sent < 0 {
        return Err(io::Error::last_os_error());
    }
    // The rest, should the first send take only part of it.
    let rest = &line[sent as usize..];
    if !rest.is_empty() {
        io::Write::write_all(&mut &*stream, rest)?;
    }
    Ok(())
}

/// Read one line (without its `\n`) and the files that came with it.
/// Nothing is read past the newline the sender ends its line with only if
/// the sender sends nothing after it, which the protocol says.
pub fn recv(stream: &UnixStream, limit: usize) -> io::Result<(Vec<u8>, Vec<OwnedFd>)> {
    let mut line = Vec::new();
    let mut fds = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut room = Room([0; 64]);
        let mut iov = libc::iovec { iov_base: buf.as_mut_ptr().cast(), iov_len: buf.len() };
        // SAFETY: as in `send`; the kernel writes at most the given lengths.
        let (n, msg) = unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = room.0.as_mut_ptr().cast();
            msg.msg_controllen = room.0.len();
            (libc::recvmsg(stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC), msg)
        };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        // SAFETY: the headers are the kernel's, within the room it filled.
        unsafe { take_fds(&msg, &mut fds) };
        if msg.msg_flags & libc::MSG_CTRUNC != 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "too many files with the line"));
        }
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the line did not end"));
        }
        line.extend_from_slice(&buf[..n as usize]);
        if let Some(end) = line.iter().position(|&b| b == b'\n') {
            line.truncate(end);
            return Ok((line, fds));
        }
        if line.len() > limit {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the line is too long"));
        }
    }
}

/// Own the descriptors of every `SCM_RIGHTS` message in `msg`.
///
/// # Safety
/// `msg` is a header `recvmsg` filled, its control room still alive.
unsafe fn take_fds(msg: &libc::msghdr, fds: &mut Vec<OwnedFd>) {
    let mut cmsg = libc::CMSG_FIRSTHDR(msg);
    while !cmsg.is_null() {
        if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
            let bytes = (*cmsg).cmsg_len - libc::CMSG_LEN(0) as usize;
            let data = libc::CMSG_DATA(cmsg).cast::<RawFd>();
            for i in 0..bytes / std::mem::size_of::<RawFd>() {
                fds.push(OwnedFd::from_raw_fd(std::ptr::read_unaligned(data.add(i))));
            }
        }
        cmsg = libc::CMSG_NXTHDR(msg, cmsg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        os::fd::AsFd,
    };

    #[test]
    fn a_line_and_its_files_arrive_together() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut pipe_r, pipe_w) = std::io::pipe().unwrap();
        let line = format!("{}\n", "x".repeat(10_000));
        send(&a, line.as_bytes(), &[pipe_w.as_fd()]).unwrap();
        drop(pipe_w);
        let (got, fds) = recv(&b, 1 << 20).unwrap();
        assert_eq!((got.len(), fds.len()), (10_000, 1), "a long line in pieces, the file with the first");
        let mut out = std::fs::File::from(fds.into_iter().next().unwrap());
        out.write_all(b"through").unwrap();
        drop(out);
        let mut s = String::new();
        pipe_r.read_to_string(&mut s).unwrap();
        assert_eq!(s, "through");
    }

    #[test]
    fn a_line_cut_short_or_too_long_is_refused() {
        let (a, b) = UnixStream::pair().unwrap();
        send(&a, b"no end", &[]).unwrap();
        drop(a);
        assert_eq!(recv(&b, 100).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let (a, b) = UnixStream::pair().unwrap();
        send(&a, "y".repeat(5000).as_bytes(), &[]).unwrap();
        assert_eq!(recv(&b, 100).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
