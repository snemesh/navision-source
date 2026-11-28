// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The hardware: the processor, the board and its firmware, the memory,
//! and the devices on the PCI bus that tell the chipset and what drives
//! the disks and the network (`lspci -nnk`: names, ids and the kernel
//! driver in use). Serial numbers and the memory modules (only root reads
//! them) are not asked for.

use super::Ctx;
use crate::model::Section;

/// One device of `lspci -nnk`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pci {
    /// `01:00.0`.
    pub slot: String,
    /// `0300`.
    pub class: String,
    /// The first line after the slot: `VGA compatible controller [0300]: NVIDIA … [10de:1b81] (rev a1)`.
    pub what: String,
    pub driver: Option<String>,
    pub modules: Option<String>,
}

/// The devices of `lspci -nnk` output.
pub fn parse_lspci(out: &str) -> Vec<Pci> {
    let mut all: Vec<Pci> = Vec::new();
    for line in out.lines() {
        if !line.starts_with(char::is_whitespace) && !line.is_empty() {
            let (slot, what) = line.split_once(' ').unwrap_or((line, ""));
            let class = what.find(" [").and_then(|i| what.get(i + 2..i + 6)).unwrap_or("").to_string();
            all.push(Pci { slot: slot.to_string(), class, what: what.to_string(), ..Default::default() });
        } else if let Some(d) = all.last_mut() {
            let l = line.trim();
            if let Some(v) = l.strip_prefix("Kernel driver in use:") {
                d.driver = Some(v.trim().to_string());
            } else if let Some(v) = l.strip_prefix("Kernel modules:") {
                d.modules = Some(v.trim().to_string());
            }
        }
    }
    all
}

/// Classes worth a line: graphics, the chipset (host and ISA bridges),
/// storage, network, USB, audio.
fn wanted(class: &str) -> bool {
    matches!(&class[..class.len().min(2)], "03" | "01" | "02" | "0c" | "04") || class == "0600" || class == "0601"
}

pub fn read(cx: &mut Ctx<'_>) -> Section {
    let mut s = Section::new("Оборудование");
    let root = cx.host.root().clone();
    let threads = root.text("proc/cpuinfo").map_or(0, |t| t.lines().filter(|l| l.starts_with("processor")).count());
    cx.facts.threads = threads.max(1);
    let model = nova_monitor::cpu::model(&root).unwrap_or_else(|| "не известен".into());
    let max = nova_monitor::cpu::clock(&root).map(|(_, max)| max).filter(|m| *m > 0.0);
    s.row("Процессор", format!("{model}, {}{}", nova_words::count(threads, ["поток", "потока", "потоков"]), max.map_or(String::new(),
        |g| format!(", до {} ГГц", nova_words::decimal(g as f64, 1)))));
    let microcode = root
        .text("proc/cpuinfo")
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("microcode")?.split(':').nth(1).map(|v| v.trim().to_string())));
    s.row("Микрокод", microcode.unwrap_or_default());
    let dmi = |f: &str| cx.line(&format!("sys/class/dmi/id/{f}")).filter(|v| !v.contains("O.E.M") && !v.eq_ignore_ascii_case("Default string"));
    let join = |a: Option<String>, b: Option<String>| [a, b].into_iter().flatten().collect::<Vec<_>>().join(" ");
    s.row("Компьютер", join(dmi("sys_vendor"), dmi("product_name")));
    s.row("Материнская плата", join(dmi("board_vendor"), dmi("board_name")));
    let bios = join(dmi("bios_vendor"), dmi("bios_version"));
    s.row("BIOS/UEFI", format!("{bios}{}", dmi("bios_date").map_or(String::new(), |d| format!(" от {d}"))));
    if dmi("board_name").is_none() {
        cx.gap("модель платы", "прошивка не сообщает DMI (/sys/class/dmi/id)");
    }
    if let Some(m) = nova_monitor::mem::read(&root) {
        s.row("Память", nova_words::memory(m.total));
    }
    cx.gap("модули памяти (частота, слоты)", "их читает только root (dmidecode); отчёт не просит пароль");
    let Some(out) = cx.run("устройства PCI (чипсет, контроллеры)", "lspci", &["-nnk"]) else { return s };
    let devices = parse_lspci(&out);
    let lines: Vec<String> = devices
        .iter()
        .filter(|d| wanted(&d.class))
        // The chipset's dummy bridges, one a slot, say nothing new.
        .filter(|d| !d.what.contains("Dummy Host Bridge") && !d.what.contains("Data Fabric"))
        .map(|d| {
            let drv = d.driver.as_deref().map_or_else(|| "драйвер не загружен".into(), |v| format!("драйвер {v}"));
            cx.red.line(&format!("{} {} — {drv}", d.slot, d.what))
        })
        .collect();
    s.block("Устройства PCI (lspci -nnk)", lines, 60);
    // The graphics probe reads the cards' names from here.
    cx.facts.cards = devices
        .iter()
        .filter(|d| d.class.starts_with("03"))
        .map(|d| crate::facts::Card { name: d.slot.clone(), model: d.what.clone(), driver: d.driver.clone(), ..Default::default() })
        .collect();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const LSPCI: &str = "00:00.0 Host bridge [0600]: Intel Corporation Xeon E3-1200 v5/E3-1500 v5/6th Gen Core Processor Host Bridge/DRAM Registers [8086:191f] (rev 07)
\tSubsystem: ASUSTeK Computer Inc. Device [1043:8694]
\tKernel driver in use: skl_uncore
00:1f.0 ISA bridge [0601]: Intel Corporation Z170 Chipset LPC/eSPI Controller [8086:a145] (rev 31)
01:00.0 VGA compatible controller [0300]: NVIDIA Corporation GP104 [GeForce GTX 1070] [10de:1b81] (rev a1)
\tSubsystem: ASUSTeK Computer Inc. Device [1043:8599]
\tKernel modules: nvidiafb, nouveau, nvidia_drm, nvidia
";

    #[test]
    fn lspci_tells_class_driver_and_modules() {
        let d = parse_lspci(LSPCI);
        assert_eq!(d.len(), 3);
        assert_eq!((d[0].class.as_str(), d[0].driver.as_deref()), ("0600", Some("skl_uncore")));
        assert_eq!(d[1].class, "0601");
        let gpu = &d[2];
        assert_eq!((gpu.slot.as_str(), gpu.class.as_str(), gpu.driver.as_deref()), ("01:00.0", "0300", None), "no driver bound to the card");
        assert_eq!(gpu.modules.as_deref(), Some("nvidiafb, nouveau, nvidia_drm, nvidia"));
        assert!(wanted("0300") && wanted("0601") && wanted("0108") && !wanted("0880"));
    }
}
