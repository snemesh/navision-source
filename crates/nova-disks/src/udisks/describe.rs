// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The udisks2 calls one step makes, as text: `Iface.Method path {options}
//! (arguments)`, passphrases hidden. The fake's trace writes them, so a
//! check of the window sees the call each control would send.

use super::image::{self, FdCall};
use super::plan::{self, Args, Opt, Options};
use crate::model::Snapshot;
use crate::op::{ImageOp, Op};

pub(crate) fn planned(op: &Op, snap: &Snapshot) -> Vec<String> {
    let fd = |c: FdCall| line(c.iface, c.method, &c.path, &c.opts, "");
    let block = |id| crate::image::place::block_of(snap, id).map(|(b, _)| b);
    match op {
        Op::Image(ImageOp::Create { source, .. }) => block(source).map(|b| vec![fd(image::backup(&b))]).unwrap_or_default(),
        Op::Image(ImageOp::Restore { target, .. }) => block(target).map(|b| vec![fd(image::restore(&b)), fd(image::rescan(&b))]).unwrap_or_default(),
        Op::Image(ImageOp::Attach { read_only, .. }) => vec![fd(image::loop_setup(*read_only))],
        _ => match plan::plan(op, snap) {
            Ok(calls) => calls.iter().map(|c| call(c.iface, c.method, &c.path, &c.args)).collect(),
            Err(e) => vec![format!("no call: {e}")],
        },
    }
}

fn call(iface: &str, method: &str, path: &str, args: &Args) -> String {
    let mut opts = Options::new();
    let lead = match args {
        Args::Opts(o) => {
            opts.extend(o.clone());
            String::new()
        }
        Args::Str(s, o) => {
            opts.extend(o.clone());
            if method == "Unlock" { "***".into() } else { s.clone() }
        }
        Args::Str2(_, _, o) => {
            opts.extend(o.clone());
            "*** ***".into()
        }
        Args::Size(n, o) => {
            opts.extend(o.clone());
            n.to_string()
        }
        Args::Create { offset, size, kind, opts: o, .. } => {
            opts.extend(o.clone());
            format!("{offset} {size} {kind}")
        }
        Args::CreateFormat { offset, size, kind, opts: o, fs, format, .. } => {
            opts.extend(o.clone());
            opts.extend(format.iter().map(|(k, v)| (*k, v.clone())));
            format!("{offset} {size} {kind} {fs}")
        }
    };
    line(iface, method, path, &opts, &lead)
}

fn line(iface: &str, method: &str, path: &str, opts: &Options, args: &str) -> String {
    let short = iface.trim_start_matches("org.freedesktop.UDisks2.");
    let opts: Vec<String> = opts
        .iter()
        .filter(|(k, _)| **k != "auth.no_user_interaction")
        .map(|(k, v)| match v {
            Opt::Bool(b) => format!("{k}={b}"),
            Opt::Str(_) if k.contains("passphrase") => format!("{k}=***"),
            Opt::Str(s) => format!("{k}={s}"),
        })
        .collect();
    let mut out = format!("{short}.{method} {path} {{{}}}", opts.join(","));
    if !args.is_empty() {
        out.push_str(&format!(" ({args})"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::server;
    use crate::model::ObjectId;
    use crate::op::{FormatSpec, Secret};

    #[test]
    fn calls_read_as_lines_without_secrets() {
        let s = server();
        let sda1 = ObjectId::new("/org/freedesktop/UDisks2/block_devices/sda1");
        let mut spec = FormatSpec::new("ext4", "Vault");
        spec.encrypt = Some(Secret::new("hunter2"));
        let l = planned(&Op::Format { volume: sda1.clone(), spec }, &s);
        assert_eq!(l, ["Block.Format /org/freedesktop/UDisks2/block_devices/sda1 {encrypt.passphrase=***,encrypt.type=luks2,label=Vault,take-ownership=true,update-partition-type=true} (ext4)"]);
        let l = planned(&Op::Unlock { volume: sda1, passphrase: Secret::new("hunter2") }, &s);
        assert!(!l[0].contains("hunter2"));
        let attach = planned(&Op::Image(ImageOp::Attach { file: "/a.iso".into(), read_only: true }), &s);
        assert_eq!(attach, ["Manager.LoopSetup /org/freedesktop/UDisks2/Manager {read-only=true}"]);
    }
}
