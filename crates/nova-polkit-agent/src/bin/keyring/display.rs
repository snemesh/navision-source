// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The desktop's Wayland socket, waited for without polling. D-Bus may
//! start the prompter before NovaOS has a screen: a program asked for a
//! secret while the session was still starting (the reboot of 27.10.2026,
//! when gcr-prompter died with «cannot open display» and the keyring stayed
//! locked). The prompt then waits for the socket to appear — inotify on the
//! runtime folder, asleep until it is created — instead of failing.

use std::{
    ffi::CString,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

/// The socket NovaOS's desktop listens on (`NOVA_WAYLAND_SOCKET`'s default
/// in scripts/nova-session), when the activation environment names none.
const DESKTOP: &str = "wayland-nova";

/// The display to connect to: the environment's, else the desktop's.
pub fn name() -> String {
    std::env::var("WAYLAND_DISPLAY").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| DESKTOP.to_owned())
}

/// Where display `name` lives.
pub fn socket(name: &str) -> Option<PathBuf> {
    if Path::new(name).is_absolute() {
        return Some(PathBuf::from(name));
    }
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| Path::new(&d).join(name))
}

/// Whether a screen may still come to `socket`: only in the user's own
/// runtime folder (`/run/user/<uid>`), where NovaOS's desktop starts. A
/// gnome-keyring on a private test bus with a runtime folder of its own
/// (other sessions' headless checks find this prompter through the user's
/// activation file) never gets one: its prompt is refused at once, as
/// gcr-prompter refuses without a display, instead of waiting for ever.
pub fn may_come(socket: &Path) -> bool {
    // SAFETY: geteuid has no preconditions.
    let own = PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() }));
    socket.parent() == Some(own.as_path())
}

/// Returns once `path` exists; sleeps in `read` on its folder until then.
/// Fails only if the folder cannot be watched.
pub fn wait(path: &Path) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    let (Some(dir), Some(file)) = (path.parent(), path.file_name()) else {
        return Err(std::io::Error::other("a display socket with no folder"));
    };
    tracing::info!(socket = %path.display(), "keyring prompter: waiting for the desktop to show the prompt");
    let dir = CString::new(dir.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    // SAFETY: plain inotify calls; the descriptor is closed by `Fd`.
    let fd = Fd(unsafe { libc::inotify_init1(libc::IN_CLOEXEC) });
    if fd.0 < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `dir` is a valid C string for the duration of the call.
    if unsafe { libc::inotify_add_watch(fd.0, dir.as_ptr(), libc::IN_CREATE | libc::IN_MOVED_TO) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Created between the first look and the watch: seen here.
    if path.exists() {
        return Ok(());
    }
    let mut buf = [0u8; 4096];
    loop {
        // SAFETY: reads into a buffer this function owns.
        let n = unsafe { libc::read(fd.0, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if names(&buf[..n as usize]).any(|n| n == file.as_bytes()) || path.exists() {
            return Ok(());
        }
    }
}

struct Fd(libc::c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            // SAFETY: the descriptor is ours and closed once.
            unsafe { libc::close(self.0) };
        }
    }
}

/// The file names of the inotify events in `buf`.
fn names(buf: &[u8]) -> impl Iterator<Item = &[u8]> {
    let header = std::mem::size_of::<libc::inotify_event>();
    let mut at = 0;
    std::iter::from_fn(move || {
        while at + header <= buf.len() {
            // SAFETY: an inotify_event header lies at `at`; read unaligned.
            let ev: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf[at..].as_ptr().cast()) };
            let start = at + header;
            let end = (start + ev.len as usize).min(buf.len());
            at = end;
            if ev.len > 0 {
                let name = &buf[start..end];
                return Some(name.split(|&b| b == 0).next().unwrap_or(name));
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_socket_made_later_ends_the_wait() {
        let dir = std::env::temp_dir().join(format!("nova-display-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wayland-test");
        let waiter = {
            let path = path.clone();
            std::thread::spawn(move || wait(&path))
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(dir.join("other"), b"").unwrap();
        std::fs::write(&path, b"").unwrap();
        waiter.join().unwrap().unwrap();
        wait(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_screen_comes_only_to_the_users_own_runtime_folder() {
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        assert!(may_come(Path::new(&format!("/run/user/{uid}/wayland-nova"))));
        assert!(!may_come(Path::new("/tmp/nb.x/wayland-nova")));
        assert!(!may_come(Path::new(&format!("/run/user/{uid}/krc.x/wayland-nova"))));
    }

    #[test]
    fn an_absolute_display_is_its_own_socket() {
        assert_eq!(socket("/run/x/wayland-9"), Some(PathBuf::from("/run/x/wayland-9")));
    }
}
