// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Starting an Xwayland process on NovaOS's sockets, through the wrapper
//! that hands them over.

use super::Instance;
use crate::state::NovaState;
use smithay::{
    reexports::{
        calloop::{
            generic::{FdWrapper, Generic},
            Interest, Mode,
        },
        rustix,
    },
    xwayland::{XWayland, XWaylandClientData},
};
use std::{
    io,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::fs::PermissionsExt,
    },
    path::{Path, PathBuf},
    process::Stdio,
};

/// Smithay runs `Xwayland` from `PATH`; this one, first in its `PATH`,
/// runs the real one with NovaOS's sockets added.
pub(super) const WRAPPER: &str = "#!/bin/sh
# Written by nova-comp (crates/nova-comp/src/xwayland.rs): Smithay starts
# Xwayland on X sockets of its own; this adds the display NovaOS listens on.
exec \"$NOVA_XWAYLAND\" \"$@\" $NOVA_XWAYLAND_ARGS
";

impl NovaState {
    pub(super) fn spawn_xwayland(&mut self) -> anyhow::Result<()> {
        let x = self.xwayland.display.as_ref().ok_or_else(|| anyhow::anyhow!("no X display"))?;
        let wrapper = write_wrapper()?;
        // Duplicates without close-on-exec, so Xwayland inherits them; ours
        // stay closed to every other program NovaOS starts.
        let fds: Vec<OwnedFd> = x.sockets.iter().map(rustix::io::dup).collect::<Result<_, _>>()?;
        let raw: Vec<i32> = fds.iter().map(|fd| fd.as_raw_fd()).collect();
        let scale = self.wm.primary_scale();
        let path = std::env::var("PATH").unwrap_or_default();
        let envs = [
            ("PATH", format!("{}:{path}", wrapper.display())),
            ("NOVA_XWAYLAND", x.xwayland.to_string_lossy().into_owned()),
            ("NOVA_XWAYLAND_ARGS", xwayland_args(&raw, &x.auth.path, scale)),
        ];
        let number = x.number;
        let (xwayland, client) = XWayland::spawn(&self.dh, None, envs, false, Stdio::null(), Stdio::null(), |_| ())?;
        drop(fds);
        // X11 apps draw at the monitor's resolution (see the module docs).
        if let Some(data) = client.get_data::<XWaylandClientData>() {
            data.compositor_state.set_client_scale(scale);
        }
        // Smithay's own source cannot tell an Xwayland that died before it
        // was ready from one still starting, so readiness is watched here.
        // Safety: the descriptor belongs to `xwayland`, kept in the instance
        // until this source is gone.
        let fd = unsafe { FdWrapper::new(xwayland.poll_fd().as_raw_fd()) };
        let token = self
            .loop_handle
            .insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, _, state| Ok(state.xwayland_progress()))
            .map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
        tracing::info!(display = number, scale, "starting Xwayland for an X11 app");
        self.xwayland.instance = Some(Instance { xwayland, client, starting: Some(token), scale, seen: scale });
        self.xwayland.windows.clear();
        self.x11_active_reset();
        Ok(())
    }
}

/// Put [`WRAPPER`] where it can be run, and return its directory.
fn write_wrapper() -> io::Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set"))?;
    let dir = Path::new(&runtime).join("nova").join("xwayland");
    let file = dir.join("Xwayland");
    if std::fs::read_to_string(&file).is_ok_and(|s| s == WRAPPER) {
        return Ok(dir);
    }
    std::fs::create_dir_all(&dir)?;
    // Several compositors (tests) may write it at once: whole or not at all.
    let tmp = dir.join(format!(".Xwayland.{}", std::process::id()));
    std::fs::write(&tmp, WRAPPER)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&tmp, &file)?;
    Ok(dir)
}

/// What the wrapper adds to Smithay's arguments: NovaOS's sockets (by
/// descriptor), the cookie clients must bring (`auth.rs`; the runtime
/// folder's path has no spaces the wrapper would split) and the screen's
/// DPI for the scale.
fn xwayland_args(fds: &[i32], auth: &Path, scale: f64) -> String {
    let mut args: Vec<String> = fds.iter().flat_map(|fd| ["-listenfd".to_owned(), fd.to_string()]).collect();
    args.extend(["-auth".to_owned(), auth.display().to_string(), "-dpi".to_owned(), dpi(scale).to_string()]);
    args.join(" ")
}

fn dpi(scale: f64) -> i32 {
    (96.0 * scale).round() as i32
}

pub(super) fn find_in_path(prog: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(prog)).find(|p| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-x11-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".X11-unix")).unwrap();
        dir
    }

    #[test]
    fn xwayland_gets_our_sockets_and_the_scale() {
        let auth = Path::new("/run/user/1000/nova/xauth/X0");
        assert_eq!(xwayland_args(&[7, 9], auth, 2.0), "-listenfd 7 -listenfd 9 -auth /run/user/1000/nova/xauth/X0 -dpi 192");
        assert_eq!(dpi(1.5), 144);
    }

    #[test]
    fn the_wrapper_runs_the_real_xwayland_with_our_arguments() {
        let dir = root("wrapper");
        let script = dir.join("Xwayland");
        std::fs::write(&script, WRAPPER).unwrap();
        let out = std::process::Command::new("sh")
            .arg(&script)
            .args([":5", "-rootless"])
            .env("NOVA_XWAYLAND", "echo")
            .env("NOVA_XWAYLAND_ARGS", "-listenfd 7 -dpi 192")
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), ":5 -rootless -listenfd 7 -dpi 192\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
