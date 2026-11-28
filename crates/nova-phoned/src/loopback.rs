// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test-only loopback bridge to agentd's dedicated phone socket. No production listener.
use std::{io::{self, BufReader, Write}, net::{TcpListener, Shutdown, Ipv4Addr}, os::unix::net::UnixStream, path::PathBuf};

pub(crate) fn run(args: &[String]) -> io::Result<()> {
    let mut args = args.iter().cloned();
    let port: u16 = args.next().ok_or_else(|| io::Error::other("missing port"))?.parse().map_err(io::Error::other)?;
    if args.next().as_deref() != Some("--isolated-agent-socket") { return Err(io::Error::other("explicit isolated phone socket required")); }
    let path = PathBuf::from(args.next().ok_or_else(|| io::Error::other("missing isolated phone socket"))?);
    if args.next().is_some() { return Err(io::Error::other("unexpected arguments")); }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    println!("{}", listener.local_addr()?);
    for tcp in listener.incoming() {
        let tcp = tcp?;
        let mut unix = UnixStream::connect(&path)?;
        let (mut back, mut incoming) = (unix.try_clone()?, tcp.try_clone()?);
        std::thread::Builder::new().name("phone-test-out".into()).spawn(move || {
            let mut tcp = tcp;
            let _ = io::copy(&mut back, &mut tcp);
            let _ = tcp.shutdown(Shutdown::Both);
            let _ = back.shutdown(Shutdown::Both);
        })?;
        std::thread::Builder::new().name("phone-test-in".into()).spawn(move || {
            // Canonical typed requests only. Even an accidentally misconfigured
            // full agent socket cannot receive arbitrary local agent operations.
            for line in nova_child::read::lines(BufReader::new(&mut incoming), nova_agent::wire::MAX_LINE) {
                let nova_child::read::Line::Text(line) = line else { break };
                let Ok(request) = serde_json::from_str::<nova_phone::Request>(&line) else { break };
                if serde_json::to_writer(&mut unix, &request).is_err() || unix.write_all(b"\n").is_err() { break; }
            }
            let _ = unix.shutdown(Shutdown::Both);
            let _ = incoming.shutdown(Shutdown::Both);
        })?;
    }
    Ok(())
}
