// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Disk images through udisks2: whole-device descriptors from
//! `Block.OpenForBackup` and `OpenForRestore` (polkit `open-device`, the
//! NovaOS password window may ask), `Block.Rescan`, `Manager.LoopSetup`
//! over a file descriptor of ours (polkit `loop-setup`) and `Loop.Delete`.
//! The calls are planned purely and checked by tests; none is ever sent
//! to a real device by them.

use super::bus::{DEST, MANAGER};
use super::error::from_zbus;
use super::exec::{dict, Wire};
use super::plan::{base, Args, Call, Opt, Options, Reply};
use super::read::BLOCK;
use super::MANAGER_IFACE;
use crate::image::Opener;
use crate::model::ObjectId;
use crate::op::{ImageOp, OpError};
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};
use zbus::blocking::Connection;
use zbus::zvariant::{DynamicType, Fd, OwnedFd, OwnedObjectPath};

const LOOP: &str = "org.freedesktop.UDisks2.Loop";

/// A call that hands a descriptor over or back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FdCall {
    pub path: String,
    pub iface: &'static str,
    pub method: &'static str,
    pub opts: Options,
}

fn fd_call(path: &str, iface: &'static str, method: &'static str, opts: Options) -> FdCall {
    FdCall { path: path.to_string(), iface, method, opts }
}

/// `Block.OpenForBackup`: a read-only descriptor of the whole device.
pub fn backup(block: &ObjectId) -> FdCall {
    fd_call(block.as_str(), BLOCK, "OpenForBackup", base())
}

/// `Block.OpenForRestore`: a writable one.
pub fn restore(block: &ObjectId) -> FdCall {
    fd_call(block.as_str(), BLOCK, "OpenForRestore", base())
}

/// `Block.Rescan`.
pub fn rescan(block: &ObjectId) -> FdCall {
    fd_call(block.as_str(), BLOCK, "Rescan", base())
}

/// `Manager.LoopSetup(fd, options)`: partitions are scanned, read-only
/// unless asked otherwise.
pub fn loop_setup(read_only: bool) -> FdCall {
    let mut o = base();
    o.insert("read-only", Opt::Bool(read_only));
    fd_call(MANAGER, MANAGER_IFACE, "LoopSetup", o)
}

/// The body of `c`: the descriptor handed over first when there is one
/// (`LoopSetup`), then the options.
pub(super) fn body<W: Wire>(c: &FdCall, fd: Option<BorrowedFd<'_>>, w: W) -> W::Out {
    match fd {
        Some(fd) => w.send(&(Fd::from(fd), dict(&c.opts))),
        None => w.send(&(dict(&c.opts),)),
    }
}

/// An [`FdCall`] on the system bus.
pub(super) struct OnBus<'a> {
    pub conn: &'a Connection,
    pub call: &'a FdCall,
}

impl Wire for OnBus<'_> {
    type Out = Result<zbus::message::Message, OpError>;
    fn send<B: serde::Serialize + DynamicType>(self, b: &B) -> Self::Out {
        let c = self.call;
        self.conn.call_method(Some(DEST), c.path.as_str(), Some(c.iface), c.method, b).map_err(|e| from_zbus(e, false))
    }
}

/// Sends `c` and takes the descriptor udisks2 hands back.
pub(super) fn open_fd(conn: &Connection, c: &FdCall) -> Result<File, OpError> {
    let reply = body(c, None, OnBus { conn, call: c })?;
    let fd: OwnedFd = reply.body().deserialize().map_err(|e| OpError::Failed(format!("unexpected reply to {}: {e}", c.method)))?;
    Ok(File::from(std::os::fd::OwnedFd::from(fd)))
}

/// The plain calls of an image operation: only a detach is one
/// (`Loop.Delete` on the loop device, once what is on it is unmounted).
pub fn plan(op: &ImageOp) -> Result<Vec<Call>, OpError> {
    match op {
        ImageOp::Detach { device } => Ok(vec![Call { path: device.0.clone(), iface: LOOP, method: "Delete", args: Args::Opts(base()), reply: Reply::Nothing }]),
        _ => Err(OpError::Invalid("a disk image copy runs on its own, not as a call".into())),
    }
}

/// The adapter's [`Opener`]: the calls above on the system bus.
pub struct Bus(pub Connection);

impl Opener for Bus {
    fn open_for_backup(&mut self, block: &ObjectId) -> Result<File, OpError> {
        open_fd(&self.0, &backup(block))
    }

    fn open_for_restore(&mut self, block: &ObjectId) -> Result<File, OpError> {
        open_fd(&self.0, &restore(block))
    }

    fn rescan(&mut self, block: &ObjectId) -> Result<(), OpError> {
        let c = rescan(block);
        body(&c, None, OnBus { conn: &self.0, call: &c }).map(|_| ())
    }

    fn loop_setup(&mut self, file: File, read_only: bool) -> Result<ObjectId, OpError> {
        let c = loop_setup(read_only);
        let reply = body(&c, Some(file.as_fd()), OnBus { conn: &self.0, call: &c })?;
        let path: OwnedObjectPath = reply.body().deserialize().map_err(|e| OpError::Failed(format!("unexpected reply to LoopSetup: {e}")))?;
        Ok(ObjectId::new(path.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_may_ask(o: &Options) -> bool {
        o.get("auth.no_user_interaction") == Some(&Opt::Bool(false))
    }

    #[test]
    fn descriptors_come_from_the_block_device() {
        let b = ObjectId::new("/org/freedesktop/UDisks2/block_devices/sdb");
        for (c, method) in [(backup(&b), "OpenForBackup"), (restore(&b), "OpenForRestore"), (rescan(&b), "Rescan")] {
            assert_eq!((c.path.as_str(), c.iface, c.method), (b.as_str(), "org.freedesktop.UDisks2.Block", method));
            assert!(agent_may_ask(&c.opts) && c.opts.len() == 1, "{:?}", c.opts);
        }
    }

    #[test]
    fn loops_are_set_up_on_the_manager_and_deleted_on_the_loop() {
        let c = loop_setup(true);
        assert_eq!((c.path.as_str(), c.iface, c.method), ("/org/freedesktop/UDisks2/Manager", "org.freedesktop.UDisks2.Manager", "LoopSetup"));
        assert_eq!(c.opts.get("read-only"), Some(&Opt::Bool(true)));
        assert!(agent_may_ask(&c.opts));
        assert_eq!(loop_setup(false).opts.get("read-only"), Some(&Opt::Bool(false)));
        let lp = ObjectId::new("/org/freedesktop/UDisks2/block_devices/loop12");
        let calls = plan(&ImageOp::Detach { device: lp.clone() }).unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!((calls[0].path.as_str(), calls[0].iface, calls[0].method), (lp.as_str(), LOOP, "Delete"));
        assert!(matches!(&calls[0].args, Args::Opts(o) if agent_may_ask(o)));
        assert!(plan(&ImageOp::Attach { file: "/a.iso".into(), read_only: true }).is_err());
    }
}
