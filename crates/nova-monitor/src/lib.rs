// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the machine is doing, for «Мониторинг»: the processor, its
//! temperature and power, the graphics, memory, drives, network, every
//! process grouped into the programs the user knows, and the journal —
//! all read without root from `/proc`, `/sys` and `journalctl`.
//!
//! [`Sampler::sample`] reads everything once (blocking: call it off the
//! window's thread). Rates (processor share, bytes a second, watts) are
//! between two samples, so the first one shows levels and zero rates.
//! Nothing here runs on its own: the caller samples while someone looks.

pub mod act;
pub mod cpu;
pub mod disks;
pub mod energy;
pub mod fs;
pub mod gpu;
pub mod history;
pub mod hwmon;
pub mod journal;
pub mod mem;
pub mod net;
pub mod procs;
pub mod week;

pub use fs::Root;
pub use history::History;

use std::time::Instant;

/// What does not change while the machine runs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Machine {
    pub host: String,
    /// «Ubuntu 26.04.1 LTS».
    pub os: String,
    pub kernel: String,
    pub cpu_model: String,
    /// Threads the processor runs at once.
    pub threads: usize,
    pub cpu_max_ghz: Option<f32>,
    /// «VMware», «VirtualBox», «QEMU/KVM»: the machine is a virtual one, and
    /// what only the host sees (energy, heat, the graphics' load) is not here.
    pub hypervisor: Option<String>,
}

/// The hypervisor by the firmware's DMI strings (readable by anyone).
fn hypervisor(sys_vendor: &str, product: &str) -> Option<&'static str> {
    let has = |s: &str, w: &str| s.to_ascii_lowercase().contains(w);
    let either = |w: &str| has(sys_vendor, w) || has(product, w);
    Some(if either("vmware") {
        "VMware"
    } else if either("virtualbox") || has(sys_vendor, "innotek") {
        "VirtualBox"
    } else if either("qemu") || either("kvm") {
        "QEMU/KVM"
    } else if has(sys_vendor, "microsoft") && has(product, "virtual") {
        "Hyper-V"
    } else if either("parallels") {
        "Parallels"
    } else if either("xen") {
        "Xen"
    } else {
        return None;
    })
}

/// One reading of everything.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub machine: Machine,
    /// Seconds since boot.
    pub uptime: u64,
    /// Share of the whole processor busy, 0..=1, and of each thread.
    pub cpu: f32,
    pub threads: Vec<f32>,
    /// The whole processor's ticks since boot: what [`week::Week`] spreads
    /// over the hours between two readings, however far apart.
    pub ticks: cpu::Ticks,
    pub load: Option<[f32; 3]>,
    pub ghz: Option<f32>,
    pub sensors: hwmon::Sensors,
    pub power: Option<energy::Power>,
    pub gpu: Option<gpu::Gpu>,
    pub memory: mem::Memory,
    pub drives: Vec<disks::Drive>,
    pub links: Vec<net::Link>,
    pub procs: procs::Table,
}

/// Reads [`Snapshot`]s, keeping what rates are computed from.
#[derive(Debug)]
pub struct Sampler {
    root: Root,
    machine: Option<Machine>,
    stat: Option<cpu::Stat>,
    energy: energy::Energy,
    disks: disks::Disks,
    net: net::Net,
    procs: procs::Procs,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new(Root::default())
    }
}

/// `PRETTY_NAME` of an os-release file.
fn os_name(text: &str) -> Option<String> {
    let v = text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
    Some(v.trim_matches('"').to_string())
}

impl Sampler {
    pub fn new(root: Root) -> Self {
        Self { root, machine: None, stat: None, energy: Default::default(), disks: Default::default(), net: Default::default(), procs: Default::default() }
    }

    fn machine(&mut self, threads: usize) -> Machine {
        let root = &self.root;
        self.machine
            .get_or_insert_with(|| Machine {
                host: root.line("proc/sys/kernel/hostname").unwrap_or_default(),
                os: root.text("etc/os-release").and_then(|t| os_name(&t)).unwrap_or_else(|| "Linux".into()),
                kernel: root.line("proc/sys/kernel/osrelease").unwrap_or_default(),
                cpu_model: cpu::model(root).unwrap_or_else(|| "Процессор".into()),
                threads,
                cpu_max_ghz: cpu::clock(root).map(|(_, max)| max).filter(|m| *m > 0.0),
                hypervisor: hypervisor(
                    &root.line("sys/class/dmi/id/sys_vendor").unwrap_or_default(),
                    &root.line("sys/class/dmi/id/product_name").unwrap_or_default(),
                )
                .map(str::to_string),
            })
            .clone()
    }

    /// Read everything now.
    pub fn sample(&mut self) -> Snapshot {
        let at = Instant::now();
        let stat = cpu::read_stat(&self.root).unwrap_or_default();
        let (cpu, threads) = match &self.stat {
            Some(before) => (stat.all.share_since(before.all), stat.shares_since(before)),
            None => (0.0, vec![0.0; stat.threads.len()]),
        };
        let n = stat.threads.len().max(1);
        let ticks = stat.all;
        self.stat = Some(stat);
        let machine = self.machine(n);
        Snapshot {
            uptime: self.root.text("proc/uptime").and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0) as u64,
            cpu,
            threads,
            ticks,
            load: cpu::load(&self.root),
            ghz: cpu::clock(&self.root).map(|(now, _)| now),
            sensors: hwmon::read(&self.root),
            power: self.energy.sample(&self.root, at),
            gpu: gpu::read(&self.root),
            memory: mem::read(&self.root).unwrap_or_default(),
            drives: self.disks.sample(&self.root, at),
            links: self.net.sample(&self.root, at),
            procs: self.procs.sample(&self.root, at, n),
            machine,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_machine_names_its_hypervisor() {
        assert_eq!(super::hypervisor("VMware, Inc.", "VMware Virtual Platform"), Some("VMware"));
        assert_eq!(super::hypervisor("innotek GmbH", "VirtualBox"), Some("VirtualBox"));
        assert_eq!(super::hypervisor("QEMU", "Standard PC (Q35 + ICH9, 2009)"), Some("QEMU/KVM"));
        assert_eq!(super::hypervisor("Microsoft Corporation", "Virtual Machine"), Some("Hyper-V"));
        assert_eq!(super::hypervisor("Micro-Star International Co., Ltd.", "MS-7E26"), None);
        assert_eq!(super::hypervisor("Microsoft Corporation", "Surface Laptop 5"), None, "a Surface is no virtual machine");
    }

    #[test]
    fn os_release_pretty_name() {
        assert_eq!(os_name("NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 26.04.1 LTS\"\n").as_deref(), Some("Ubuntu 26.04.1 LTS"));
    }

    /// The real machine this test runs on: everything reads, nothing panics.
    #[test]
    fn samples_this_machine_twice() {
        let mut s = Sampler::default();
        let first = s.sample();
        std::thread::sleep(std::time::Duration::from_millis(120));
        let second = s.sample();
        assert!(first.machine.threads >= 1);
        assert!(second.memory.total > 0, "a Linux machine has /proc/meminfo");
        assert!(second.procs.count > 0 && !second.procs.groups.is_empty(), "this test is a process");
        assert!((0.0..=1.0).contains(&second.cpu));
    }
}
