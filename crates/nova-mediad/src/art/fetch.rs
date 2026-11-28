// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a cover's bytes come from, by its address: a file (`file://` —
//! browsers keep covers in temporary files) is read, the web (`https://` —
//! YouTube Music's covers) is fetched by `curl`, a process of its own with
//! a time limit, so this service needs no TLS of its own. A native HTTP
//! client would be another [`Fetch`].

use nova_paths::uri::file_path;
use std::{io::Read, process::{Command, Stdio}};

/// Larger covers are not read.
pub const MAX_BYTES: u64 = 16 << 20;
/// How long the web may take.
const WEB_SECONDS: u32 = 15;

pub trait Fetch: Send {
    fn fetch(&self, url: &str) -> Result<Vec<u8>, String>;
}

/// Files, and the web through `curl`.
pub struct Fetcher;

impl Fetch for Fetcher {
    fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
        if let Some(path) = file_path(url) {
            return file(&path);
        }
        if url.starts_with("https://") || url.starts_with("http://") {
            return curl(url);
        }
        Err(format!("обложка не по адресу файла или сайта: {url}"))
    }
}

/// A cover in a file. Only a plain file is read, and never past the limit:
/// a player may name anything, and a device or a pipe says its length is
/// 0 while reading it never ends (`/dev/zero`) or never starts (a FIFO
/// nobody writes to).
fn file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(format!("обложка не в обычном файле: {}", path.display()));
    }
    if meta.len() > MAX_BYTES {
        return Err(format!("{} МБ: слишком большая обложка", meta.len() >> 20));
    }
    let mut bytes = Vec::new();
    // A file that grew since it was measured is still not read whole.
    std::fs::File::open(path).and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("слишком большая обложка".into());
    }
    Ok(bytes)
}

fn curl(url: &str) -> Result<Vec<u8>, String> {
    let mut child = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--location", "--proto", "=https,http", "--max-redirs", "5"])
        .args(["--max-time", &WEB_SECONDS.to_string(), "--max-filesize", &MAX_BYTES.to_string()])
        // `--` keeps an address that starts with a dash from being an option.
        .arg("--")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl: {e}"))?;
    let mut bytes = Vec::new();
    let read = child.stdout.take().map(|out| out.take(MAX_BYTES + 1).read_to_end(&mut bytes));
    if bytes.len() as u64 > MAX_BYTES {
        let _ = child.kill();
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if let Some(Err(err)) = read {
        return Err(err.to_string());
    }
    if !output.status.success() {
        return Err(format!("curl: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    if bytes.len() as u64 > MAX_BYTES {
        return Err("слишком большая обложка".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_read_and_odd_addresses_refused() {
        let dir = std::env::temp_dir().join(format!("nova-mediad-fetch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cover.png");
        std::fs::write(&path, b"png bytes").unwrap();
        assert_eq!(Fetcher.fetch(&format!("file://{}", path.display())).unwrap(), b"png bytes");
        assert!(Fetcher.fetch(&format!("file://{}", dir.join("none").display())).is_err());
        assert!(Fetcher.fetch("data:image/png;base64,AAAA").is_err());
        assert!(Fetcher.fetch("ftp://x/y").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_device_or_a_pipe_is_not_read_as_a_cover() {
        // #932: `/dev/zero` says it is 0 bytes long and was read without end;
        // a FIFO nobody writes to held the service on `open`.
        assert!(Fetcher.fetch("file:///dev/zero").is_err());
        let dir = std::env::temp_dir().join(format!("nova-mediad-pipe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pipe = dir.join("cover");
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        assert!(Fetcher.fetch(&format!("file://{}", pipe.display())).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
