// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Planned calls sent to udisks2 over the system bus, their replies read
//! into an [`Outcome`]. The body of every call is built in one place
//! ([`body`]) for the bus and for the test that checks it against udisks2's
//! own interfaces.

use super::bus::DEST;
use super::error::from_zbus;
use super::plan::{Args, Call, Opt, Options, Reply};
use crate::model::ObjectId;
use crate::op::{OpError, Outcome};
use std::collections::HashMap;
use zbus::blocking::Connection;
use zbus::message::Message;
use zbus::zvariant::{DynamicType, OwnedObjectPath, Value};

pub(super) fn dict(opts: &Options) -> HashMap<&str, Value<'_>> {
    opts.iter()
        .map(|(k, v)| {
            let v = match v {
                Opt::Bool(b) => Value::Bool(*b),
                Opt::Str(s) => Value::from(s.as_str()),
            };
            (*k, v)
        })
        .collect()
}

/// What takes a call's body: the bus sends it, a test reads its signature.
pub(super) trait Wire {
    type Out;
    fn send<B: serde::Serialize + DynamicType>(self, body: &B) -> Self::Out;
}

/// The arguments of a call, as the tuple that goes on the wire.
pub(super) fn body<W: Wire>(args: &Args, w: W) -> W::Out {
    match args {
        Args::Opts(o) => w.send(&(dict(o),)),
        Args::Str(s, o) => w.send(&(s.as_str(), dict(o))),
        Args::Str2(a, b, o) => w.send(&(a.as_str(), b.as_str(), dict(o))),
        Args::Size(n, o) => w.send(&(*n, dict(o))),
        Args::Create { offset, size, kind, name, opts } => w.send(&(*offset, *size, kind.as_str(), name.as_str(), dict(opts))),
        Args::CreateFormat { offset, size, kind, name, opts, fs, format } => {
            w.send(&(*offset, *size, kind.as_str(), name.as_str(), dict(opts), fs.as_str(), dict(format)))
        }
    }
}

/// A method call of udisks2 on the system bus.
struct Bus<'a> {
    conn: &'a Connection,
    call: &'a Call,
}

impl Wire for Bus<'_> {
    type Out = zbus::Result<Message>;
    fn send<B: serde::Serialize + DynamicType>(self, b: &B) -> Self::Out {
        self.conn.call_method(Some(DEST), self.call.path.as_str(), Some(self.call.iface), self.call.method, b)
    }
}

/// Sends `call` and waits for its reply, however long the work takes.
pub fn exec(conn: &Connection, call: &Call) -> Result<Outcome, OpError> {
    let unlocking = matches!(call.method, "Unlock" | "ChangePassphrase");
    let reply = body(&call.args, Bus { conn, call }).map_err(|e| from_zbus(e, unlocking))?;
    let body = reply.body();
    let method = call.method;
    let bad = |e: zbus::Error| OpError::Failed(format!("unexpected reply to {method}: {e}"));
    Ok(match call.reply {
        Reply::Nothing => Outcome::Done,
        Reply::MountPath => Outcome::Mounted(body.deserialize::<String>().map_err(bad)?),
        Reply::Created => Outcome::Created(ObjectId::new(body.deserialize::<OwnedObjectPath>().map_err(bad)?.as_str())),
        Reply::Unlocked => Outcome::Unlocked(ObjectId::new(body.deserialize::<OwnedObjectPath>().map_err(bad)?.as_str())),
        Reply::Checked => Outcome::Checked { clean: body.deserialize::<bool>().map_err(bad)? },
        Reply::Repaired => Outcome::Repaired { repaired: body.deserialize::<bool>().map_err(bad)? },
    })
}
