// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a program (`nova-app`) and `nova-remoted` say over the socket the
//! compositor hands them (`nova-remote-scene-v1`, `wanted(fd)`): the same
//! frames (`u32` length + CBOR) and descriptor passing as the feed
//! ([`crate::Outbox`], [`crate::Inbox`]). A message of a newer peer is
//! skipped and the socket goes on.
//!
//! A bitmap travels as a memfd the program seals before sending
//! ([`Pixels`]): the daemon maps it only with every seal on and at least
//! `w·h·4` bytes ([`Sealed`]), so the program can neither shrink it under
//! the daemon's reads (`SIGBUS`) nor change its pixels after the daemon
//! hashed them.

use crate::Mirror;
use nova_remote_protocol::scene::Delta;
use rustix::fs::{fcntl_add_seals, fcntl_get_seals, fstat, SealFlags};
use serde::{Deserialize, Serialize};
use std::{
    io,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
};

/// The seals a bitmap needs: no shrinking, no growing, no writing.
const SEALS: SealFlags = SealFlags::SHRINK.union(SealFlags::GROW).union(SealFlags::WRITE);

/// The widest and tallest bitmap the daemon takes.
pub const MAX_SIDE: u32 = 16384;

/// The version of what a program and the daemon say on this socket, in
/// `Hello`: the program (`nova-app`) says it and the daemon checks it
/// (T25), both from here.
pub const VERSION: u32 = 1;

/// Program → `nova-remoted`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToDaemon {
    Hello { app: String, build: String, version: u32 },
    Frame {
        seq: u32,
        epoch: u64,
        body: Delta,
        hints: Option<Vec<u8>>,
        /// The window in logical points as the program laid this frame
        /// out. `None` from an older program: the daemon takes the
        /// compositor's `Surface`.
        #[serde(default)]
        size: Option<(f32, f32)>,
        /// The window's scale, buffer pixels per logical point
        /// (`Client::scale()`): the compositor's `Surface` says 1 for a
        /// program that draws at the real resolution. `None` from an older
        /// program.
        #[serde(default)]
        scale: Option<f64>,
        /// Settings' motion switch as the program drew this frame
        /// (`Look::motion`; `false`: «Меньше движения», T38c): the daemon
        /// puts it in `AppFrame.motion`, and the Mac's copies of the
        /// window's motions (a list's glide and band) go by it. `None` from
        /// an older program: things move.
        #[serde(default)]
        motion: Option<bool>,
    },
    /// Comes with a sealed memfd of `w`×`h` RGBA ([`Pixels`]).
    Bitmap { id: u64, w: u32, h: u32 },
    Forget { id: u64 },
}

/// `nova-remoted` → program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToApp {
    Welcome { hints: u32 },
    Scrolled {
        key: String,
        offset: f32,
        serial: u32,
        /// The program's frame (`Frame.seq`) whose `Scroll` hint the Mac
        /// scrolled the list from (T38c): a `Scrolled` begun before the
        /// frame where the program put the list elsewhere itself is
        /// dropped. 0 from an older daemon: not known, taken.
        #[serde(default)]
        frame: u32,
    },
    Gone,
}

/// A program's bitmap in a new memfd (`MFD_ALLOW_SEALING`), mapped
/// writable until [`Pixels::seal`].
#[derive(Debug)]
pub struct Pixels {
    map: Mirror,
}

impl Pixels {
    pub fn create(width: u32, height: u32) -> io::Result<Self> {
        Ok(Self { map: Mirror::create(width, height)? })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.map.fd()
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        self.map.pixels_mut()
    }

    /// Drop the writable mapping, then seal `SHRINK | GROW | WRITE` (the
    /// kernel refuses the write seal while a writable mapping is open).
    pub fn seal(self) -> io::Result<OwnedFd> {
        let fd = self.map.fd().try_clone_to_owned()?;
        drop(self.map);
        seal(fd.as_fd())?;
        Ok(fd)
    }
}

/// Add `F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_WRITE` to `fd`.
pub fn seal(fd: BorrowedFd<'_>) -> io::Result<()> {
    fcntl_add_seals(fd, SEALS).map_err(|err| io::Error::new(io::Error::from(err).kind(), format!("sealing a bitmap memfd: {err}")))
}

