// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Real kernel sockets and a bounded opaque ciphertext copier. Relay receives no config, identity or TLS keys.
use super::Result;
use std::{io::{Read, Write}, net::Shutdown, os::unix::net::UnixStream, sync::{Arc, Mutex}, thread::{self, JoinHandle}, time::Duration};

const TEST_IO_WATCHDOG: Duration = Duration::from_secs(10); // Synthetic local TLS only; failure catches hangs and Drop wakes the other side.
const MAX_CAPTURE: usize = 128 * 1024; // Fixture ciphertext budget, not a production resource policy.
pub(crate) fn pair() -> (UnixStream, UnixStream) {
    let (a,b) = UnixStream::pair().unwrap();
    for socket in [&a,&b] { socket.set_read_timeout(Some(TEST_IO_WATCHDOG)).unwrap(); socket.set_write_timeout(Some(TEST_IO_WATCHDOG)).unwrap(); }
    (a,b)
}
pub(crate) struct Relay { pub threads: Vec<JoinHandle<Result<()>>>, pub captured: Arc<Mutex<Vec<u8>>> }
impl Relay {
    pub fn between(left: UnixStream, right: UnixStream) -> Self {
        let captured = Arc::new(Mutex::new(Vec::new())); let mut threads = vec![];
        for (mut from, mut to) in [(left.try_clone().unwrap(), right.try_clone().unwrap()), (right, left)] {
            let captured = captured.clone();
            threads.push(thread::spawn(move || {
                let result = (|| {
                    let mut buffer = [0;8192];
                    loop {
                        let n = from.read(&mut buffer)?; if n == 0 { return Ok(()); }
                        { let mut bytes = captured.lock().unwrap();
                            if bytes.len() + n > MAX_CAPTURE { return Err(super::fail("relay capture budget")); }
                            bytes.extend_from_slice(&buffer[..n]); }
                        to.write_all(&buffer[..n])?;
                    }
                })();
                let _ = to.shutdown(Shutdown::Write); let _ = from.shutdown(Shutdown::Read); result
            }));
        }
        Self { threads, captured }
    }
    pub fn finish(self) -> Vec<u8> {
        for thread in self.threads { let _ = thread.join().unwrap(); }
        Arc::try_unwrap(self.captured).unwrap().into_inner().unwrap()
    }
}
pub(crate) fn relayed() -> (UnixStream, UnixStream, Relay) {
    let (client, left) = pair(); let (right, owner) = pair(); (client, owner, Relay::between(left, right))
}
