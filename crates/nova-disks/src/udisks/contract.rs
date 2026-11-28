// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The adapter against udisks2's own interfaces: every call a plan makes,
//! every descriptor call and every property the reader takes, checked
//! against the introspection of udisks2 2.10.91 captured on the server
//! (`fixtures/udisks2/`): the object kind carries the interface, the method
//! exists, the body built for the bus has the method's signature, the reply
//! is read as what it is, and the options are ones udisks reads, with their
//! types. Tests only; nothing here talks to a bus.

use super::exec::{self, Wire};
use super::image::{self as img, FdCall};
use super::plan::{self, Args, Call, Opt, Reply};
use crate::fake;
use crate::model::{Content, Crypto, ObjectId, Snapshot, TableKind};
use crate::op::{Erase, FormatSpec, ImageOp, Op, Secret, SelfTestKind};
use std::collections::BTreeMap;
use zbus::zvariant::{DynamicType, Type};

/// A method: its in and out signatures, each argument's type joined.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Method {
    ins: String,
    outs: String,
}

/// One interface: methods and property types.
#[derive(Debug, Default)]
struct Iface {
    methods: BTreeMap<String, Method>,
    props: BTreeMap<String, String>,
}

/// The kinds of udisks2 objects and the interfaces each carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Block,
    Drive,
    Job,
    Manager,
}

const FIXTURES: [(Kind, &str); 7] = [
    (Kind::Manager, include_str!("../../fixtures/udisks2/manager.xml")),
    (Kind::Block, include_str!("../../fixtures/udisks2/disk-sda.xml")),
    (Kind::Block, include_str!("../../fixtures/udisks2/partition-sda1.xml")),
    (Kind::Block, include_str!("../../fixtures/udisks2/loop0.xml")),
    (Kind::Drive, include_str!("../../fixtures/udisks2/drive-ata.xml")),
    (Kind::Drive, include_str!("../../fixtures/udisks2/drive-nvme.xml")),
    // Encrypted and Swapspace live on block devices, Job on jobs.
    (Kind::Block, include_str!("../../fixtures/udisks2/unseen.xml")),
];

fn attr<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let at = line.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(&line[at..at + line[at..].find('"')?])
}

/// The introspection XML udisks2 and GDBus write: one element per line.
fn parse(xml: &str) -> BTreeMap<String, Iface> {
    let mut out: BTreeMap<String, Iface> = BTreeMap::new();
    let (mut iface, mut method): (Option<String>, Option<(String, Method)>) = (None, None);
    let mut in_signal = false;
    for line in xml.lines().map(str::trim) {
        if line.starts_with("<interface ") {
            iface = attr(line, "name").map(str::to_string);
            out.entry(iface.clone().unwrap_or_default()).or_default();
        } else if line.starts_with("<method ") {
            let m = (attr(line, "name").unwrap_or_default().to_string(), Method::default());
            if line.ends_with("/>") {
                out.get_mut(iface.as_deref().unwrap_or_default()).unwrap().methods.insert(m.0, m.1);
            } else {
                method = Some(m);
            }
        } else if line.starts_with("</method>") {
            if let (Some(i), Some((name, m))) = (iface.as_deref(), method.take()) {
                out.get_mut(i).unwrap().methods.insert(name, m);
            }
        } else if line.starts_with("<signal ") {
            in_signal = !line.ends_with("/>");
        } else if line.starts_with("</signal>") {
            in_signal = false;
        } else if line.starts_with("<arg ") && !in_signal {
            if let Some((_, m)) = method.as_mut() {
                let ty = attr(line, "type").unwrap_or_default();
                if attr(line, "direction") == Some("out") { m.outs.push_str(ty) } else { m.ins.push_str(ty) }
            }
        } else if line.starts_with("<property ") {
            if let (Some(i), Some(name), Some(ty)) = (iface.as_deref(), attr(line, "name"), attr(line, "type")) {
                out.get_mut(i).unwrap().props.insert(name.to_string(), ty.to_string());
            }
        }
    }
    out
}

struct Udisks {
    kinds: BTreeMap<Kind, BTreeMap<String, Iface>>,
}

impl Udisks {
    fn load() -> Udisks {
        let mut kinds: BTreeMap<Kind, BTreeMap<String, Iface>> = BTreeMap::new();
        for (kind, xml) in FIXTURES {
            kinds.entry(kind).or_default().extend(parse(xml));
        }
        Udisks { kinds }
    }

