// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The fake's drives for the speed test: a device that stores nothing and
//! keeps a clock of its own, so each transfer takes as long as on the real
//! drive (an NVMe at 6.9 GB/s, the Seagate slowing from its outer tracks
//! inwards, 8 ms seeks) while the run itself sleeps only a little.

use crate::bench::{BlockDev, DevOpener};
use crate::model::{Connection, Drive, Rotation};
use crate::op::OpError;
use std::io;
use std::time::Duration;

/// How a simulated drive performs: bytes per second at the start of the
/// disk, the share of that left at its end, and the access time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    pub read: f64,
    pub write: f64,
    pub inner: f64,
    pub access: Duration,
}

impl Profile {
    pub fn of(d: &Drive) -> Profile {
        match (d.rotation, d.connection) {
            (Rotation::Spinning(_), _) => Profile { read: 0.27e9, write: 0.26e9, inner: 0.55, access: Duration::from_micros(8_400) },
            (_, Connection::Nvme) => Profile { read: 6.9e9, write: 6.4e9, inner: 1.0, access: Duration::from_micros(80) },
            (_, Connection::Usb | Connection::Card) => Profile { read: 0.09e9, write: 0.03e9, inner: 1.0, access: Duration::from_micros(500) },
            _ => Profile { read: 0.51e9, write: 0.47e9, inner: 1.0, access: Duration::from_micros(100) },
        }
    }
}

/// Opens the fake's drives; `pace` is how much real time a transfer may
/// take at most (zero: none, for tests).
pub struct FakeOpener {
    pub pace: Duration,
}

impl DevOpener for FakeOpener {
    fn open(&self, drive: &Drive, _writable: bool) -> Result<Box<dyn BlockDev>, OpError> {
        if drive.size == 0 {
            return Err(OpError::NotSupported(format!("{} has no medium", drive.device)));
        }
        Ok(Box::new(FakeDev { size: drive.size, profile: Profile::of(drive), clock: Duration::ZERO, pace: self.pace, n: 0 }))
    }
}

/// A device that reads zeros and forgets writes, at its profile's speed.
pub struct FakeDev {
    size: u64,
    profile: Profile,
    clock: Duration,
    pace: Duration,
    n: u64,
}

impl FakeDev {
    /// Speed at `offset` from `base`: falling towards the inner tracks, with
    /// a little deterministic ripple.
    fn rate(&self, base: f64, offset: u64) -> f64 {
        let at = offset as f64 / self.size.max(1) as f64;
        let ripple = 1.0 + 0.03 * ((offset / 4096) as f64 * 0.37 + self.n as f64 * 1.3).sin();
        base * (1.0 - (1.0 - self.profile.inner) * at) * ripple
    }

    fn pass(&mut self, took: Duration, big: bool) {
        self.clock += took;
        self.n += 1;
        // Random reads are many and short: sleep for one in fifty of them.
        if !self.pace.is_zero() && (big || self.n.is_multiple_of(50)) {
            std::thread::sleep(took.min(self.pace));
        }
    }

    fn transfer(&mut self, len: usize, offset: u64, base: f64) -> io::Result<()> {
        if offset + len as u64 > self.size {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end"));
        }
        let took = if len <= 64 * 1024 {
            // Seeks vary: from 70 % to 130 % of the drive's access time.
            let k = 1.0 + 0.3 * ((offset / 4096) as f64 * 0.731 + self.n as f64 * 2.17).sin();
            self.profile.access.mul_f64(k)
        } else {
            Duration::from_secs_f64(len as f64 / self.rate(base, offset))
        };
        self.pass(took, len > 64 * 1024);
        Ok(())
    }
}

impl BlockDev for FakeDev {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        buf.fill(0);
        let base = self.profile.read;
        self.transfer(buf.len(), offset, base)
    }

    fn write_at(&mut self, buf: &[u8], offset: u64) -> io::Result<()> {
        let base = self.profile.write;
        self.transfer(buf.len(), offset, base)
    }

    fn direct(&self) -> bool {
        true
    }

    fn now(&self) -> Duration {
        self.clock
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::{run, Spec};
    use crate::fake::server;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn simulated_drives_measure_as_their_profile() {
        let s = server();
        let opener = FakeOpener { pace: Duration::ZERO };
        let spec = Spec { write: true, access: 200, ..Spec::default() };
        let mut nvme = opener.open(&s.drives[0], false).unwrap();
        let r = run(nvme.as_mut(), &spec, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let read = r.read_stats().unwrap();
        assert!((read.avg / 1e9 - 6.9).abs() < 0.3, "{read:?}");
        assert!((r.write_stats().unwrap().avg / 1e9 - 6.4).abs() < 0.3);
        assert!((r.access_time().unwrap() - 80e-6).abs() < 10e-6, "{:?}", r.access_time());
        assert_eq!(r.read.len(), 100);
        // The Seagate spins: slower at the end than at the start.
        let mut hdd = opener.open(&s.drives[1], false).unwrap();
        let r = run(hdd.as_mut(), &Spec { access: 10, ..Spec::default() }, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert!(r.read[99].rate < r.read[0].rate * 0.7);
        assert!(r.access_time().unwrap() > 8e-3);
    }
}
