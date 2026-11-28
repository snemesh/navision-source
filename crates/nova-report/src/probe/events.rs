// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Events of this boot from the system journal (`journalctl`, which the
//! user reads through the `adm` group): the kernel's warnings sorted into
//! graphics, disks and filesystems, memory running out, hardware and
//! firmware, heat, and the NVIDIA module refused; the errors of programs
//! counted by who said them; services that failed; programs that crashed
//! in the last week. Lines are redacted and limited; their time is the
//! machine's clock, as in the logs of NovaOS.

use super::{time, Ctx};
use crate::model::Section;
use serde_json::Value;

/// Kernel lines read at most: a boot of a busy machine has a few hundred
/// warnings; a broken driver repeating itself is cut here (newest kept).
const KERNEL_LINES: &str = "-n5000";
/// Lines of each kind shown in the report: the latest ones.
const SHOWN: usize = 25;
/// Errors of programs read at most, for their counts.
const ERROR_LINES: &str = "-n3000";

/// What a kernel line is about, by its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Gpu,
    Disk,
    Oom,
    Hardware,
    Thermal,
    NvidiaLoad,
}

/// The kind of a kernel `message`, if it is one the report sorts.
pub fn about(message: &str) -> Option<About> {
    let has = |words: &[&str]| words.iter().any(|w| message.contains(w));
    let lower = message.to_ascii_lowercase();
    let low = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    Some(if has(&["module verification failed", "Lockdown: modprobe", "Key was rejected", "NVRM: API mismatch", "disagrees about version of symbol",
        "nvidia: Unknown symbol"]) {
        About::NvidiaLoad
    } else if has(&["Out of memory", "oom-kill", "oom_reaper", "Memory cgroup out of memory"]) {
        About::Oom
    } else if has(&["NVRM", "nvidia", "nouveau", "amdgpu", "radeon", "i915", "[drm", "drm:", "simpledrm", "GPU", "gpu"]) || low(&["flip_done", "ring gfx",
        "gpu hang"]) {
        About::Gpu
    } else if has(&["I/O error", "EXT4-fs", "BTRFS", "XFS (", "F2FS", "Buffer I/O", "blk_update_request", "critical medium error", "SCSI error", "nvme",
        "FAT-fs"]) || ata_port(message) {
        About::Disk
    } else if has(&["mce:", "Machine check", "Hardware Error", "AER:", "PCIe Bus Error", "[Firmware Bug]", "[Firmware Warn]", "EDAC", "ACPI Error",
        "ACPI BIOS Error"]) {
        About::Hardware
    } else if low(&["temperature above threshold", "thermal", "throttl"]) {
        About::Thermal
    } else {
        return None;
    })
}

/// The line names a SATA port (`ata3:`, `ata3.00:`), not «data».
fn ata_port(message: &str) -> bool {
    message.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w.strip_prefix("ata").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
}

/// A line of `journalctl -o json`: its moment (µs), priority, who said it, what.
pub struct Line {
    pub us: u64,
    pub priority: u8,
    pub source: String,
    pub message: String,
}

/// MESSAGE is a string, or an array of bytes when it is not UTF-8.
fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(b) => Some(String::from_utf8_lossy(&b.iter().filter_map(|x| x.as_u64().map(|x| x as u8)).collect::<Vec<_>>()).into_owned()),
        _ => None,
    }
}

pub fn parse(out: &str) -> Vec<Line> {
    out.lines()
        .filter_map(|l| {
            let v: Value = serde_json::from_str(l).ok()?;
            let num = |k: &str| v.get(k).and_then(Value::as_str).and_then(|s| s.parse::<u64>().ok());
            Some(Line {
                us: num("__REALTIME_TIMESTAMP")?,
                priority: num("PRIORITY").unwrap_or(6).min(7) as u8,
                source: v.get("SYSLOG_IDENTIFIER").or_else(|| v.get("_COMM")).and_then(text).unwrap_or_else(|| "?".into()),
                message: v.get("MESSAGE").and_then(text).unwrap_or_default(),
            })
        })
        .collect()
}

impl Ctx<'_> {
    /// `line` as the report shows it: the local clock, then what was said, redacted.
    fn said(&self, line: &Line) -> String {
        self.red.line(&format!("{} {}", time::clock((line.us / 1_000_000) as i64), line.message))
    }
}

