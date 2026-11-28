// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The udisks2 adapter: the disks as the udisks2 service on the system bus
//! shows them (the service GNOME Disks uses), its signals, and operations
//! as its method calls. Calls let a polkit agent ask for a password.

mod bench;
mod bus;
#[cfg(test)]
mod contract;
mod describe;
mod error;
mod exec;
mod image;
mod plan;
pub(crate) mod probe;
mod props;
mod read;

pub(crate) use describe::planned;

use crate::model::{FsSupport, ResizeCaps, Snapshot};
use crate::op::{ImageOp, Op, OpError, Outcome};
use crate::source::{DiskSource, OpRunner, Wake};
use props::{Objects, Props};
use std::collections::HashMap;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const MANAGER_IFACE: &str = "org.freedesktop.UDisks2.Manager";

/// `Manager.CanFormat(s) → (bs)`: whether, and the program missing.
type CanFormat = (bool, String);
/// `Manager.CanResize(s) → (bts)`: whether, the `ResizeFlags`, the program missing.
type CanResize = (bool, u64, String);

/// The udisks2 source. Connects on the first read, on the service's worker
/// thread, so creating it never blocks.
#[derive(Default)]
pub struct Udisks {
    conn: Option<Connection>,
    /// Filesystems and encryption types: fixed while the service runs.
    manager: Option<(Vec<FsSupport>, Vec<String>)>,
}

impl Udisks {
    pub fn new() -> Udisks {
        Udisks::default()
    }

    fn conn(&mut self) -> Result<Connection, OpError> {
        if let Some(conn) = &self.conn {
            return Ok(conn.clone());
        }
        let conn = bus::system()?;
        self.conn = Some(conn.clone());
        Ok(conn)
    }
}

impl DiskSource for Udisks {
    fn read(&mut self) -> Result<Snapshot, OpError> {
        let conn = self.conn()?;
        let raw: HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>> =
            bus::call(&conn, bus::ROOT, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &()).map_err(|e| {
                // udisks2 restarted: forget what it said of itself.
                self.manager = None;
                error::from_zbus(e, false)
            })?;
        let objects: Objects = raw.into_iter().map(|(path, ifs)| (path.to_string(), ifs.into_iter().map(|(i, p)| (i, Props(p))).collect())).collect();
        let mut snap = read::build(&objects, &read::Probe { slaves: &probe::slaves, usage: &probe::usage });
        if self.manager.is_none() {
            self.manager = Some(manager(&conn));
        }
        if let Some((filesystems, encryption)) = &self.manager {
            snap.filesystems = filesystems.clone();
            snap.encryption = encryption.clone();
        }
        Ok(snap)
    }

    fn watch(&mut self, wake: Wake) {
        match self.conn() {
            Ok(conn) => bus::watch(&conn, &wake),
            Err(err) => tracing::warn!(%err, "cannot watch udisks2"),
        }
    }

    fn runner(&self) -> Box<dyn OpRunner> {
        Box::new(Runner { conn: self.conn.clone() })
    }

    fn bench(&self) -> std::sync::Arc<dyn crate::bench::DevOpener> {
        std::sync::Arc::new(bench::Opener)
    }

    fn ops(&self) -> Option<std::sync::Arc<dyn crate::bench::DiskOps>> {
        Some(std::sync::Arc::new(Ops(std::sync::Mutex::new(Udisks::new()))))
    }
}

/// udisks2 for a speed test that frees its drive: a connection of its own,
/// made on the run's thread at its first read.
struct Ops(std::sync::Mutex<Udisks>);

impl crate::bench::DiskOps for Ops {
    fn read(&self) -> Result<Snapshot, OpError> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).read()
    }

    fn runner(&self) -> Box<dyn OpRunner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).runner()
    }
}

/// The filesystems udisks2 can make and resize, and its encryption types
/// with the default first.
fn manager(conn: &Connection) -> (Vec<FsSupport>, Vec<String>) {
    let props: HashMap<String, OwnedValue> = bus::call(conn, bus::MANAGER, "org.freedesktop.DBus.Properties", "GetAll", &(MANAGER_IFACE,)).unwrap_or_default();
    let props = Props(props);
    let filesystems = props
        .list("SupportedFilesystems")
        .into_iter()
        .map(|kind| {
            let (can_format, missing) = bus::call::<_, CanFormat>(conn, bus::MANAGER, MANAGER_IFACE, "CanFormat", &(kind.as_str(),)).unwrap_or((false, String::new()));
            let resize = bus::call::<_, CanResize>(conn, bus::MANAGER, MANAGER_IFACE, "CanResize", &(kind.as_str(),))
                .ok()
                .filter(|r| r.0)
                .map_or(ResizeCaps::default(), |r| ResizeCaps::from_bits(r.1));
            FsSupport { kind, can_format, missing, resize }
        })
        .collect();
    let default = props.str("DefaultEncryptionType");
    let mut encryption = props.list("SupportedEncryptionTypes");
    encryption.sort_by_key(|e| *e != default);
    (filesystems, encryption)
}

struct Runner {
    conn: Option<Connection>,
}

impl Runner {
    fn conn(&self) -> Result<Connection, OpError> {
        match &self.conn {
            Some(conn) => Ok(conn.clone()),
            None => bus::system(),
        }
    }
}

impl OpRunner for Runner {
    fn run(&mut self, op: &Op, snap: &Snapshot) -> Result<Outcome, OpError> {
        if let Op::Image(i) = op {
            if !matches!(i, ImageOp::Detach { .. }) {
                return self.run_tracked(op, snap, &crate::jobs::Tracker::none());
            }
        }
        let conn = self.conn()?;
        let mut outcome = Outcome::Done;
        for call in plan::plan(op, snap)? {
            let got = exec::exec(&conn, &call)?;
            outcome = plan::fold(op, &call, got, outcome)?;
        }
        Ok(outcome)
    }

    /// Image copies run here, on the operation's thread, over descriptors
    /// udisks2 hands out.
    fn run_tracked(&mut self, op: &Op, snap: &Snapshot, job: &crate::jobs::Tracker) -> Result<Outcome, OpError> {
        match op {
            Op::Image(i) if !matches!(i, ImageOp::Detach { .. }) => crate::image::flow::run(&mut image::Bus(self.conn()?), i, snap, job),
            _ => self.run(op, snap),
        }
    }
}
