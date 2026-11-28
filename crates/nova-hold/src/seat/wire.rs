// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The seatd protocol (seatd 0.9, `include/protocol.h`), the server's side:
//! what libseat's `seatd` backend sends and what it reads back. A message
//! is a header — opcode and body size, `u16` each, in the machine's byte
//! order — and its body; an opened device's descriptor rides along with
//! its reply (`SCM_RIGHTS`).
//!
//! libseat 0.9 waits for a reply to `disable_seat` and `switch_session`;
//! 0.8 sends them and goes on, and a reply it does not wait for breaks its
//! next request. [`client_acks`] tells which one the compositor will load.

use std::{
    io,
    os::fd::{AsRawFd, BorrowedFd, RawFd},
    path::PathBuf,
};

const SERVER: u16 = 1 << 15;

const OPEN_SEAT: u16 = 1;
const CLOSE_SEAT: u16 = 2;
const OPEN_DEVICE: u16 = 3;
const CLOSE_DEVICE: u16 = 4;
const DISABLE_SEAT: u16 = 5;
const SWITCH_SESSION: u16 = 6;
const PING: u16 = 7;

const SEAT_OPENED: u16 = SERVER + 1;
const SEAT_CLOSED: u16 = SERVER + 2;
const DEVICE_OPENED: u16 = SERVER + 3;
const DEVICE_CLOSED: u16 = SERVER + 4;
const SERVER_DISABLE_SEAT: u16 = SERVER + 5;
const ENABLE_SEAT: u16 = SERVER + 6;
const PONG: u16 = SERVER + 7;
const SESSION_SWITCHED: u16 = SERVER + 8;
const SEAT_DISABLED: u16 = SERVER + 9;
const ERROR: u16 = SERVER + 0x7FFF;

/// seatd's `MAX_PATH_LEN`, the terminating NUL included.
const MAX_PATH: usize = 256;

/// What the client asks.
#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    OpenSeat,
    CloseSeat,
    OpenDevice(PathBuf),
    CloseDevice(i32),
    /// The client stopped using its devices after [`Reply::DisableSeat`].
    DisableSeat,
    SwitchSession(i32),
    Ping,
}

/// What the server answers or tells.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    SeatOpened(String),
    SeatClosed,
    /// The device's id; its descriptor is sent with it.
    DeviceOpened(i32),
    DeviceClosed,
    /// Stop using the devices and say so ([`Request::DisableSeat`]).
    DisableSeat,
    EnableSeat,
    Pong,
    SessionSwitched,
    SeatDisabled,
    /// An `errno`.
    Error(i32),
}

/// The first request in `buf` and how many bytes it took; `None` while
/// it is not all there. An error: the client speaks something else.
pub fn parse(buf: &[u8]) -> Result<Option<(Request, usize)>, String> {
    let Some(head) = buf.get(..4) else { return Ok(None) };
    let opcode = u16::from_ne_bytes([head[0], head[1]]);
    let size = u16::from_ne_bytes([head[2], head[3]]) as usize;
    let Some(body) = buf.get(4..4 + size) else { return Ok(None) };
    let empty = |r: Request| if size == 0 { Ok(r) } else { Err(format!("opcode {opcode} takes no body, got {size} bytes")) };
    let int = || -> Result<i32, String> {
        let bytes: [u8; 4] = body.try_into().map_err(|_| format!("opcode {opcode} takes 4 bytes, got {size}"))?;
        Ok(i32::from_ne_bytes(bytes))
    };
    let request = match opcode {
        OPEN_SEAT => empty(Request::OpenSeat)?,
        CLOSE_SEAT => empty(Request::CloseSeat)?,
        DISABLE_SEAT => empty(Request::DisableSeat)?,
        PING => empty(Request::Ping)?,
        CLOSE_DEVICE => Request::CloseDevice(int()?),
        SWITCH_SESSION => Request::SwitchSession(int()?),
        OPEN_DEVICE => Request::OpenDevice(device_path(body)?),
        other => return Err(format!("unknown opcode {other}")),
    };
    Ok(Some((request, 4 + size)))
}

/// `u16` length, then the path and its NUL — that long.
fn device_path(body: &[u8]) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStrExt;
    let (len, rest) = body.split_first_chunk::<2>().ok_or("a device path without its length")?;
    let len = u16::from_ne_bytes(*len) as usize;
    if len != rest.len() || len == 0 || len > MAX_PATH {
        return Err(format!("a device path of {len} bytes in {} bytes", rest.len()));
    }
    let (path, nul) = rest.split_at(len - 1);
    if nul != [0] || path.contains(&0) {
        return Err("a device path not ended by its NUL".into());
    }
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(path)))
}