pub fn read(cx: &mut Ctx<'_>) -> Section {
    let mut s = Section::new("События этой загрузки");
    kernel(cx, &mut s);
    programs(cx, &mut s);
    if let Some(out) = cx.run("упавшие системные службы", "systemctl", &["--failed", "--no-legend", "--plain"]) {
        let names: Vec<String> = units(&out).iter().map(|u| cx.red.line(u)).collect();
        cx.facts.failed_units.extend(names);
    }
    if let Some(out) = cx.run("упавшие службы пользователя", "systemctl", &["--user", "--failed", "--no-legend", "--plain"]) {
        let names: Vec<String> = units(&out).iter().map(|u| cx.red.line(u)).collect();
        cx.facts.failed_units.extend(names);
    }
    let failed = cx.facts.failed_units.clone();
    s.row("Упавшие службы", if failed.is_empty() { "нет".into() } else { failed.join(", ") });
    crashes(cx, &mut s);
    s
}

/// The unit names of `systemctl --failed --plain` (their descriptions may name anything).
pub fn units(out: &str) -> Vec<String> {
    out.lines().filter_map(|l| l.split_whitespace().next()).filter(|u| u.contains('.')).map(str::to_string).collect()
}

fn kernel(cx: &mut Ctx<'_>, s: &mut Section) {
    let fields = "--output-fields=PRIORITY,MESSAGE";
    let Some(out) = cx.run("журнал ядра", "journalctl", &["-k", "-b", "0", "-p", "warning", "-o", "json", fields, KERNEL_LINES, "-q",
        "--no-pager"]) else { return };
    let lines = parse(&out);
    if lines.is_empty() {
        // Every boot has kernel warnings; none at all is a journal the user may not read.
        cx.gap("журнал ядра", "журнал ядра пуст или закрыт: пользователь не в группе adm или systemd-journal");
        return;
    }
    cx.facts.kernel.read = true;
    let mut sorted: [Vec<String>; 6] = Default::default();
    for l in &lines {
        if let Some(a) = about(&l.message) {
            sorted[a as usize].push(cx.said(l));
        }
    }
    let [gpu, disk, oom, hardware, thermal, nvidia] = sorted;
    let k = &mut cx.facts.kernel;
    (k.gpu, k.disk, k.oom, k.hardware, k.thermal, k.nvidia_load) = (gpu.clone(), disk.clone(), oom.clone(), hardware.clone(), thermal.clone(), nvidia.clone());
    let errors = lines.iter().filter(|l| l.priority <= 3).count();
    s.row("Ядро: предупреждений и ошибок", format!("{} (из них ошибок {errors})", lines.len()));
    for (caption, list) in [
        ("Ядро: графика", gpu),
        ("Ядро: диски и файловые системы", disk),
        ("Ядро: нехватка памяти (OOM)", oom),
        ("Ядро: оборудование и прошивка", hardware),
        ("Ядро: перегрев", thermal),
        ("Ядро: загрузка модуля NVIDIA", nvidia),
    ] {
        s.block(caption, list, SHOWN);
    }
}