    fn kind(path: &str) -> Kind {
        let rest = path.strip_prefix("/org/freedesktop/UDisks2/").unwrap_or_else(|| panic!("{path} is not a udisks2 object"));
        match rest.split('/').next() {
            Some("block_devices") => Kind::Block,
            Some("drives") => Kind::Drive,
            Some("jobs") => Kind::Job,
            Some("Manager") => Kind::Manager,
            _ => panic!("{path}: no such kind of udisks2 object"),
        }
    }

    /// The method `iface.method` on the object at `path`, or why not.
    fn method(&self, path: &str, iface: &str, method: &str) -> Result<&Method, String> {
        let kind = Udisks::kind(path);
        // Jobs come with nothing else; their interface is in the block fixture.
        let ifaces = if kind == Kind::Job { &self.kinds[&Kind::Block] } else { &self.kinds[&kind] };
        if kind == Kind::Job && iface != "org.freedesktop.UDisks2.Job" {
            return Err(format!("a job has no {iface}"));
        }
        let i = ifaces.get(iface).ok_or_else(|| format!("{path} ({kind:?}) carries no {iface}"))?;
        i.methods.get(method).ok_or_else(|| format!("{iface} has no method {method}"))
    }

    fn props(&self) -> impl Iterator<Item = (&str, &str)> {
        self.kinds.values().flat_map(|ifs| ifs.values()).flat_map(|i| i.props.iter().map(|(n, t)| (n.as_str(), t.as_str())))
    }
}

/// A body's signature, without the parentheses of the tuple it is.
struct Signature;

impl Wire for Signature {
    type Out = String;
    fn send<B: serde::Serialize + DynamicType>(self, b: &B) -> String {
        let s = b.signature().to_string();
        s.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(&s).to_string()
    }
}

/// What `exec` reads a reply as (`String`, `OwnedObjectPath`, `bool`).
fn reply(r: Reply) -> String {
    match r {
        Reply::Nothing => String::new(),
        Reply::MountPath => String::SIGNATURE.to_string(),
        Reply::Created | Reply::Unlocked => zbus::zvariant::OwnedObjectPath::SIGNATURE.to_string(),
        Reply::Checked | Reply::Repaired => bool::SIGNATURE.to_string(),
    }
}

/// The options udisks2 2.10 reads, by method, with their types; every
/// method reads `auth.no_user_interaction` too.
const OPTIONS: &[(&str, &[(&str, char)])] = &[
    (
        "Format",
        &[
            ("label", 's'),
            ("take-ownership", 'b'),
            ("encrypt.passphrase", 's'),
            ("encrypt.type", 's'),
            ("erase", 's'),
            ("no-block", 'b'),
            ("update-partition-type", 'b'),
            ("no-discard", 'b'),
            ("tear-down", 'b'),
            ("dry-run-first", 'b'),
        ],
    ),
    ("CreatePartition", &[("partition-type", 's')]),
    ("CreatePartitionAndFormat", &[("partition-type", 's')]),
    ("Delete", &[("tear-down", 'b')]),
    ("Mount", &[("fstype", 's'), ("options", 's')]),
    ("Unmount", &[("force", 'b')]),
    ("Unlock", &[("read-only", 'b')]),
    ("SmartUpdate", &[("nowakeup", 'b')]),
    ("OpenForBenchmark", &[("writable", 'b')]),
    ("LoopSetup", &[("offset", 't'), ("size", 't'), ("read-only", 'b'), ("no-part-scan", 'b')]),
];

/// The values udisks2 takes for options with a fixed set.
const VALUES: &[(&str, &[&str])] =
    &[("erase", &["zero", "ata-secure-erase", "ata-secure-erase-enhanced"]), ("encrypt.type", &["luks1", "luks2"]), ("partition-type", &["primary", "extended", "logical"])];

fn check_options(method: &str, opts: &plan::Options) -> Result<(), String> {
    let known = OPTIONS.iter().find(|(m, _)| *m == method).map_or(&[][..], |(_, o)| o);
    for (key, value) in opts {
        let ty = match value {
            Opt::Bool(_) => 'b',
            Opt::Str(_) => 's',
        };
        let want = if *key == "auth.no_user_interaction" { Some('b') } else { known.iter().find(|(k, _)| k == key).map(|(_, t)| *t) };
        match want {
            None => return Err(format!("{method} reads no option {key}")),
            Some(t) if t != ty => return Err(format!("{method}: {key} is {t}, not {ty}")),
            _ => {}
        }
        if let (Opt::Str(v), Some((_, allowed))) = (value, VALUES.iter().find(|(k, _)| k == key)) {
            if !allowed.contains(&v.as_str()) {
                return Err(format!("{method}: {key}={v} is none of {allowed:?}"));
            }
        }
    }
    if opts.get("auth.no_user_interaction") != Some(&Opt::Bool(false)) {
        return Err(format!("{method}: the polkit agent may not ask"));
    }
    Ok(())
}

