// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Temperatures, fans and the case-open switch from `/sys/class/hwmon`.
//! A chip is known by its `name` file and its device, never by its
//! `hwmonN` number: those change between boots.

use crate::fs::Root;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensorKind {
    /// The processor package (`Tctl`, `Package id 0`): the one to show first.
    Cpu,
    /// One of the processor's dies (`Tccd1`).
    CpuDie,
    Gpu,
    /// A drive (NVMe's composite, drivetemp); `device` names it (`nvme0`, `sda`).
    Drive,
    /// A memory module (`spd5118`, `jc42`).
    Memory,
    /// The board (Super I/O's `SYSTIN`).
    Board,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sensor {
    pub kind: SensorKind,
    /// What to call it, in Russian («Процессор», «Кристалл 1»).
    pub name: String,
    /// The kernel's device the chip belongs to (`nvme0`), for a drive.
    pub device: String,
    pub celsius: f32,
    /// Warm from here; hot from `crit`.
    pub warn: f32,
    pub crit: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fan {
    pub name: String,
    pub rpm: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sensors {
    pub temps: Vec<Sensor>,
    /// Fans that turn (a header with nothing plugged in reads 0 and is left out).
    pub fans: Vec<Fan>,
    /// The board says the case was opened (`intrusion0_alarm`).
    pub intrusion: bool,
}

impl Sensors {
    /// The processor's package temperature.
    pub fn cpu(&self) -> Option<&Sensor> {
        self.temps.iter().find(|s| s.kind == SensorKind::Cpu)
    }

    pub fn gpu(&self) -> Option<&Sensor> {
        self.temps.iter().find(|s| s.kind == SensorKind::Gpu)
    }

    /// The temperature of drive `device` (`nvme0`, `sda`).
    pub fn drive(&self, device: &str) -> Option<&Sensor> {
        self.temps.iter().find(|s| s.kind == SensorKind::Drive && s.device == device)
    }
}

/// Warm and hot, °C, where the chip says nothing of its own.
fn limits(kind: SensorKind) -> (f32, f32) {
    match kind {
        SensorKind::Cpu | SensorKind::CpuDie => (85.0, 95.0),
        SensorKind::Gpu => (90.0, 100.0),
        SensorKind::Drive => (65.0, 80.0),
        SensorKind::Memory => (75.0, 85.0),
        SensorKind::Board => (60.0, 75.0),
    }
}

/// What the input called `label` on chip `chip` is, and its name; `None`
/// for inputs that say nothing useful (a Super I/O's unconnected `AUXTIN`s).
fn classify(chip: &str, label: &str, nth: usize) -> Option<(SensorKind, String)> {
    let kind_name = match (chip, label) {
        ("k10temp" | "zenpower", "Tctl" | "Tdie") => (SensorKind::Cpu, "Процессор".to_string()),
        ("k10temp" | "zenpower", l) if l.starts_with("Tccd") => (SensorKind::CpuDie, format!("Кристалл {}", &l[4..])),
        ("coretemp", l) if l.starts_with("Package id") => (SensorKind::Cpu, "Процессор".to_string()),
        ("amdgpu" | "radeon" | "nouveau", "edge" | "") => (SensorKind::Gpu, "Графика".to_string()),
        ("amdgpu", "junction") => (SensorKind::Gpu, "Графика, горячая точка".to_string()),
        ("nvme", "Composite" | "") | ("drivetemp", _) => (SensorKind::Drive, "Диск".to_string()),
        ("spd5118" | "jc42", _) => (SensorKind::Memory, format!("Память {nth}")),
        (c, "SYSTIN") if c.starts_with("nct") || c.starts_with("it8") => (SensorKind::Board, "Плата".to_string()),
        _ => return None,
    };
    Some(kind_name)
}

/// The kernel device a chip belongs to: the name its `device` link points at.
fn device_of(dir: &Path) -> String {
    std::fs::read_link(dir.join("device")).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default()
}

pub fn read(root: &Root) -> Sensors {
    let mut out = Sensors::default();
    let mut memory = 0;
    let base = root.path("sys/class/hwmon");
    for entry in Root::names_at(&base) {
        let dir = base.join(&entry);
        let Some(chip) = std::fs::read_to_string(dir.join("name")).ok().map(|s| s.trim().to_string()) else { continue };
        let files = Root::names_at(&dir);
        let mut chip_memory = false;
        for input in files.iter().filter(|f| f.starts_with("temp") && f.ends_with("_input")) {
            let stem = input.trim_end_matches("_input");
            let Some(milli) = Root::number_at::<i64>(&dir.join(input)) else { continue };
            let label = std::fs::read_to_string(dir.join(format!("{stem}_label"))).map(|s| s.trim().to_string()).unwrap_or_default();
            let Some((kind, name)) = classify(&chip, &label, memory + 1) else { continue };
            if kind == SensorKind::Memory {
                chip_memory = true;
            }
            let (warn, crit) = limits(kind);
            let read_limit = |f: &str| Root::number_at::<i64>(&dir.join(format!("{stem}_{f}"))).map(|m| m as f32 / 1000.0).filter(|c| *c > 20.0 && *c < 150.0);
            let crit = read_limit("crit").unwrap_or(crit);
            let warn = read_limit("max").filter(|w| *w < crit).unwrap_or(warn.min(crit - 5.0));
            out.temps.push(Sensor { kind, name, device: device_of(&dir), celsius: milli as f32 / 1000.0, warn, crit });
        }
        if chip_memory {
            memory += 1;
        }
        for input in files.iter().filter(|f| f.starts_with("fan") && f.ends_with("_input")) {
            let Some(rpm) = Root::number_at::<u32>(&dir.join(input)).filter(|r| *r > 0) else { continue };
            let n = input.trim_start_matches("fan").trim_end_matches("_input");
            let label = std::fs::read_to_string(dir.join(format!("fan{n}_label"))).map(|s| s.trim().to_string()).ok().filter(|l| !l.is_empty());
            let name = match (chip.as_str(), label) {
                ("amdgpu", _) => "Графика".to_string(),
                (_, Some(label)) => label,
                _ => format!("Вентилятор {n}"),
            };
            out.fans.push(Fan { name, rpm });
        }
        if Root::number_at::<u8>(&dir.join("intrusion0_alarm")) == Some(1) {
            out.intrusion = true;
        }
    }
    // The package first, then dies, the graphics, drives, memory, the board.
    out.temps.sort_by_key(|s| s.kind as u8);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::fake::Fake;

    fn machine() -> Fake {
        let f = Fake::new("hwmon");
        f.file("sys/class/hwmon/hwmon3/name", "k10temp\n")
            .file("sys/class/hwmon/hwmon3/temp1_input", "43000\n")
            .file("sys/class/hwmon/hwmon3/temp1_label", "Tctl\n")
            .file("sys/class/hwmon/hwmon3/temp3_input", "28625\n")
            .file("sys/class/hwmon/hwmon3/temp3_label", "Tccd1\n")
            .file("sys/class/hwmon/hwmon10/name", "nct6799\n")
            .file("sys/class/hwmon/hwmon10/temp1_input", "27000\n")
            .file("sys/class/hwmon/hwmon10/temp1_label", "SYSTIN\n")
            .file("sys/class/hwmon/hwmon10/temp4_input", "3000\n")
            .file("sys/class/hwmon/hwmon10/temp4_label", "AUXTIN1\n")
            .file("sys/class/hwmon/hwmon10/fan1_input", "0\n")
            .file("sys/class/hwmon/hwmon10/fan2_input", "1065\n")
            .file("sys/class/hwmon/hwmon10/fan7_input", "3068\n")
            .file("sys/class/hwmon/hwmon10/intrusion0_alarm", "1\n")
            .file("sys/class/hwmon/hwmon1/name", "nvme\n")
            .file("sys/class/hwmon/hwmon1/temp1_input", "27850\n")
            .file("sys/class/hwmon/hwmon1/temp1_label", "Composite\n")
            .file("sys/class/hwmon/hwmon1/temp1_crit", "84850\n")
            .file("sys/class/hwmon/hwmon1/temp1_max", "81850\n")
            .file("sys/class/hwmon/hwmon1/temp2_input", "25850\n")
            .file("sys/class/hwmon/hwmon1/temp2_label", "Sensor 1\n")
            .file("devices/nvme0/x", "")
            .link("sys/class/hwmon/hwmon1/device", "../../../devices/nvme0")
            .file("sys/class/hwmon/hwmon8/name", "amdgpu\n")
            .file("sys/class/hwmon/hwmon8/temp1_input", "37000\n")
            .file("sys/class/hwmon/hwmon8/temp1_label", "edge\n")
            .file("sys/class/hwmon/hwmon5/name", "spd5118\n")
            .file("sys/class/hwmon/hwmon5/temp1_input", "33250\n")
            .file("sys/class/hwmon/hwmon6/name", "spd5118\n")
            .file("sys/class/hwmon/hwmon6/temp1_input", "32750\n");
        f
    }

    #[test]
    fn chips_are_known_by_name_and_shown_in_order() {
        let f = machine();
        let s = read(&f.root());
        let names: Vec<&str> = s.temps.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Процессор", "Кристалл 1", "Графика", "Диск", "Память 1", "Память 2", "Плата"], "unconnected AUXTIN and NVMe's extra sensors are left out");
        assert_eq!(s.cpu().map(|c| c.celsius), Some(43.0));
        let nvme = s.drive("nvme0").expect("the drive by its device");
        assert_eq!((nvme.warn, nvme.crit), (81.85, 84.85), "the drive's own limits win");
        assert!(s.intrusion);
    }

    #[test]
    fn only_turning_fans_count() {
        let f = machine();
        let fans = read(&f.root()).fans;
        assert_eq!(fans, [Fan { name: "Вентилятор 2".into(), rpm: 1065 }, Fan { name: "Вентилятор 7".into(), rpm: 3068 }]);
    }
}