/// Errors of programs this boot, counted by who said them; the latest
/// lines of the services that touch the screen, sound and memory.
fn programs(cx: &mut Ctx<'_>, s: &mut Section) {
    let fields = "--output-fields=PRIORITY,SYSLOG_IDENTIFIER,_COMM,MESSAGE";
    let Some(out) = cx.run("ошибки программ", "journalctl", &["-b", "0", "-p", "err", "-o", "json", fields, ERROR_LINES, "-q", "--no-pager"]) else { return };
    let lines: Vec<Line> = parse(&out).into_iter().filter(|l| l.source != "kernel").collect();
    let mut counts: Vec<(String, usize)> = Vec::new();
    for l in &lines {
        match counts.iter_mut().find(|(n, _)| *n == l.source) {
            Some((_, c)) => *c += 1,
            None => counts.push((l.source.clone(), 1)),
        }
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    let top: Vec<String> = counts.iter().take(12).map(|(n, c)| cx.red.line(&format!("{n}: {c}"))).collect();
    s.block("Ошибки программ этой загрузки, по источникам", top, 12);
    const WATCHED: &[&str] = &["systemd-oomd", "gdm", "gdm-wayland-session", "gnome-shell", "Xwayland", "pipewire", "wireplumber", "systemd-logind",
        "nova", "udisksd", "nvidia"];
    let watched: Vec<String> = lines.iter().filter(|l| WATCHED.iter().any(|w| l.source.starts_with(w))).map(|l| format!("{}: {}", cx.red.line(&l.source),
        cx.said(l))).collect();
    s.block("Ошибки служб экрана, звука и памяти", watched, SHOWN);
    let killed: Vec<String> = lines.iter().filter(|l| l.source == "systemd-oomd" && l.message.contains("Killed")).map(|l| cx.said(l)).collect();
    cx.facts.kernel.oom.extend(killed);
}

fn crashes(cx: &mut Ctx<'_>, s: &mut Section) {
    match cx.host.run("coredumpctl", &["list", "--since=-7d", "--no-pager", "--no-legend"]) {
        crate::host::Ran::Out(out) => {
            // TIME… PID UID GID SIG COREFILE EXE SIZE: the program and the signal.
            let list: Vec<String> = out
                .lines()
                .filter_map(|l| {
                    let w: Vec<&str> = l.split_whitespace().collect();
                    let exe = w.iter().rev().nth(1)?;
                    let sig = w.iter().rev().nth(3)?;
                    Some(format!("{} {} ({sig})", w.get(1..3)?.join(" "), exe.rsplit('/').next()?))
                })
                .map(|l| cx.red.line(&l))
                .collect();
            cx.facts.crashes = list.clone();
            s.block("Аварийные завершения программ за неделю (coredumpctl)", list, SHOWN);
        }
        // No dumps at all ends with 1 and says so.
        crate::host::Ran::Failed(_, said) if said.contains("No coredumps") => s.row("Аварийные завершения за неделю", "нет"),
        other => {
            let why = other.why("coredumpctl");
            cx.gap("аварийные завершения программ", format!("{why} (пакет systemd-coredump)"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_lines_are_sorted_by_what_they_say() {
        assert_eq!(about("NVRM: Xid (PCI:0000:01:00): 79, GPU has fallen off the bus."), Some(About::Gpu));
        assert_eq!(about("amdgpu 0000:0c:00.0: Fence fallback timer expired on ring gfx_0.1.0"), Some(About::Gpu));
        assert_eq!(about("[drm:nv_drm_atomic_commit [nvidia_drm]] *ERROR* flip_done timed out"), Some(About::Gpu));
        assert_eq!(about("nvidia: module verification failed: signature and/or required key missing - tainting kernel"), Some(About::NvidiaLoad));
        assert_eq!(about("Out of memory: Killed process 4242 (chrome)"), Some(About::Oom));
        assert_eq!(about("blk_update_request: I/O error, dev sda, sector 123"), Some(About::Disk));
        assert_eq!(about("EXT4-fs error (device nvme0n1p2): ext4_find_entry"), Some(About::Disk));
        assert_eq!(about("mce: [Hardware Error]: Machine check events logged"), Some(About::Hardware));
        assert_eq!(about("CPU0: Core temperature above threshold, cpu clock throttled"), Some(About::Thermal));
        assert_eq!(about("kauditd_printk_skb: 14 callbacks suppressed"), None);
        assert_eq!(about("ata3.00: failed command: READ FPDMA QUEUED"), Some(About::Disk));
        assert_eq!(about("usb 1-2: no metadata for this device"), None, "«data» is no SATA port");
    }

    #[test]
    fn journal_lines_and_failed_units_parse() {
        let out = r#"{"__REALTIME_TIMESTAMP":"1800000000000000","PRIORITY":"3","SYSLOG_IDENTIFIER":"pipewire","MESSAGE":"x"}
{"__REALTIME_TIMESTAMP":"1","PRIORITY":"4","_COMM":"y","MESSAGE":[104,105]}
not json"#;
        let l = parse(out);
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].priority, l[0].source.as_str()), (3, "pipewire"));
        assert_eq!((l[1].source.as_str(), l[1].message.as_str()), ("y", "hi"));
        assert_eq!(units("s180-agentd-restart.service loaded failed failed [systemd-run] /usr/bin/python3 /srv/x.py\n"), ["s180-agentd-restart.service"]);
    }
}
