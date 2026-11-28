// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Drives: what they are and the space left on what is mounted from them
//! (`nova-monitor`'s reading of `/sys/block` and `statvfs`), and how each
//! is by its own SMART or NVMe health log as udisks2 last read it
//! (`nova-disks`, the same as «Диски» shows). No self-test is started.

use super::Ctx;
use crate::facts::{DriveHealth, Space};
use crate::model::Section;
use nova_monitor::disks::DriveKind;
use nova_words::size;

fn kind(k: DriveKind) -> &'static str {
    match k {
        DriveKind::Nvme => "NVMe",
        DriveKind::Ssd => "SSD",
        DriveKind::Hdd => "жёсткий диск",
        DriveKind::Usb => "съёмный",
    }
}

/// A drive's health in words, and what the rules read of it.
pub fn health(d: &nova_disks::Drive) -> (String, Option<DriveHealth>) {
    use nova_disks::Smart;
    let said = match d.smart {
        Smart::Absent => return ("здоровье не передаётся (USB-мост, кардридер)".into(), None),
        Smart::Unsupported => return ("SMART не поддерживается".into(), None),
        Smart::Disabled => return ("SMART выключен".into(), None),
        Smart::NotRead => return ("SMART ещё не прочитан udisks2".into(), None),
        Smart::Read => d.health.clone().unwrap_or_default(),
    };
    let mut words = vec![if said.failing { "НЕИСПРАВЕН по собственной оценке".to_string() } else { "по своей оценке исправен".to_string() }];
    if !said.warnings.is_empty() {
        words.push(format!("предупреждения: {}", said.warnings.join(", ")));
    }
    if let Some(b) = said.bad_sectors {
        words.push(format!("плохих секторов {b}"));
    }
    if let Some(t) = said.temperature_c {
        words.push(format!("{} °C", nova_words::decimal(t, 0)));
    }
    if let Some(h) = said.power_on_hours {
        words.push(format!("{h} ч работы"));
    }
    if !said.self_test.status.is_empty() {
        words.push(format!("последний самотест: {}", said.self_test.status));
    }
    let facts = DriveHealth { name: d.name(), failing: said.failing, warnings: said.warnings.clone(), bad_sectors: said.bad_sectors };
    (words.join(", "), Some(facts))
}

pub fn read(cx: &mut Ctx<'_>) -> Section {
    let mut s = Section::new("Накопители");
    let mut sampler = nova_monitor::Sampler::new(cx.host.root().clone());
    let drives = sampler.sample().drives;
    for d in &drives {
        let mounts: Vec<String> = d
            .mounts
            .iter()
            .filter(|m| !m.read_only)
            .map(|m| format!("{} ({}) свободно {} из {}", cx.red.line(&m.path), m.fs, size(m.free), size(m.total)))
            .collect();
        s.row(format!("{} — {}", d.name, kind(d.kind)), cx.red.line(&format!("{}, {}{}", d.model, size(d.size),
            if mounts.is_empty() { String::new() } else { format!("; {}", mounts.join("; ")) })));
        for m in d.mounts.iter().filter(|m| !m.read_only) {
            cx.facts.spaces.push(Space { mount: cx.red.line(&m.path), total: m.total, free: m.free });
        }
    }
    if drives.is_empty() {
        cx.gap("накопители", "в /sys/block нет ни одного диска");
    }
    match cx.host.drives() {
        Ok(list) => {
            let mut all = Vec::new();
            for d in list.iter().filter(|d| d.size > 0) {
                let (words, facts) = health(d);
                s.row(format!("Здоровье: {}", cx.red.line(&d.name())), words);
                all.extend(facts);
            }
            cx.facts.drives = Some(all);
        }
        Err(why) => cx.gap("здоровье дисков (SMART)", why),
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::{Drive, Health, Smart};

    #[test]
    fn health_says_failing_warnings_and_why_it_is_unknown() {
        let mut d = Drive { model: "Samsung SSD 970".into(), smart: Smart::Read, ..Default::default() };
        d.health = Some(Health { failing: true, warnings: vec!["spare".into()], temperature_c: Some(41.0), power_on_hours: Some(12000), ..Default::default() });
        let (words, facts) = health(&d);
        assert!(words.starts_with("НЕИСПРАВЕН") && words.contains("spare") && words.contains("12000 ч"), "{words}");
        assert!(facts.is_some_and(|f| f.failing));
        let usb = Drive { smart: Smart::Absent, ..Default::default() };
        assert_eq!(health(&usb).1, None, "unknown health is no «in order»");
    }
}
