// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who may connect to NovaOS's X display: those with its cookie
//! (MIT-MAGIC-COOKIE-1). Without one, any program of the user that reaches
//! the display's sockets is let in, and its abstract socket is reached by
//! every program in the same network namespace, so also by agents of a
//! sandbox copy whose cage hides the user's session (#753). The cookie lives in
//! the session's runtime folder (`nova/xauth/X<N>`), which those cages hide.
//! Apps NovaOS starts get it as `XAUTHORITY`; NovaOS's own connections send
//! it directly. Smithay's window manager connection is a descriptor handed
//! to Xwayland (`-wm`), which needs no cookie.

use std::{
    io::{self, Read, Write},
    os::{
        unix::{
            fs::{DirBuilderExt, OpenOptionsExt},
            net::UnixStream,
        },
    },
    path::{Path, PathBuf},
};
use x11rb::rust_connection::{DefaultStream, RustConnection};

/// The authorization protocol X servers and Xlib share.
const PROTOCOL: &[u8] = b"MIT-MAGIC-COOKIE-1";
/// Xauthority's family for "any address": the entry is for the display
/// number alone, whichever socket or host name the client used.
const FAMILY_WILD: u16 = 0xffff;

/// An X display's cookie and the Xauthority file that holds it, removed
/// with the display.
pub(super) struct XAuth {
    pub(super) cookie: [u8; 16],
    pub(super) path: PathBuf,
}

impl XAuth {
    /// A new cookie for display `number`, written to `<runtime>/nova/xauth/X<number>`
    /// for the user alone. A file left by an earlier NovaOS on that number is replaced.
    pub(super) fn create(runtime: &Path, number: u32) -> io::Result<Self> {
        let mut cookie = [0u8; 16];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut cookie)?;
        let dir = runtime.join("nova/xauth");
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let path = dir.join(format!("X{number}"));
        // Whole or not at all: an app may read it while it is written.
        let tmp = dir.join(format!(".X{number}.{}", std::process::id()));
        let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        file.write_all(&entry(number, &cookie))?;
        drop(file);
        std::fs::rename(&tmp, &path)?;
        Ok(Self { cookie, path })
    }
}

impl Drop for XAuth {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// One Xauthority entry, as `xauth` writes it: family, then address,
/// display number, protocol name and cookie, each a big-endian length and
/// its bytes.
fn entry(number: u32, cookie: &[u8]) -> Vec<u8> {
    let mut out = FAMILY_WILD.to_be_bytes().to_vec();
    for field in [&b""[..], number.to_string().as_bytes(), PROTOCOL, cookie] {
        out.extend((field.len() as u16).to_be_bytes());
        out.extend(field);
    }
    out
}

/// Where X servers and clients keep a display's socket.
const SOCKETS: &str = "/tmp/.X11-unix";

/// A connection of NovaOS's own to X display `display` with `cookie`
/// (screen 0): the running Xwayland's own display, Smithay's.
pub(super) fn connect(display: u32, cookie: &[u8; 16]) -> Result<RustConnection, Box<dyn std::error::Error>> {
    let (stream, _) = DefaultStream::from_unix_stream(socket(Path::new(SOCKETS), display)?)?;
    Ok(RustConnection::connect_to_stream_with_auth_info(stream, 0, PROTOCOL.to_vec(), cookie.to_vec())?)
}

/// The socket of Xwayland's own display `display` in `dir`: the file, never
/// the abstract name. Smithay listens for it on the file alone
/// (`XWayland::spawn` without an abstract socket), and the abstract name
/// `<dir>/X<display>` is whoever's in the network namespace took it: an
/// X server of another container on the host's network (CI's, each with a
/// `/tmp` of its own, so the same display numbers), of a cage or of a
/// NovaOS in a sandbox. `x11rb::connect` tries the abstract name first, and
/// so did this: the cookie was then told to a stranger, who refused it, and
/// the window's app «could not be asked» to paint — shown after
/// [`UNASKED_HOLD`](super::first_paint) with whatever it had, with no word
/// in the log (#1237); a stranger that is another NovaOS's display was
/// started an Xwayland by it.
fn socket(dir: &Path, display: u32) -> io::Result<UnixStream> {
    UnixStream::connect(dir.join(format!("X{display}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// #1237: another X server holds the abstract name of our display's
    /// number (a container on the same network, with a `/tmp` of its own).
    #[test]
    fn our_display_is_reached_by_its_file_though_a_stranger_holds_its_abstract_name() {
        use std::os::{linux::net::SocketAddrExt, unix::net::{SocketAddr, UnixListener}};
        let dir = std::env::temp_dir().join(format!("nova-xsock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let name = dir.join("X7");
        let stranger = UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_os_str().as_encoded_bytes()).unwrap()).unwrap();
        let ours = UnixListener::bind(&name).unwrap();
        for l in [&stranger, &ours] {
            l.set_nonblocking(true).unwrap();
        }
        let _client = socket(&dir, 7).unwrap();
        assert!(ours.accept().is_ok(), "the connection came to our display");
        assert!(stranger.accept().is_err(), "and the stranger heard nothing");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_entry_is_laid_out_as_xauth_writes_it() {
        let e = entry(12, &[0xab; 16]);
        assert_eq!(&e[..4], &[0xff, 0xff, 0, 0], "any address, and an empty one");
        assert_eq!(&e[4..8], &[0, 2, b'1', b'2'], "the display number as text");
        assert_eq!(&e[8..10], &[0, 18]);
        assert_eq!(&e[10..28], PROTOCOL);
        assert_eq!(&e[28..30], &[0, 16]);
        assert_eq!(&e[30..], &[0xab; 16]);
    }

    #[test]
    fn the_cookie_is_the_users_alone_and_goes_with_the_display() {
        let runtime = std::env::temp_dir().join(format!("nova-xauth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&runtime);
        let auth = XAuth::create(&runtime, 3).unwrap();
        assert_eq!(auth.path, runtime.join("nova/xauth/X3"));
        assert_eq!(std::fs::read(&auth.path).unwrap(), entry(3, &auth.cookie));
        assert_eq!(std::fs::metadata(&auth.path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(runtime.join("nova/xauth")).unwrap().permissions().mode() & 0o777, 0o700);
        let next = XAuth::create(&runtime, 3).unwrap();
        assert_ne!(next.cookie, auth.cookie, "every display gets a new cookie");
        drop(auth);
        drop(next);
        assert!(!runtime.join("nova/xauth/X3").exists(), "removed with the display");
        assert_eq!(std::fs::read_dir(runtime.join("nova/xauth")).unwrap().count(), 0, "no temporary file is left");
        std::fs::remove_dir_all(&runtime).unwrap();
    }
}