/// Whether the system's libseat waits for replies to `disable_seat` and
/// `switch_session` (0.9 and later); `None` if it cannot be told — then the
/// seat is not held. Read from the very file the dynamic linker loads.
pub fn client_acks() -> Option<bool> {
    let path = loaded_path(c"libseat.so.1", c"libseat_open_seat")?;
    let bytes = std::fs::read(&path).ok()?;
    Some(acks_in(&bytes))
}

/// A message only 0.9's client has: it reads replies, not just events.
fn acks_in(lib: &[u8]) -> bool {
    const SINCE_0_9: &[u8] = b"expected background event";
    lib.windows(SINCE_0_9.len()).any(|w| w == SINCE_0_9)
}

/// The file the dynamic linker finds for `lib`, by one of its symbols.
fn loaded_path(lib: &std::ffi::CStr, symbol: &std::ffi::CStr) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: dlopen/dlsym/dladdr take NUL-terminated names; the handle
    // is closed before return, and dli_fname is read while it is open.
    unsafe {
        let handle = libc::dlopen(lib.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if handle.is_null() {
            return None;
        }
        let sym = libc::dlsym(handle, symbol.as_ptr());
        let mut info: libc::Dl_info = std::mem::zeroed();
        let path = (!sym.is_null() && libc::dladdr(sym, &mut info) != 0 && !info.dli_fname.is_null())
            .then(|| PathBuf::from(std::ffi::OsStr::from_bytes(std::ffi::CStr::from_ptr(info.dli_fname).to_bytes())));
        libc::dlclose(handle);
        path
    }
}

/// The bytes of `reply`.
pub fn encode(reply: &Reply) -> Vec<u8> {
    let (opcode, body): (u16, Vec<u8>) = match reply {
        Reply::SeatOpened(name) => {
            let mut body = ((name.len() + 1) as u16).to_ne_bytes().to_vec();
            body.extend_from_slice(name.as_bytes());
            body.push(0);
            (SEAT_OPENED, body)
        }
        Reply::SeatClosed => (SEAT_CLOSED, Vec::new()),
        Reply::DeviceOpened(id) => (DEVICE_OPENED, id.to_ne_bytes().to_vec()),
        Reply::DeviceClosed => (DEVICE_CLOSED, Vec::new()),
        Reply::DisableSeat => (SERVER_DISABLE_SEAT, Vec::new()),
        Reply::EnableSeat => (ENABLE_SEAT, Vec::new()),
        Reply::Pong => (PONG, Vec::new()),
        Reply::SessionSwitched => (SESSION_SWITCHED, Vec::new()),
        Reply::SeatDisabled => (SEAT_DISABLED, Vec::new()),
        Reply::Error(errno) => (ERROR, errno.to_ne_bytes().to_vec()),
    };
    let mut out = opcode.to_ne_bytes().to_vec();
    out.extend_from_slice(&(body.len() as u16).to_ne_bytes());
    out.extend(body);
    out
}

/// Send `bytes` on `socket`, with `fd` attached when there is one. Blocks
/// until all of it is sent: replies are a few bytes, and the client reads
/// them while it waits for them.
pub fn send(socket: BorrowedFd, bytes: &[u8], fd: Option<BorrowedFd>) -> io::Result<()> {
    let mut sent = 0;
    let mut fd = fd.map(|f| f.as_raw_fd());
    while sent < bytes.len() {
        let n = send_once(socket.as_raw_fd(), &bytes[sent..], fd.take())?;
        sent += n;
    }
    Ok(())
}

