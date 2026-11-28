// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Развернуть» through the system's `ssh` (a fake one on PATH, no
//! server). The script's output is the build's log (apt, cargo, git): a
//! byte that is not UTF-8 there does not end the deploy as «could not run ssh».

use nova_remote_client::deploy::{self, Failed, SystemStream};
use nova_remote_client::Server;
use std::io::Cursor;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_log_line_that_is_not_utf8_does_not_fail_the_deploy() {
    let dir = std::env::temp_dir().join(format!("nova-remote-deploy-log-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ssh = dir.join("ssh");
    // Reads stdin to the end as the server's script does, prints a Latin-1
    // byte in the middle of the build's log, and installs (exit 0).
    std::fs::write(&ssh, "#!/bin/sh\ncat >/dev/null\nprintf '== NovaOS\\n'\nprintf 'caf\\351 compiled\\n'\nprintf 'done\\n'\nexit 0\n").unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default());
    std::env::set_var("PATH", path);

    let server = Server::new("", "me@ubuntu", 22).unwrap();
    let mut lines = Vec::new();
    let got = deploy::run(&SystemStream, &server, "pw", Box::new(Cursor::new(b"TARGZ".to_vec())), &mut |l| lines.push(l.to_owned()));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!matches!(got, Err(Failed::NoSsh(_))), "the server installed (exit 0), yet the app says ssh did not run: {got:?}; lines {lines:?}");
    assert_eq!(got, Ok(()), "lines {lines:?}");
    assert!(lines.iter().any(|l| l == "done"), "the log after the odd byte still reaches the person: {lines:?}");
}
