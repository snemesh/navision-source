// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Drives opened for the speed test the way GNOME Disks opens them:
//! `Block.OpenForBenchmark` hands back a file descriptor already opened
//! with O_DIRECT (and O_SYNC when writable); polkit asks for the password
//! (`open-device`, `open-device-system`) through NovaOS's agent.

use super::bus;
use super::image::{open_fd, FdCall};
use super::plan::{base, Opt, Options};
use super::read::BLOCK;
use crate::bench::{BlockDev, DevOpener, FdDev};
use crate::model::Drive;
use crate::op::OpError;

/// The options of `OpenForBenchmark`.
pub fn options(writable: bool) -> Options {
    let mut o = base();
    o.insert("writable", Opt::Bool(writable));
    o
}

/// `Block.OpenForBenchmark` on the drive's whole block device.
pub fn call(drive: &Drive, writable: bool) -> FdCall {
    FdCall { path: drive.block.0.clone(), iface: BLOCK, method: "OpenForBenchmark", opts: options(writable) }
}

/// Opens drives through udisks2 on the system bus.
pub struct Opener;

impl DevOpener for Opener {
    fn open(&self, drive: &Drive, writable: bool) -> Result<Box<dyn BlockDev>, OpError> {
        let conn = bus::system()?;
        let file = open_fd(&conn, &call(drive, writable))?;
        let dev = FdDev::from_fd(file.into(), true).map_err(|e| OpError::Failed(format!("{}: {e}", drive.device)))?;
        Ok(Box::new(dev))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_let_polkit_ask_and_say_whether_to_write() {
        let o = options(true);
        assert_eq!(o.get("auth.no_user_interaction"), Some(&Opt::Bool(false)));
        assert_eq!(o.get("writable"), Some(&Opt::Bool(true)));
        assert_eq!(options(false).get("writable"), Some(&Opt::Bool(false)));
        assert_eq!(o.len(), 2);
    }
}
