// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Descriptors both ends of an attach need: a new PTY, and a descriptor
//! passed over the session's socket (SCM_RIGHTS) — the terminal's tty one
//! way, the PTY's master the other. The keeper and every client
//! (`nova-keeper attach` in foot, a terminal drawn inside an app) share
//! them from here.

use std::{
    ffi::CStr,
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::net::UnixStream,
    },
};

fn cvt(ret: libc::c_int) -> io::Result<libc::c_int> {
    if ret < 0 { Err(io::Error::last_os_error()) } else { Ok(ret) }
}

/// A new PTY: its master and its slave, both closed on exec.
pub fn open_pty() -> io::Result<(OwnedFd, OwnedFd)> {
    // SAFETY: plain libc calls on descriptors this function owns; the name
    // buffer is NUL-terminated by ptsname_r on success.
    unsafe {
        let master = OwnedFd::from_raw_fd(cvt(libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC))?);
        cvt(libc::grantpt(master.as_raw_fd()))?;
        cvt(libc::unlockpt(master.as_raw_fd()))?;
        let mut name = [0 as libc::c_char; 128];
        let err = libc::ptsname_r(master.as_raw_fd(), name.as_mut_ptr(), name.len());
        if err != 0 {
            return Err(io::Error::from_raw_os_error(err));
        }
        let path = CStr::from_ptr(name.as_ptr());
        let slave = OwnedFd::from_raw_fd(cvt(libc::open(path.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC))?);
        Ok((master, slave))
    }
}

/// Room for control messages, aligned as the `cmsghdr`s written and read
/// in it must be: a plain `[u8; N]` may sit at any address.
#[repr(C, align(8))]
struct Control([u8; 64]);

/// Send `bytes` with descriptor `fd` attached (SCM_RIGHTS).
pub fn send_fd(sock: &UnixStream, bytes: &[u8], fd: RawFd) -> io::Result<()> {
    let mut space = Control([0; 64]);
    let mut iov = libc::iovec { iov_base: bytes.as_ptr() as *mut _, iov_len: bytes.len() };
    // SAFETY: a zeroed msghdr is valid; the pointers set below outlive the call.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = space.0.as_mut_ptr().cast();
    msg.msg_controllen = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as _;
    // SAFETY: `space` has room for one cmsghdr with one descriptor (tested).
    unsafe {
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(cmsg).cast::<RawFd>(), fd);
    }
    let n = loop {
        let n = unsafe { libc::sendmsg(sock.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) };
        if n >= 0 {
            break n as usize;
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    };
    // The descriptor went with the first byte; the rest is plain data.
    let mut rest = &bytes[n..];
    while !rest.is_empty() {
        let n = unsafe { libc::send(sock.as_raw_fd(), rest.as_ptr().cast(), rest.len(), libc::MSG_NOSIGNAL) };
        if n >= 0 {
            rest = &rest[n as usize..];
            continue;
        }
        let err = io::Error::last_os_error();
        match err.kind() {
            io::ErrorKind::Interrupted => {}
            io::ErrorKind::WouldBlock => {
                let mut fds = [libc::pollfd { fd: sock.as_raw_fd(), events: libc::POLLOUT, revents: 0 }];
                // A request line is a few bytes: room comes, or the peer is gone.
                unsafe { libc::poll(fds.as_mut_ptr(), 1, -1) };
            }
            _ => return Err(err),
        }
    }
    Ok(())
}

/// One message as it came: its bytes' count, every descriptor that arrived, and whether the kernel cut the control
/// part short (`MSG_CTRUNC`: more descriptors were sent than fit; those that did arrive are here and close on drop).
pub struct Received {
    pub len: usize,
    pub fds: Vec<OwnedFd>,
    pub truncated: bool,
}

/// Receive into `buf` with every descriptor that came along: for a peer that is not trusted to send exactly one.
pub fn recv_fds(sock: &UnixStream, buf: &mut [u8]) -> io::Result<Received> {
    let mut space = Control([0; 64]);
    let mut iov = libc::iovec { iov_base: buf.as_mut_ptr().cast(), iov_len: buf.len() };
    // SAFETY: as in `send_fd`.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = space.0.as_mut_ptr().cast();
    msg.msg_controllen = space.0.len() as _;
    let n = loop {
        let n = unsafe { libc::recvmsg(sock.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) };
        if n >= 0 {
            break n as usize;
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    };
    let mut fds = Vec::new();
    // SAFETY: the kernel filled `space` with well-formed control messages.
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let data = libc::CMSG_DATA(cmsg).cast::<RawFd>();
                let count = ((*cmsg).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / std::mem::size_of::<RawFd>();
                for i in 0..count {
                    fds.push(OwnedFd::from_raw_fd(std::ptr::read_unaligned(data.add(i))));
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    Ok(Received { len: n, fds, truncated: msg.msg_flags & libc::MSG_CTRUNC != 0 })
}

/// Receive into `buf`, with the descriptor that came along, if one did.
pub fn recv_fd(sock: &UnixStream, buf: &mut [u8]) -> io::Result<(usize, Option<OwnedFd>)> {
    let received = recv_fds(sock, buf)?;
    // One descriptor is expected; any extra ones close here.
    Ok((received.len, received.fds.into_iter().next()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::File, io::{Read, Write}};

    #[test]
    fn control_messages_get_aligned_room() {
        assert_eq!(std::mem::align_of::<Control>(), std::mem::align_of::<libc::cmsghdr>().max(8));
        assert!(std::mem::size_of::<Control>() as u32 >= unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) });
    }

    #[test]
    fn descriptors_travel_with_their_message() {
        let (a, b) = UnixStream::pair().unwrap();
        let (master, slave) = open_pty().unwrap();
        send_fd(&a, b"hello\n", slave.as_raw_fd()).unwrap();
        drop(slave);
        let mut buf = [0; 16];
        let (n, fd) = recv_fd(&b, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"hello\n");
        // The master stays open: closing it hangs the slave up.
        let mut master = File::from(master);
        master.write_all(b"x\n").unwrap();
        let mut got = [0; 1];
        File::from(fd.expect("a descriptor")).read_exact(&mut got).unwrap();
        assert_eq!(&got, b"x", "the received end is the sent PTY's slave");
    }
}