fn send_once(socket: RawFd, bytes: &[u8], fd: Option<RawFd>) -> io::Result<usize> {
    let mut iov = libc::iovec { iov_base: bytes.as_ptr() as *mut _, iov_len: bytes.len() };
    // Room for one descriptor, aligned as cmsghdr wants.
    let mut space = [0u64; 4];
    // SAFETY: msghdr is plain data; every pointer set below outlives the call.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    if let Some(fd) = fd {
        // SAFETY: CMSG_SPACE/LEN are arithmetic; `space` (32 bytes) holds a
        // header and one int, and CMSG_FIRSTHDR points into it.
        unsafe {
            msg.msg_control = space.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as _;
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(cmsg).cast::<RawFd>(), fd);
        }
    }
    loop {
        // SAFETY: `msg` is filled in above and lives across the call.
        let n = unsafe { libc::sendmsg(socket, &msg, libc::MSG_NOSIGNAL) };
        if n >= 0 {
            return Ok(n as usize);
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(opcode: u16, body: &[u8]) -> Vec<u8> {
        let mut out = opcode.to_ne_bytes().to_vec();
        out.extend_from_slice(&(body.len() as u16).to_ne_bytes());
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn requests_are_read_as_libseat_writes_them() {
        assert_eq!(parse(&request(1, &[])), Ok(Some((Request::OpenSeat, 4))));
        let mut body = 14u16.to_ne_bytes().to_vec();
        body.extend_from_slice(b"/dev/dri/card1\0");
        // 14 is one short: the NUL counts.
        assert!(parse(&request(3, &body)).is_err());
        let mut body = 15u16.to_ne_bytes().to_vec();
        body.extend_from_slice(b"/dev/dri/card1\0");
        assert_eq!(parse(&request(3, &body)), Ok(Some((Request::OpenDevice("/dev/dri/card1".into()), 21))));
        assert_eq!(parse(&request(4, &7i32.to_ne_bytes())), Ok(Some((Request::CloseDevice(7), 8))));
        assert_eq!(parse(&request(6, &3i32.to_ne_bytes())), Ok(Some((Request::SwitchSession(3), 8))));
        assert_eq!(parse(&request(5, &[])), Ok(Some((Request::DisableSeat, 4))));
        assert_eq!(parse(&request(7, &[])), Ok(Some((Request::Ping, 4))));
    }

    #[test]
    fn a_request_not_all_there_waits_for_the_rest() {
        let whole = request(4, &9i32.to_ne_bytes());
        for cut in 0..whole.len() {
            assert_eq!(parse(&whole[..cut]), Ok(None), "cut at {cut}");
        }
        let mut two = whole.clone();
        two.extend(request(7, &[]));
        assert_eq!(parse(&two), Ok(Some((Request::CloseDevice(9), 8))), "one at a time");
    }

    #[test]
    fn a_client_speaking_something_else_is_refused() {
        assert!(parse(&request(99, &[])).is_err());
        assert!(parse(&request(1, &[0])).is_err(), "open seat has no body");
        assert!(parse(&request(4, &[1, 2])).is_err());
        let mut body = 3u16.to_ne_bytes().to_vec();
        body.extend_from_slice(b"a\0b");
        assert!(parse(&request(3, &body)).is_err(), "a NUL inside the path");
    }

    #[test]
    fn replies_are_written_as_libseat_reads_them() {
        let opened = encode(&Reply::SeatOpened("seat0".into()));
        assert_eq!(u16::from_ne_bytes([opened[0], opened[1]]), 0x8001);
        assert_eq!(u16::from_ne_bytes([opened[2], opened[3]]), 2 + 6, "length, then the name with its NUL");
        assert_eq!(&opened[4..6], &6u16.to_ne_bytes());
        assert_eq!(&opened[6..], b"seat0\0");
        assert_eq!(encode(&Reply::DeviceOpened(3)), [&0x8003u16.to_ne_bytes()[..], &4u16.to_ne_bytes(), &3i32.to_ne_bytes()].concat());
        assert_eq!(encode(&Reply::Error(13))[..2], 0xFFFFu16.to_ne_bytes());
        assert_eq!(encode(&Reply::EnableSeat), [&0x8006u16.to_ne_bytes()[..], &0u16.to_ne_bytes()].concat());
        assert_eq!(encode(&Reply::SeatDisabled)[..2], 0x8009u16.to_ne_bytes());
    }

    #[test]
    fn libseats_that_wait_for_replies_are_told_by_their_messages() {
        assert!(acks_in(b"..Unexpected response: expected background event, got opcode %d.."));
        assert!(!acks_in(b"..Unexpected response: expected opcode %d, received opcode %d.."), "0.8");
        // This machine's: found and read, whichever version it is.
        assert!(client_acks().is_some(), "libseat is installed where nova-hold builds");
    }

    #[test]
    fn a_descriptor_rides_with_its_reply() {
        use std::{io::Read, os::fd::AsFd, os::unix::net::UnixStream};
        let (a, b) = UnixStream::pair().unwrap();
        let file = std::fs::File::open("/dev/null").unwrap();
        send(a.as_fd(), &encode(&Reply::DeviceOpened(1)), Some(file.as_fd())).unwrap();
        // Read it with recvmsg as libseat does.
        let mut buf = [0u8; 16];
        let mut iov = libc::iovec { iov_base: buf.as_mut_ptr().cast(), iov_len: buf.len() };
        let mut space = [0u64; 4];
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = space.as_mut_ptr().cast();
        msg.msg_controllen = std::mem::size_of_val(&space) as _;
        let n = unsafe { libc::recvmsg(b.as_raw_fd(), &mut msg, 0) };
        assert_eq!(n, 8);
        let cmsg = unsafe { libc::CMSG_FIRSTHDR(&msg) };
        assert!(!cmsg.is_null(), "a descriptor came");
        let got: RawFd = unsafe { std::ptr::read_unaligned(libc::CMSG_DATA(cmsg).cast()) };
        assert!(got >= 0);
        unsafe { libc::close(got) };
        drop(a);
        assert_eq!((&b).read(&mut buf).unwrap(), 0);
    }
}