fn options_of(args: &Args) -> Vec<(&'static str, &plan::Options)> {
    match args {
        Args::Opts(o) | Args::Str(_, o) | Args::Str2(_, _, o) | Args::Size(_, o) | Args::Create { opts: o, .. } => vec![("", o)],
        Args::CreateFormat { opts, format, .. } => vec![("", opts), ("Format", format)],
    }
}

/// Checks one planned call; the error says what is wrong.
fn check_call(u: &Udisks, c: &Call) -> Result<(), String> {
    let m = u.method(&c.path, c.iface, c.method)?;
    let ins = exec::body(&c.args, Signature);
    if ins != m.ins {
        return Err(format!("{}.{}: sent ({ins}), udisks2 takes ({})", c.iface, c.method, m.ins));
    }
    let outs = reply(c.reply);
    if outs != m.outs {
        return Err(format!("{}.{}: read as ({outs}), udisks2 returns ({})", c.iface, c.method, m.outs));
    }
    for (method, opts) in options_of(&c.args) {
        check_options(if method.is_empty() { c.method } else { method }, opts)?;
    }
    Ok(())
}

/// Checks a descriptor call: `fd` when one is handed over; it returns one
/// (`h`) unless it is `rescan`, or an object (`o`) for a loop.
fn check_fd(u: &Udisks, c: &FdCall, fd: bool, outs: &str) -> Result<(), String> {
    let m = u.method(&c.path, c.iface, c.method)?;
    let null = std::fs::File::open("/dev/null").unwrap();
    let ins = img::body(c, fd.then(|| std::os::fd::AsFd::as_fd(&null)), Signature);
    if ins != m.ins || outs != m.outs {
        return Err(format!("{}.{}: ({ins}) → ({outs}), udisks2 has ({}) → ({})", c.iface, c.method, m.ins, m.outs));
    }
    check_options(c.method, &c.opts)
}

/// Makes the compiler name a new operation here: it needs a case below.
fn covered(op: &Op) {
    match op {
        Op::Mount { .. }
        | Op::Unmount { .. }
        | Op::Format { .. }
        | Op::CreateTable { .. }
        | Op::CreatePartition { .. }
        | Op::DeletePartition { .. }
        | Op::ResizePartition { .. }
        | Op::SetLabel { .. }
        | Op::SetPartitionName { .. }
        | Op::SetPartitionType { .. }
        | Op::Check { .. }
        | Op::Repair { .. }
        | Op::Unlock { .. }
        | Op::Lock { .. }
        | Op::ChangePassphrase { .. }
        | Op::PowerOff { .. }
        | Op::Eject { .. }
        | Op::SelfTest { .. }
        | Op::SmartUpdate { .. }
        | Op::CancelJob { .. } => {}
        Op::Image(ImageOp::Create { .. } | ImageOp::Restore { .. } | ImageOp::Attach { .. } | ImageOp::Detach { .. }) => {}
    }
}

fn id(s: &str) -> ObjectId {
    ObjectId::new(format!("/org/freedesktop/UDisks2/block_devices/{s}"))
}

/// The server with an empty GPT on the WD, an MBR on the Mac SSD and the
/// apfs volume as LUKS: room for every call.
fn disks() -> Snapshot {
    let mut s = fake::server();
    s.drives[3].table = Some(TableKind::Gpt);
    s.drives[2].table = Some(TableKind::Dos);
    s.drives[2].volumes[1].content = Content::Encrypted(Crypto { kind: "crypto_LUKS".into(), cleartext: None });
    s
}

