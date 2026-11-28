// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! main as it is now, taken on this Mac and sent to the server: the
//! server may have no way into GitHub, while the
//! Mac does (the person's keys or keychain). A shallow clone of main into a
//! folder of its own, sent as a gzipped tar of its `.git` ([`Source`] reads
//! it); the server unpacks it under `~/.local/src/NovaOS` and checks it out.
//! The folder goes away with the [`Source`].

use super::Failed;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where main comes from.
pub const REPO: &str = "https://github.com/snemesh/navision-source";

/// The `.git` of main's shallow clone as a tar.gz, while `tar` packs it.
pub struct Source {
    dir: PathBuf,
    tar: Child,
    out: ChildStdout,
}

impl Source {
    /// Clone main into a folder of its own under the system's temp folder
    /// and start packing it. Waits for the clone (seconds on a LAN, longer
    /// on a slow link: it is a few tens of MB, git shows no end to cut it at).
    pub fn take() -> Result<Self, Failed> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("nova-deploy-{}-{stamp}", std::process::id()));
        let fail = |detail: String| {
            let _ = std::fs::remove_dir_all(&dir);
            Failed::Fetch(detail)
        };
        let clone = Command::new("git")
            .args(["clone", "-q", "--depth=1", "--branch", "main", REPO])
            .arg(dir.join("src"))
            .stdin(Stdio::null())
            .output()
            .map_err(|e| fail(format!("git не запускается: {e}")))?;
        if !clone.status.success() {
            return Err(fail(last_line(&String::from_utf8_lossy(&clone.stderr))));
        }
        let mut tar = pack(&dir.join("src")).map_err(|e| fail(format!("tar не запускается: {e}")))?;
        let out = tar.stdout.take().ok_or_else(|| fail("у tar нет вывода".into()))?;
        Ok(Self { dir, tar, out })
    }

    /// The commit it sends, for the person: `abcdef12 subject`.
    pub fn commit(&self) -> String {
        Command::new("git")
            .args(["-C"])
            .arg(self.dir.join("src"))
            .args(["log", "-1", "--format=%h %s"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default()
    }
}

/// `tar -cz` of `src`'s `.git` to stdout, without the Mac's own extras
/// (`._` files, extended attributes) that Linux's tar would warn about.
fn pack(src: &Path) -> io::Result<Child> {
    Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .args(if cfg!(target_os = "macos") { &["--no-xattrs", "--no-mac-metadata"][..] } else { &[][..] })
        .args(["-czf", "-", "-C"])
        .arg(src)
        .arg(".git")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.out.read(buf)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // The server may stop reading early (a wrong password, an install
        // that already runs): tar is not waited for to the end.
        let _ = self.tar.kill();
        let _ = self.tar.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn last_line(text: &str) -> String {
    text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_owned()
}
