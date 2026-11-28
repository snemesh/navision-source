// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! For check scripts (`NOVA_DISKS_FAKE_TRACE=<file>`): each step the fake
//! runs is appended to the file with the udisks2 calls it stands for and
//! how it ended; `<file>.state` holds the fake's disks after it. Nothing is
//! written without the variable. Written on the operation's thread.

use crate::model::{Content, Snapshot, Volume};
use crate::op::{Op, OpError, Outcome};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const ENV: &str = "NOVA_DISKS_FAKE_TRACE";

fn path() -> Option<&'static PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os(ENV).filter(|p| !p.is_empty()).map(PathBuf::from)).as_ref()
}

/// Whether steps are traced.
pub(crate) fn on() -> bool {
    path().is_some()
}

/// The step's lines: the operation, its calls, how it ended.
pub(crate) fn step(op: &Op, before: &Snapshot, result: &Result<Outcome, OpError>) -> String {
    let mut out = format!("op {op:?}\n");
    for call in crate::udisks::planned(op, before) {
        out.push_str(&format!("call {call}\n"));
    }
    match result {
        Ok(o) => out.push_str(&format!("ok {o:?}\n")),
        Err(e) => out.push_str(&format!("err {e}\n")),
    }
    out
}

fn content(v: &Volume) -> String {
    match &v.content {
        Content::Empty => "empty".into(),
        Content::Filesystem { kind, .. } => kind.clone(),
        Content::Swap { .. } => "swap".into(),
        Content::Encrypted(c) => format!("luks:{}", if c.cleartext.is_some() { "open" } else { "locked" }),
        Content::LvmMember => "lvm".into(),
        Content::RaidMember(k) => k.clone(),
        Content::Other(_, k) => k.clone(),
    }
}

/// The disks, one line per drive, volume and job.
pub(crate) fn state(s: &Snapshot) -> String {
    let mut out = String::new();
    let vol = |out: &mut String, v: &Volume| {
        let part = v.partition.as_ref().map_or(String::new(), |p| format!(" part={}:{}", p.number, p.name));
        out.push_str(&format!("vol {} {} label={} mounts={} size={}{part}\n", v.device, content(v), v.label, v.mount_points.join(","), v.size));
    };
    for d in &s.drives {
        let smart = d.health.as_ref().map_or("none".to_string(), |h| h.self_test.status.clone());
        out.push_str(&format!("drive {} table={} smart={:?} selftest={smart}\n", d.device, d.table.as_ref().map_or("none", |t| t.as_str()), d.smart));
        for v in &d.volumes {
            vol(&mut out, v);
        }
    }
    for v in &s.others {
        vol(&mut out, v);
    }
    for j in &s.jobs {
        out.push_str(&format!("job {} {:.2}\n", j.operation, j.progress.unwrap_or(0.0)));
    }
    out
}

/// Appends `lines` and rewrites the state, when tracing.
pub(crate) fn write(lines: &str, after: &Snapshot) {
    let Some(path) = path() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(lines.as_bytes());
    }
    let mut state = path.clone().into_os_string();
    state.push(".state");
    let _ = std::fs::write(state, self::state(after));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::server;
    use crate::model::ObjectId;

    #[test]
    fn a_step_and_the_disks_read_as_lines() {
        let s = server();
        let op = Op::Unmount { volume: ObjectId::new("/org/freedesktop/UDisks2/block_devices/sda1") };
        let t = step(&op, &s, &Ok(Outcome::Done));
        assert!(t.contains("\ncall Filesystem.Unmount /org/freedesktop/UDisks2/block_devices/sda1 {}\nok Done\n"), "{t}");
        let st = state(&s);
        assert!(st.contains("drive /dev/sda table=gpt smart=NotRead selftest=none\nvol /dev/sda1 ext4 label=ServerData mounts=/srv/storage"), "{st}");
    }
}
