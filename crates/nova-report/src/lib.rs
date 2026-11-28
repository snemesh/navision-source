// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Отчёт о системе»: when someone asks (Settings → Отчёт о системе, or
//! `nova-report` from a console when the screen will not draw), read the
//! machine once — the system and NovaOS build, the hardware, the graphics
//! and the driver that really draws, resources, drives, this boot's errors
//! and NovaOS's own logs — and write it as one Markdown file the user
//! sends themselves. The summary tells facts apart from what is likely and
//! says what could not be read. Nothing here runs in the background,
//! nothing is sent anywhere, nothing is installed or tested under load.
//!
//! Parts: [`probe`] reads (through [`host::Host`], the machine or a fake),
//! [`redact`] hides what may not leave the machine, [`verdict`] draws the
//! conclusions from [`facts::Facts`], [`markdown`] writes the file,
//! [`issue`] makes GitHub's form for a new issue; [`fix`] is the check
//! at login: the same rules, read for what `scripts/install-gpu` fixes.

pub mod facts;
pub mod fix;
pub mod host;
pub mod issue;
pub mod markdown;
pub mod model;
pub mod probe;
pub mod redact;
pub mod verdict;

use model::{Finding, Gap, Section};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// A report made.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// When, on the local clock.
    pub made: String,
    /// «Ubuntu 26.04.1 LTS, ядро 7.0.0-43, NovaOS …»: the line under the title.
    pub about: String,
    pub findings: Vec<Finding>,
    pub gaps: Vec<Gap>,
    pub sections: Vec<Section>,
    /// Seconds it took.
    pub took: f64,
}

/// What the caller knows that the machine does not say.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// The compositor that asked takes explicit sync (`linux-drm-syncobj`).
    pub explicit_sync: Option<bool>,
}

/// The check at login: the system's, the hardware's and the graphics'
/// probes only (no journals, no drives), and the offer `install-gpu` makes
/// of them; `drawing`: the compositor's DRM driver and GL renderer, as it
/// says them (else its log is read).
pub fn gpu_check(host: &dyn host::Host, drawing: Option<(String, String)>) -> (nova_settings::report::GpuOffer, Vec<Finding>) {
    let mut cx = probe::Ctx::new(host, redact::Redactor::new("", "", ""));
    cx.facts.drawing = drawing.map(|(driver, renderer)| facts::Drawing { line: format!("driver={driver} gl_renderer={renderer}"), driver, renderer,
        version: String::new() });
    for (name, p) in probe::ALL {
        if ["система", "оборудование", "графика"].contains(name) {
            p(&mut cx);
        }
    }
    let findings = verdict::findings(&cx.facts).into_iter().filter(|f| f.area == model::Area::Driver || f.title.contains("nomodeset")).collect();
    (fix::offer(&cx.facts, fix::dismissed(&host.state()).as_deref()), findings)
}

/// Read `host` once and draw the conclusions.
pub fn collect(host: &dyn host::Host, options: Options) -> Report {
    let started = Instant::now();
    let made = probe::time::local(probe::time::now());
    let root = host.root();
    let user = host.home().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let login = std::env::var("USER").unwrap_or(user);
    let red = redact::Redactor::new(&host.home().to_string_lossy(), &login, &root.line("proc/sys/kernel/hostname").unwrap_or_default());
    let mut cx = probe::Ctx::new(host, red);
    cx.facts.explicit_sync = options.explicit_sync;
    let sections: Vec<Section> = probe::ALL
        .iter()
        .enumerate()
        .map(|(i, (_, p))| {
            probe::READING.store(i, std::sync::atomic::Ordering::Relaxed);
            p(&mut cx)
        })
        .collect();
    let row = |title: &str, name: &str| sections.iter().find(|s| s.title == title).and_then(|s| s.rows.iter().find(|(k, _)| k == name)).map(|(_, v)| v.clone());
    let about = [row("Система", "Дистрибутив"), row("Система", "Ядро").map(|k| format!("ядро {k}")), row("Система", "NovaOS").map(|n| format!("NovaOS: {n}"))]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    Report { made, about, findings: verdict::findings(&cx.facts), gaps: cx.gaps, sections, took: started.elapsed().as_secs_f64() }
}

