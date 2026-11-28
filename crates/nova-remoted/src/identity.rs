// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The server's certificate, made once and kept in its state folder
//! (`~/.local/state/nova/remote/`, readable by the user only), so that its
//! fingerprint, which clients pin, survives restarts and updates.

use nova_remote_link::cert::Identity;
use std::{io, path::PathBuf};

fn dir() -> PathBuf {
    nova_paths::xdg::state_home().join("nova").join("remote")
}

/// The kept identity, or a new one written for next time.
pub fn load_or_create(host: &str) -> io::Result<Identity> {
    let dir = dir();
    let (cert, key) = (dir.join("cert.der"), dir.join("key.der"));
    if let (Ok(cert), Ok(key)) = (std::fs::read(&cert), std::fs::read(&key)) {
        return Ok(Identity { cert, key });
    }
    let id = Identity::generate(host).map_err(|e| io::Error::other(format!("making a certificate: {e}")))?;
    // The key first: a certificate without its key would be kept forever.
    nova_paths::file::write_private(&key, &id.key)?;
    nova_paths::file::write_private(&cert, &id.cert)?;
    tracing::info!(fingerprint = %id.fingerprint(), "remote: made the server's certificate");
    Ok(id)
}