/// One operation of every kind (and the forms of each that plan
/// differently), as the window and the steps send them.
fn every_op(s: &Snapshot) -> Vec<Op> {
    let (nvme, sea, mac, wd) = (s.drives[0].id.clone(), s.drives[1].id.clone(), s.drives[2].id.clone(), s.drives[3].id.clone());
    let mut full = FormatSpec::new("ext4", "Data");
    full.erase = Erase::Zeros;
    full.encrypt = Some(Secret::new("pw"));
    let size = s.volume(&id("sda1")).unwrap().size;
    let mut ops = vec![
        Op::Mount { volume: id("sda1") },
        Op::Unmount { volume: id("sda1") },
        Op::Format { volume: id("sda1"), spec: full.clone() },
        Op::Format { volume: id("sdb1"), spec: FormatSpec::new("vfat", "STICK") },
        Op::Format { volume: id("sdb1"), spec: FormatSpec::new("empty", "") },
        // «Без разметки»: the whole drive, as the window names it.
        Op::Format { volume: wd.clone(), spec: FormatSpec::new("exfat", "Disk") },
        Op::CreateTable { drive: wd.clone(), kind: TableKind::Gpt, erase: Erase::Zeros },
        Op::CreateTable { drive: wd.clone(), kind: TableKind::Dos, erase: Erase::None },
        Op::CreatePartition { drive: wd.clone(), offset: 1 << 20, size: 1 << 30, kind: String::new(), name: "G".into(), format: Some(full) },
        Op::CreatePartition { drive: wd.clone(), offset: 1 << 20, size: 1 << 30, kind: String::new(), name: String::new(), format: None },
        Op::CreatePartition { drive: mac.clone(), offset: 1 << 20, size: 1 << 30, kind: String::new(), name: String::new(), format: Some(FormatSpec::new("exfat", "X")) },
        Op::DeletePartition { volume: id("sdb2") },
        Op::ResizePartition { volume: id("sda1"), size: size + (1 << 20) },
        Op::ResizePartition { volume: id("sda1"), size: size / 2 / (1 << 20) * (1 << 20) },
        Op::SetLabel { volume: id("sda1"), label: "L".into() },
        Op::SetPartitionName { volume: id("sda1"), name: "N".into() },
        Op::SetPartitionType { volume: id("sda1"), kind: crate::parttype::LINUX_FS.into() },
        Op::Check { volume: id("sda1") },
        Op::Repair { volume: id("sda1") },
        Op::Unlock { volume: id("sdb2"), passphrase: Secret::new("pw") },
        Op::Lock { volume: id("sdb2") },
        Op::ChangePassphrase { volume: id("sdb2"), old: Secret::new("a"), new: Secret::new("b") },
        Op::PowerOff { drive: sea.clone() },
        Op::Eject { drive: sea.clone() },
        Op::CancelJob { job: ObjectId::new("/org/freedesktop/UDisks2/jobs/7") },
        Op::Image(ImageOp::Detach { device: id("loop12") }),
    ];
    for drive in [&nvme, &sea] {
        for test in [SelfTestKind::Short, SelfTestKind::Extended, SelfTestKind::Abort] {
            ops.push(Op::SelfTest { drive: drive.clone(), test });
        }
        ops.push(Op::SmartUpdate { drive: drive.clone(), wake: true });
        ops.push(Op::SmartUpdate { drive: drive.clone(), wake: false });
    }
    ops
}

#[test]
fn fixtures_hold_the_interfaces_the_adapter_uses() {
    let u = Udisks::load();
    let block = &u.kinds[&Kind::Block];
    for i in ["Block", "Partition", "PartitionTable", "Filesystem", "Encrypted", "Loop", "Swapspace", "Job"] {
        assert!(block.contains_key(&format!("org.freedesktop.UDisks2.{i}")), "{i}");
    }
    let drive = &u.kinds[&Kind::Drive];
    for i in ["Drive", "Drive.Ata", "NVMe.Controller"] {
        assert!(drive.contains_key(&format!("org.freedesktop.UDisks2.{i}")), "{i}");
    }
    let format = u.method("/org/freedesktop/UDisks2/block_devices/sda", "org.freedesktop.UDisks2.Block", "Format").unwrap();
    assert_eq!((format.ins.as_str(), format.outs.as_str()), ("sa{sv}", ""));
    let create = u.method("/org/freedesktop/UDisks2/block_devices/sda", "org.freedesktop.UDisks2.PartitionTable", "CreatePartitionAndFormat").unwrap();
    assert_eq!((create.ins.as_str(), create.outs.as_str()), ("ttssa{sv}sa{sv}", "o"));
    assert!(u.method("/org/freedesktop/UDisks2/drives/X", "org.freedesktop.UDisks2.Block", "Format").is_err(), "a drive object has no Block");
}