/// The file's name for a report made `secs` since the epoch: ASCII only,
/// so that any messenger and mail keeps it as it is.
pub fn file_name(made: &str) -> String {
    // To the second: two reports in one minute are two files.
    let stamp: String = made.chars().take(19).map(|c| if c.is_ascii_digit() { c } else { '-' }).collect();
    format!("novaos-report-{}.md", stamp.trim_end_matches('-'))
}

/// Write `r` into `dir` (made if missing) as a whole file or not at all.
pub fn save(r: &Report, dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(file_name(&r.made));
    // Only its owner reads it until they send it (0600).
    nova_paths::file::write_private(&path, markdown::render(r).as_bytes())?;
    Ok(path)
}

/// What the program tells the compositor of a report saved at `path`.
pub fn outcome(r: &Report, path: &Path) -> nova_settings::report::ReportDone {
    use nova_settings::report::{ReportLine, Sure};
    let sure = |k| match k {
        model::Kind::Fact => Sure::Fact,
        model::Kind::Likely => Sure::Likely,
        model::Kind::Note => Sure::Note,
    };
    let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    nova_settings::report::ReportDone {
        path: path.to_string_lossy().into_owned(),
        made: r.made.clone(),
        headline: markdown::headline(r),
        lines: r.findings.iter().map(|f| ReportLine { sure: sure(f.kind), text: f.title.clone() }).collect(),
        gaps: r.gaps.len(),
        issue_url: issue::url(r, &file),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use host::{fake::Fake, Ran};

    #[test]
    fn file_names_are_ascii_and_by_the_minute() {
        assert_eq!(file_name("2026-11-14 18:05:33 +0100"), "novaos-report-2026-11-14-18-05-33.md");
    }

    /// A machine as a user's complaint describes it: a GTX 1070
    /// that the firmware's frame buffer drives, NVIDIA's package installed,
    /// Secure Boot on, the compositor on llvmpipe.
    #[test]
    fn a_gtx_1070_without_its_driver_is_found_and_said() {
        let mut f = Fake::new("gtx");
        f.file("etc/os-release", "PRETTY_NAME=\"Ubuntu 26.04.1 LTS\"\n")
            .file("proc/sys/kernel/osrelease", "7.0.0-43-generic\n")
            .file("proc/sys/kernel/hostname", "home-pc\n")
            .file("proc/cmdline", "BOOT_IMAGE=/vmlinuz root=UUID=x ro quiet splash\n")
            .file("proc/meminfo", "MemTotal: 8000000 kB\nMemAvailable: 5000000 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n")
            .file("proc/modules", "simpledrm 1 0 - Live\n")
            .file("sys/firmware/efi/x", "")
            .file("sys/class/drm/card0/device/x", "")
            .file("var/lib/dpkg/status", "Package: nvidia-driver-580\nStatus: install ok installed\nVersion: 580.95.05\n")
            .file("home/user/.local/state/nova/nova-comp.log",
                "2026-11-14T16:23:13Z  INFO nova_comp::backend::udev::gpu_info: gpu: drawing with driver=\"simpledrm\" gl_vendor=Mesa gl_renderer=llvmpipe (LLVM 20.1.2, 256 bits) gl_version=OpenGL ES 3.2 Mesa 25\n")
            .file("sys/bus/pci/devices/0000:01:00.0/vendor", "0x10de\n")
            .file("sys/bus/pci/devices/0000:01:00.0/device", "0x1b81\n")
            .link("sys/class/drm/card0/device/driver", "../../simpledrm");
        f.answer("lspci", Ran::Out("01:00.0 VGA compatible controller [0300]: NVIDIA Corporation GP104 [GeForce GTX 1070] [10de:1b81] (rev a1)\n\tKernel modules: nouveau, nvidia\n".into()))
            .answer("mokutil", Ran::Out("SecureBoot enabled\n".into()))
            .answer("modinfo", Ran::Out("580.95.05\n".into()))
            .answer("systemd-detect-virt", Ran::Failed(Some(1), String::new()))
            // A unit named after the computer: its name is hidden in the summary and the issue too.
            .answer("systemctl", Ran::Out("home-pc-backup.service loaded failed failed Backup of home-pc\n".into()));
        let r = collect(&f, Options { explicit_sync: Some(false) });
        let titles: Vec<&str> = r.findings.iter().map(|x| x.title.as_str()).collect();
        assert!(titles.iter().any(|t| t.contains("рисует процессором")), "{titles:?}");
        assert!(titles.iter().any(|t| t.contains("NVIDIA не загружен")), "{titles:?}");
        assert!(titles.iter().any(|t| t.contains("Secure Boot")), "{titles:?}");
        let md = markdown::render(&r);
        assert!(md.contains("Ubuntu 26.04.1 LTS") && md.contains("GeForce GTX 1070"), "{md}");
        assert!(md.contains("## Чего не хватает"), "the journal and the drives were not read: said so");
        assert!(!md.contains("home-pc"), "the computer's name stays home");
        assert!(md.contains("<host>-backup.service"), "the failed unit is named, redacted: {md}");
        let dir = f.dir.join("out");
        let path = save(&r, &dir).expect("saved");
        let done = outcome(&r, &path);
        assert!(done.issue_url.contains("snemesh/navision") && done.lines.len() == r.findings.len());
        assert!(!done.issue_url.contains("home-pc"), "nor in the issue");
        assert_eq!(std::fs::read_to_string(path).unwrap(), md);
    }

    /// The check at login on the GTX 1070 of 14.11 and on a Radeon in order.
    #[test]
    fn the_check_at_login_offers_the_driver_and_is_quiet_when_all_is_well() {
        let mut f = Fake::new("gpu-check");
        f.file("proc/cmdline", "BOOT_IMAGE=/vmlinuz ro quiet splash\n")
            .file("sys/bus/pci/devices/0000:01:00.0/vendor", "0x10de\n")
            .file("sys/class/drm/card0/device/vendor", "0x10de\n")
            .file("var/lib/dpkg/status", "Package: vim\nStatus: install ok installed\nVersion: 9\n")
            .link("sys/class/drm/card0/device/driver", "../../simpledrm");
        f.answer("lspci", Ran::Out("01:00.0 VGA compatible controller [0300]: NVIDIA Corporation GP104 [GeForce GTX 1070] [10de:1b81]\n".into()))
            .answer("systemd-detect-virt", Ran::Failed(Some(1), String::new()))
            .answer("modinfo", Ran::Failed(Some(1), "modinfo: ERROR: Module nvidia not found.".into()));
        let (offer, findings) = gpu_check(&f, Some(("simpledrm".into(), "llvmpipe (LLVM 20.1.2, 256 bits)".into())));
        assert_eq!(offer.key, "nvidia-driver", "{offer:?}");
        assert!(offer.ask && offer.reboot && offer.problem == "рисует процессор");
        assert!(findings.iter().any(|x| x.title.contains("NVIDIA не загружен")), "{findings:?}");
        fix::dismiss(&host::Host::state(&f), &offer.key).unwrap();
        assert!(!gpu_check(&f, None).0.ask, "turned down: remembered");

        let mut amd = Fake::new("gpu-check-amd");
        amd.file("proc/cmdline", "ro quiet\n")
            .file("sys/class/drm/card1/device/vendor", "0x1002\n")
            .file("var/lib/dpkg/status", "Package: libgl1-mesa-dri\nStatus: install ok installed\nVersion: 25\n\n\
                Package: libegl-mesa0\nStatus: install ok installed\nVersion: 25\n\nPackage: libgbm1\nStatus: install ok installed\nVersion: 25\n")
            .link("sys/class/drm/card1/device/driver", "../../amdgpu");
        amd.answer("systemd-detect-virt", Ran::Failed(Some(1), String::new()));
        let (offer, findings) = gpu_check(&amd, Some(("amdgpu".into(), "AMD Radeon 780M (radeonsi, gfx1103)".into())));
        assert_eq!(offer, Default::default(), "{findings:?}");
        assert!(findings.is_empty(), "{findings:?}");
    }

    /// This machine, read for real: nothing panics, and the file says what it read.
    #[test]
    fn this_machine_makes_a_report() {
        let r = collect(&host::Machine::default(), Options::default());
        let md = markdown::render(&r);
        assert!(md.contains("### Система") && md.contains("### Ресурсы"), "{md}");
        assert!(r.gaps.iter().any(|g| g.what == "explicit sync"), "not told by a compositor: a gap, not a guess");
    }
}