/// The daemon's side: a bitmap memfd checked for its seals and its size
/// (at least `w·h·4`), mapped read-only. A refusal is `InvalidData` and
/// says why, for the daemon's log.
#[derive(Debug)]
pub struct Sealed {
    map: Mirror,
}

impl Sealed {
    pub fn open(fd: OwnedFd, width: u32, height: u32) -> io::Result<Self> {
        let refuse = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return Err(refuse(format!("bitmap {width}x{height}: each side must be 1 to {MAX_SIDE}")));
        }
        let seals = fcntl_get_seals(&fd).map_err(|err| refuse(format!("bitmap descriptor is not a sealable memfd: {err}")))?;
        if !seals.contains(SEALS) {
            return Err(refuse(format!("bitmap memfd is not sealed against shrink, grow and write (seals {seals:?})")));
        }
        let need = u64::from(width) * u64::from(height) * 4;
        let size = fstat(&fd)?.st_size;
        if !u64::try_from(size).is_ok_and(|size| size >= need) {
            return Err(refuse(format!("bitmap memfd of {size} bytes, {width}x{height} needs {need}")));
        }
        Ok(Self { map: Mirror::open(fd, width, height)? })
    }

    pub fn pixels(&self) -> &[u8] {
        self.map.pixels()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{conn::Filled, Inbox, Mirror, Outbox};
    use nova_remote_protocol::{scene::Lenient, wire};
    use rustix::fs::{fcntl_get_seals, fstat, ftruncate, memfd_create, MemfdFlags, SealFlags};
    use std::os::{fd::AsFd, unix::net::UnixStream};

    const SEALS: SealFlags = SealFlags::SHRINK.union(SealFlags::GROW).union(SealFlags::WRITE);

    fn body() -> Delta {
        Delta { front: 2, back: 1, middle: vec![Lenient::Unknown] }
    }

    #[allow(clippy::useless_conversion, reason = "`body` is built with `.into()` so the test reads the same whatever its type")]
    fn program_says() -> Vec<ToDaemon> {
        vec![
            ToDaemon::Hello { app: "nova-files-app".into(), build: "9c5a9658".into(), version: VERSION },
            ToDaemon::Frame { seq: 41, epoch: 3, body: body().into(), hints: Default::default(), size: Some((800.0, 600.0)), scale: Some(2.0), motion: Some(false) },
            ToDaemon::Bitmap { id: 5, w: 3, h: 2 },
            ToDaemon::Forget { id: 5 },
        ]
    }

    fn daemon_says() -> Vec<ToApp> {
        vec![ToApp::Welcome { hints: Default::default() }, ToApp::Scrolled { key: Default::default(), offset: 120.5, serial: 7, frame: 40 }, ToApp::Gone]
    }

    /// A memfd made by hand, `len` bytes, with `seals` (none: no seals).
    fn memfd(len: u64, seals: Option<SealFlags>) -> OwnedFd {
        let fd = memfd_create("t10-test", MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING).unwrap();
        ftruncate(&fd, len).unwrap();
        if let Some(seals) = seals {
            rustix::fs::fcntl_add_seals(&fd, seals).unwrap();
        }
        fd
    }

    /// A sealed bitmap made through the helpers, `w`×`h`, every byte `fill`.
    fn sealed(w: u32, h: u32, fill: u8) -> OwnedFd {
        let mut pixels = Pixels::create(w, h).expect("a new bitmap memfd");
        assert_eq!(pixels.pixels_mut().len(), (w * h * 4) as usize);
        pixels.pixels_mut().fill(fill);
        pixels.seal().expect("unmapped and sealed")
    }

    #[test]
    fn app_messages_round_trip() {
        for msg in program_says() {
            assert_eq!(wire::decode::<ToDaemon>(&wire::encode(&msg).unwrap()).unwrap(), msg);
        }
        for msg in daemon_says() {
            assert_eq!(wire::decode::<ToApp>(&wire::encode(&msg).unwrap()).unwrap(), msg);
        }
    }

    /// `ToDaemon::Frame` as a program before T44c says it.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum Before {
        Frame { seq: u32, epoch: u64, body: Delta, hints: Option<Vec<u8>> },
    }

    /// T44c: a frame says the window's size in logical points and its
    /// scale (800×600 at 2 on a Retina Mac, not the buffer's 1600×1200 at
    /// 1, which is what the compositor's `Surface` says of `nova-app`). A
    /// frame of an older program reads with neither (the daemon takes the
    /// `Surface`), and an older daemon reads a new frame, skipping both.
    #[test]
    fn frame_says_its_size_in_points_and_scale() {
        let frame = ToDaemon::Frame { seq: 7, epoch: 2, body: body(), hints: None, size: Some((800.0, 600.0)), scale: Some(2.0), motion: None };
        let bytes = wire::encode(&frame).unwrap();
        assert_eq!(wire::decode::<ToDaemon>(&bytes).unwrap(), frame, "size and scale go and come back");
        let old = wire::encode(&Before::Frame { seq: 7, epoch: 2, body: body(), hints: None }).unwrap();
        match wire::decode::<ToDaemon>(&old) {
            Ok(ToDaemon::Frame { seq: 7, size: None, scale: None, motion: None, .. }) => {}
            other => panic!("an older program's frame reads with no size and no scale: {other:?}"),
        }
        let read = wire::decode::<Before>(&bytes).unwrap_or_else(|err| panic!("an older daemon does not read the new frame: {err:?}"));
        assert_eq!(read, Before::Frame { seq: 7, epoch: 2, body: body(), hints: None }, "an older daemon reads the new frame");
    }

    /// T38c (3): a frame says Settings' motion switch as the program drew
    /// it: «Меньше движения» (`false`) reaches the daemon, which knows it
    /// from nowhere else. A frame of an older program reads with none
    /// (things move), and an older daemon reads the new frame, skipping it.
    #[test]
    fn frame_says_less_motion() {
        for motion in [Some(false), Some(true)] {
            let frame = ToDaemon::Frame { seq: 8, epoch: 2, body: body(), hints: None, size: Some((800.0, 600.0)), scale: Some(2.0), motion };
            let bytes = wire::encode(&frame).unwrap();
            assert_eq!(wire::decode::<ToDaemon>(&bytes).unwrap(), frame, "motion {motion:?} goes and comes back");
            let read = wire::decode::<Before>(&bytes).unwrap_or_else(|err| panic!("an older daemon does not read the new frame: {err:?}"));
            assert_eq!(read, Before::Frame { seq: 8, epoch: 2, body: body(), hints: None });
        }
        let old = wire::encode(&Before::Frame { seq: 8, epoch: 2, body: body(), hints: None }).unwrap();
        match wire::decode::<ToDaemon>(&old) {
            Ok(ToDaemon::Frame { seq: 8, motion: None, .. }) => {}
            other => panic!("an older program's frame reads with no motion said: {other:?}"),
        }
    }

    /// `ToApp::Scrolled` of a daemon before T38c.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum ScrolledBefore {
        Scrolled { key: String, offset: f32, serial: u32 },
    }

    /// T38c (2): `Scrolled` says the program's frame the Mac scrolled the
    /// list from, as wide as `Frame.seq`. An older daemon's reads with 0
    /// (not known); an older program reads the new one, skipping it.
    #[test]
    fn scrolled_says_the_frame_it_scrolled_from() {
        let sent = ToApp::Scrolled { key: "page".into(), offset: 640.0, serial: 9, frame: u32::MAX };
        let bytes = wire::encode(&sent).unwrap();
        assert_eq!(wire::decode::<ToApp>(&bytes).unwrap(), sent, "the frame goes and comes back");
        let ToApp::Scrolled { frame, .. } = sent else { unreachable!() };
        let ToDaemon::Frame { seq, .. } = program_says().swap_remove(1) else { panic!("program_says()[1] is a Frame") };
        assert_eq!(std::mem::size_of_val(&frame), std::mem::size_of_val(&seq), "Scrolled.frame is a Frame.seq");
        let old = wire::encode(&ScrolledBefore::Scrolled { key: "page".into(), offset: 640.0, serial: 9 }).unwrap();
        assert_eq!(wire::decode::<ToApp>(&old).unwrap(), ToApp::Scrolled { key: "page".into(), offset: 640.0, serial: 9, frame: 0 }, "an older daemon's: frame 0");
        let back = wire::decode::<ScrolledBefore>(&bytes).unwrap_or_else(|err| panic!("an older program does not read the new Scrolled: {err:?}"));
        assert_eq!(back, ScrolledBefore::Scrolled { key: "page".into(), offset: 640.0, serial: 9 });
    }

    /// T17b (4): the first version of the program's socket. A program of
    /// this release and a daemon of the next one (or the other way round)
    /// meet on it; raise it only together with the daemon's check (T25).
    #[test]
    fn hello_version_is_shared() {
        assert_eq!(VERSION, 1);
        let hello = ToDaemon::Hello { app: "nova-files-app".into(), build: "9c5a9658".into(), version: VERSION };
        let ToDaemon::Hello { version, .. } = wire::decode::<ToDaemon>(&wire::encode(&hello).unwrap()).unwrap() else { panic!("Hello reads as Hello") };
        assert_eq!(version, VERSION);
    }

    /// A message of a newer peer is skipped (non-fatal) and the next one
    /// still reads: the socket goes on.
    #[test]
    fn an_unknown_message_is_skipped_and_the_next_reads() {
        #[derive(Serialize)]
        enum Newer {
            Teleport { to: u32 },
        }
        let mut bytes = wire::frame(&Newer::Teleport { to: 1 }).unwrap();
        bytes.extend(wire::frame(&ToApp::Gone).unwrap());
        let mut frames = wire::Frames::new();
        frames.push(&bytes);
        let first = frames.read::<ToApp>().expect("a frame");
        assert!(matches!(&first, Err(err) if !err.is_fatal()), "{first:?}");
        assert_eq!(frames.read::<ToApp>().expect("the next frame").unwrap(), ToApp::Gone);

        let mut bytes = wire::frame(&Newer::Teleport { to: 1 }).unwrap();
        bytes.extend(wire::frame(&ToDaemon::Forget { id: 9 }).unwrap());
        let mut frames = wire::Frames::new();
        frames.push(&bytes);
        assert!(matches!(frames.read::<ToDaemon>(), Some(Err(err)) if !err.is_fatal()));
        assert_eq!(frames.read::<ToDaemon>().unwrap().unwrap(), ToDaemon::Forget { id: 9 });
    }

    /// The bitmap's memfd goes with its `Bitmap` message through the feed's
    /// framing (`Outbox`/`Inbox`), in order, sealed, with the pixels the
    /// program wrote; messages without one carry none.
    #[test]
    fn fd_passes_with_the_frame() {
        let (program, daemon) = UnixStream::pair().unwrap();
        program.set_nonblocking(true).unwrap();
        daemon.set_nonblocking(true).unwrap();
        let fd = sealed(3, 2, 9);
        let mut out = Outbox::default();
        let says = program_says();
        out.push(&says[0], None).unwrap();
        out.push(&says[1], None).unwrap();
        out.push(&says[2], Some(fd)).unwrap();
        out.push(&says[3], None).unwrap();
        let mut inbox = Inbox::default();
        let mut got = Vec::new();
        let mut bitmap_fd = None;
        while got.len() < says.len() {
            out.flush(program.as_fd()).unwrap();
            match inbox.fill(daemon.as_fd()) {
                Ok(Filled::Bytes(_)) => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                other => panic!("{other:?}"),
            }
            while let Some(msg) = inbox.read::<ToDaemon>() {
                let msg = msg.unwrap();
                if matches!(msg, ToDaemon::Bitmap { .. }) {
                    bitmap_fd = Some(inbox.take_fd().expect("the bitmap's memfd"));
                }
                got.push(msg);
            }
        }
        assert_eq!(got, says);
        assert!(inbox.take_fd().is_none(), "only the bitmap carried a descriptor");
        let fd = bitmap_fd.unwrap();
        assert!(fcntl_get_seals(&fd).unwrap().contains(SEALS), "sealed on the way");
        let theirs = Sealed::open(fd, 3, 2).expect("a sealed bitmap opens");
        assert_eq!(theirs.pixels(), &[9; 24]);
    }

    /// Without all three seals the daemon refuses the memfd: no seals, the
    /// feed's own unsealed window memory, or `SHRINK | GROW` without `WRITE`.
    /// The same size with every seal opens.
    #[test]
    fn unsealed_memfd_is_refused() {
        let len = 4 * 4 * 4;
        let ok = Sealed::open(memfd(len, Some(SEALS)), 4, 4);
        assert!(ok.is_ok(), "all three seals: accepted, got {ok:?}");

        let none = Sealed::open(memfd(len, None), 4, 4).expect_err("no seals: refused");
        assert_eq!(none.kind(), io::ErrorKind::InvalidData, "{none}");
        let window = Mirror::create(4, 4).unwrap();
        assert!(Sealed::open(window.fd().try_clone_to_owned().unwrap(), 4, 4).is_err(), "unsealed window memory: refused");
        let no_write = Sealed::open(memfd(len, Some(SealFlags::SHRINK | SealFlags::GROW)), 4, 4).expect_err("no write seal: refused");
        assert_eq!(no_write.kind(), io::ErrorKind::InvalidData, "{no_write}");
        let no_shrink = Sealed::open(memfd(len, Some(SealFlags::GROW | SealFlags::WRITE)), 4, 4);
        assert!(no_shrink.is_err(), "no shrink seal: refused");
    }

    /// A sealed memfd smaller than `w·h·4` is refused (reading past its end
    /// would fault the daemon), and so is a size that does not fit in
    /// memory or is empty; the refusal says why, not the seal's reason.
    #[test]
    fn short_memfd_is_refused() {
        let fd = sealed(2, 2, 1);
        let again = fd.try_clone().unwrap();
        let short = Sealed::open(fd, 3, 3).expect_err("16 bytes for a 3x3 bitmap: refused");
        assert_eq!(short.kind(), io::ErrorKind::InvalidData, "{short}");
        let unsealed = Sealed::open(memfd(36, None), 3, 3).unwrap_err();
        assert_ne!(short.to_string(), unsealed.to_string(), "the log tells a short memfd from an unsealed one");
        assert!(Sealed::open(again.try_clone().unwrap(), u32::MAX, u32::MAX).is_err(), "no overflow");
        assert!(Sealed::open(again.try_clone().unwrap(), 0, 2).is_err(), "empty");
        let one_short = Sealed::open(memfd(3 * 3 * 4 - 1, Some(SEALS)), 3, 3);
        assert!(one_short.is_err(), "one byte short: refused");
        let exact = Sealed::open(again, 2, 2).expect("the right size opens");
        assert_eq!(exact.pixels(), &[1; 16]);
    }

    /// `F_SEAL_WRITE` does not go on while the program's writable mapping
    /// is open (the kernel says `EBUSY`); `Pixels::seal` unmaps first, and
    /// after it the memfd can be neither shrunk, grown nor written.
    #[test]
    fn writable_mapping_blocks_the_write_seal() {
        let mut pixels = Pixels::create(4, 4).expect("a new bitmap memfd");
        assert_eq!(fstat(pixels.fd()).unwrap().st_size, 64);
        assert!(fcntl_get_seals(pixels.fd()).is_ok(), "made with MFD_ALLOW_SEALING");
        pixels.pixels_mut().fill(3);
        let early = seal(pixels.fd());
        assert!(early.is_err(), "the write seal with a writable mapping open: {early:?}");
        assert!(!fcntl_get_seals(pixels.fd()).unwrap().contains(SealFlags::WRITE));

        let fd = pixels.seal().expect("unmapped, then sealed");
        assert!(fcntl_get_seals(&fd).unwrap().contains(SEALS));
        assert!(ftruncate(&fd, 16).is_err(), "cannot shrink");
        assert!(ftruncate(&fd, 128).is_err(), "cannot grow");
        assert!(rustix::io::write(&fd, &[0]).is_err(), "cannot write");
        assert_eq!(Sealed::open(fd, 4, 4).expect("opens").pixels(), &[3; 64]);
    }

    // T10b: the program's socket carries what the wire and the hints carry.
    // The messages below are written the way they must look on the socket
    // (variant and field names of `ToApp`/`ToDaemon`, the wire's types);
    // each one must read as the real message and write back byte for byte.

    /// `bytes` read as `T` and written again give the same bytes: nothing
    /// refused, nothing cut.
    fn reads_back<T: Serialize + serde::de::DeserializeOwned + std::fmt::Debug>(bytes: &[u8], what: &str) {
        let got = wire::decode::<T>(bytes).unwrap_or_else(|err| panic!("{what} does not read: {err:?}"));
        assert_eq!(wire::encode(&got).unwrap(), bytes, "{what} reads as {got:?}, which writes other bytes");
    }

    /// The daemon passes on the key the client's `Input::ScrollAt` brought
    /// (the same string as `Hint::Scroll.key`): `Scrolled.key` is that
    /// string, not a number the program cannot map back.
    #[test]
    fn scrolled_key_is_the_string_of_scroll_at() {
        #[derive(Serialize)]
        enum Wire {
            Scrolled { key: String, offset: f32, serial: u32, frame: u32 },
        }
        let input = nova_remote_protocol::Input::ScrollAt {
            surface: nova_remote_protocol::SurfaceId(7),
            key: "files.list".into(),
            offset: 120.5,
            serial: 7,
            frame: 41,
        };
        let nova_remote_protocol::Input::ScrollAt { key, offset, serial, .. } = input else { unreachable!() };
        // `frame`: the program's frame the daemon found for `ScrollAt.frame` (T38c).
        let bytes = wire::encode(&Wire::Scrolled { key, offset, serial, frame: 40 }).unwrap();
        reads_back::<ToApp>(&bytes, r#"Scrolled { key: "files.list" }"#);
    }

    /// A bitmap's number is the one `nova_paint::Bitmap::id()` and the
    /// hints' `Face::Picture` give (`u64`): one past `u32::MAX` goes through
    /// `Bitmap` and `Forget` whole.
    #[test]
    fn bitmap_ids_take_a_whole_u64() {
        #[derive(Serialize)]
        enum Wire {
            Bitmap { id: u64, w: u32, h: u32 },
            Forget { id: u64 },
        }
        let id = u64::from(u32::MAX) + 1;
        reads_back::<ToDaemon>(&wire::encode(&Wire::Bitmap { id, w: 3, h: 2 }).unwrap(), "Bitmap { id: u32::MAX + 1 }");
        reads_back::<ToDaemon>(&wire::encode(&Wire::Forget { id }).unwrap(), "Forget { id: u32::MAX + 1 }");
    }

    /// The bits of `frame`'s number in nova-remote-scene-v1.xml: 32 for each
    /// `uint`/`int` argument named `seq` of the request (a 64-bit number is
    /// two; `epoch` beside it is another number).
    fn xml_seq_bits() -> usize {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../nova-frame-protocol/protocol/nova-remote-scene-v1.xml");
        let xml = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{} is not readable: {e}", path.display()));
        let start = xml.find(r#"<request name="frame">"#).expect("the XML has the request frame");
        let request = &xml[start..start + xml[start..].find("</request>").expect("the request frame ends")];
        let types: Vec<&str> = request
            .split("<arg ")
            .skip(1)
            .filter(|arg| arg.starts_with(r#"name="seq""#))
            .map(|arg| {
                let at = arg.find(r#"type=""#).expect("each argument of frame has a type") + r#"type=""#.len();
                &arg[at..at + arg[at..].find('"').unwrap()]
            })
            .collect();
        assert!(!types.is_empty(), "frame carries the number of the scene frame");
        types
            .iter()
            .map(|ty| match *ty {
                "uint" | "int" => 32,
                other => panic!("frame's number is a whole number, not {other}"),
            })
            .sum()
    }

    /// The number a commit carries in the XML (`frame`) is the number of
    /// `ToDaemon::Frame` on the program's socket and of the compositor's
    /// `SceneCommit` to the daemon: the same width everywhere, so no side
    /// cuts it.
    #[test]
    fn frame_number_is_as_wide_as_the_xml_seq() {
        let xml = xml_seq_bits();
        let ToDaemon::Frame { seq, .. } = program_says().swap_remove(1) else { panic!("program_says()[1] is a Frame") };
        let frame = std::mem::size_of_val(&seq) * 8;
        let crate::ToDaemon::SceneCommit { seq, .. } = (crate::ToDaemon::SceneCommit { id: nova_remote_protocol::SurfaceId(7), serial: 12, seq: 40 }) else {
            unreachable!()
        };
        let commit = std::mem::size_of_val(&seq) * 8;
        assert_eq!(frame, commit, "ToDaemon::Frame.seq and SceneCommit.seq are one type");
        assert_eq!(xml, frame, "frame's number in nova-remote-scene-v1.xml is {xml} bits, ToDaemon::Frame.seq is {frame}");
    }
}