#[test]
fn every_planned_call_is_one_udisks2_has() {
    let u = Udisks::load();
    let s = disks();
    let mut seen = std::collections::BTreeSet::new();
    for op in every_op(&s) {
        covered(&op);
        for step in crate::op::steps(&op, &s).unwrap_or_else(|_| vec![op.clone()]) {
            let calls = plan::plan(&step, &s).unwrap_or_else(|e| panic!("{step:?}: {e}"));
            assert!(!calls.is_empty(), "{step:?} makes no call");
            for c in calls {
                if let Err(why) = check_call(&u, &c) {
                    panic!("{step:?}: {why}");
                }
                seen.insert(format!("{}.{}", c.iface, c.method));
            }
        }
    }
    // Every call the adapter can make was made above.
    for m in [
        "Filesystem.Mount",
        "Filesystem.Unmount",
        "Filesystem.SetLabel",
        "Filesystem.Check",
        "Filesystem.Repair",
        "Filesystem.Resize",
        "Block.Format",
        "PartitionTable.CreatePartition",
        "PartitionTable.CreatePartitionAndFormat",
        "Partition.Delete",
        "Partition.Resize",
        "Partition.SetName",
        "Partition.SetType",
        "Encrypted.Unlock",
        "Encrypted.Lock",
        "Encrypted.ChangePassphrase",
        "Drive.PowerOff",
        "Drive.Eject",
        "Drive.Ata.SmartSelftestStart",
        "Drive.Ata.SmartSelftestAbort",
        "NVMe.Controller.SmartSelftestStart",
        "NVMe.Controller.SmartSelftestAbort",
        "Drive.Ata.SmartUpdate",
        "NVMe.Controller.SmartUpdate",
        "Job.Cancel",
        "Loop.Delete",
    ] {
        assert!(seen.contains(&format!("org.freedesktop.UDisks2.{m}")), "{m} was not planned");
    }
}

#[test]
fn descriptors_and_loops() {
    let u = Udisks::load();
    let s = fake::server();
    let sda = s.drives[1].block.clone();
    for (c, fd, outs) in [
        (img::backup(&sda), false, "h"),
        (img::restore(&sda), false, "h"),
        (img::rescan(&sda), false, ""),
        (img::loop_setup(true), true, "o"),
        (img::loop_setup(false), true, "o"),
        (super::bench::call(&s.drives[1], true), false, "h"),
        (super::bench::call(&s.drives[1], false), false, "h"),
    ] {
        if let Err(why) = check_fd(&u, &c, fd, outs) {
            panic!("{why}");
        }
    }
    // What `open_fd` and `loop_setup` read the replies as.
    assert_eq!(zbus::zvariant::OwnedFd::SIGNATURE.to_string(), "h");
}

#[test]
fn manager_capabilities_are_read_as_udisks2_returns_them() {
    let u = Udisks::load();
    let m = "/org/freedesktop/UDisks2/Manager";
    let iface = super::MANAGER_IFACE;
    let can_format = u.method(m, iface, "CanFormat").unwrap();
    assert_eq!((can_format.ins.as_str(), can_format.outs.as_str()), ("s", super::CanFormat::SIGNATURE.to_string().as_str()));
    let can_resize = u.method(m, iface, "CanResize").unwrap();
    assert_eq!((can_resize.ins.as_str(), can_resize.outs.as_str()), ("s", super::CanResize::SIGNATURE.to_string().as_str()));
}

/// What a typed read of `Props` accepts.
fn accepts(getter: &str, ty: &str) -> bool {
    let int = ["y", "n", "q", "i", "u", "x", "t"];
    match getter {
        "str" => ty == "s" || ty == "o",
        "path" => ty == "o",
        "bytes" => ty == "ay",
        "byte_list" => ty == "aay",
        "list" => ty == "as" || ty == "ao",
        "bool" => ty == "b",
        "int" | "u64" => int.contains(&ty),
        "f64" => ty == "d" || int.contains(&ty),
        "entries" => ty.starts_with('a'),
        _ => false,
    }
}

#[test]
fn every_property_read_is_one_udisks2_has_of_that_type() {
    let u = Udisks::load();
    let props: Vec<(&str, &str)> = u.props().collect();
    let sources = [include_str!("read.rs"), include_str!("mod.rs")];
    let mut read = 0;
    for src in sources {
        let code = src.split("#[cfg(test)]").next().unwrap();
        for getter in ["str", "path", "bytes", "byte_list", "list", "bool", "int", "u64", "f64", "entries"] {
            let pat = format!(".{getter}(\"");
            for (at, _) in code.match_indices(&pat) {
                let rest = &code[at + pat.len()..];
                let name = &rest[..rest.find('"').unwrap()];
                read += 1;
                let types: Vec<&str> = props.iter().filter(|(n, _)| *n == name).map(|(_, t)| *t).collect();
                assert!(!types.is_empty(), "{name}: udisks2 has no such property");
                assert!(types.iter().any(|t| accepts(getter, t)), "{name} is {types:?}, read with .{getter}()");
            }
        }
    }
    assert!(read > 40, "the reader reads properties: {read}");
}
