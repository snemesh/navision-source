// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The top of Settings → О системе: Navision's build that runs (its
//! `RELEASE` beside the running compositor, as `scripts/promote` installs
//! it into `/usr/lib/novaos/releases/<sha>`; a build from the working
//! folder is «dev», `crate::session::dev_build`), the release installed
//! now (`/usr/lib/novaos/current`: newer than the running one means it
//! waits for a restart, `docs/AUTO-INSTALL.md`), the system and this
//! computer (`/etc/os-release`, `/proc`, the GL renderer the compositor
//! draws with). Read once a session on a thread ([`gather`]); the parsing is
//! pure and tested here.

use jiff::{civil, Timestamp};
use nova_settings::report::About;
use std::path::Path;

/// Where `scripts/promote` installs releases.
const INSTALLED: &str = "/usr/lib/novaos/current";

/// A release as its `RELEASE` file says it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Release {
    pub sha: String,
    /// When it was built and installed, UTC.
    pub date: Option<Timestamp>,
}

/// `key=value` lines of `RELEASE`.
pub fn release(text: &str) -> Option<Release> {
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(str::trim);
    let sha = get("sha")?.to_string();
    let date = get("date").and_then(|d| d.parse::<Timestamp>().ok());
    Some(Release { sha, date })
}

/// `PRETTY_NAME` of `/etc/os-release`.
pub fn os_name(text: &str) -> String {
    text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim().trim_matches('"').to_string()).unwrap_or_default()
}

/// The processor's model of `/proc/cpuinfo`, without its core count.
pub fn cpu(text: &str) -> String {
    let name = text.lines().find_map(|l| l.strip_prefix("model name")?.split_once(':').map(|(_, v)| v.trim())).unwrap_or_default();
    // «AMD Ryzen 9 9900X 12-Core Processor»: the cores and «Processor» say nothing the model does not.
    let words: Vec<&str> = name.split_whitespace().filter(|w| !w.ends_with("-Core")).collect();
    let words = if words.last() == Some(&"Processor") { &words[..words.len() - 1] } else { &words[..] };
    words.join(" ")
}

/// `MemTotal` of `/proc/meminfo` as the person counts it: «64 ГБ».
pub fn memory(text: &str) -> String {
    let kb: u64 = text.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse().ok()).unwrap_or(0);
    if kb == 0 {
        return String::new();
    }
    // The kernel and the firmware keep some: a 64 GB machine shows 59.5 GiB.
    // Said as the size of memory sold, the next one up.
    const SOLD: [u64; 14] = [2, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256];
    let gib = kb as f64 / 1024.0 / 1024.0;
    let sold = SOLD.into_iter().find(|&s| s as f64 >= gib).unwrap_or(gib.ceil() as u64);
    format!("{sold} ГБ")
}

/// What the GL renderer names, without the driver's details in brackets.
pub fn gpu(renderer: &str) -> String {
    let name = renderer.split(" (").next().unwrap_or(renderer).trim();
    if nova_render::gpu::is_software_renderer(renderer) { format!("{name} (программная отрисовка)") } else { name.to_string() }
}

/// A moment as the page says it: «сегодня, 13:14», «вчера, 02:10», «12.11.2026».
pub fn when(at: Timestamp, today: civil::Date) -> String {
    let local = nova_time::local(at);
    let days = today.duration_since(local.date()).as_secs() / 86_400;
    match days {
        0 => format!("сегодня, {}", local.strftime("%H:%M")),
        1 => format!("вчера, {}", local.strftime("%H:%M")),
        _ => format!("{:02}.{:02}.{}", local.day(), local.month(), local.year()),
    }
}

/// The rows from what was read: the running release (`None`: not one
/// installed, a build of the working folder), the one installed now.
pub fn about(running: Option<Release>, installed: Option<Release>, dev: bool, os: String, computer: String, today: civil::Date) -> About {
    // Not run from an installed release: a build of a working folder, whatever the session said.
    let dev = dev || running.is_none();
    let date = |r: &Release| r.date.map(|d| nova_time::local(d).strftime("%d.%m.%Y").to_string());
    let build = match (&running, dev) {
        (_, true) | (None, _) => "Сборка из рабочей папки · dev".to_string(),
        (Some(r), false) => match date(r) {
            Some(d) => format!("Сборка {} от {d}", short(&r.sha)),
            None => format!("Сборка {}", short(&r.sha)),
        },
    };
    let waiting = !dev && matches!((&running, &installed), (Some(a), Some(b)) if a.sha != b.sha);
    let installed = installed.and_then(|r| r.date).map(|d| when(d, today)).unwrap_or_default();
    About { known: true, build, dev, os, computer, installed, waiting, folder: String::new() }
}

fn short(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

/// The `RELEASE` of the release `exe` runs from: in a folder above it.
fn running(exe: &Path) -> Option<Release> {
    exe.ancestors().skip(1).take(4).find_map(|d| std::fs::read_to_string(d.join("RELEASE")).ok()).and_then(|t| release(&t))
}

/// Everything read, on the caller's thread: a few small files.
pub fn gather(renderer: Option<String>) -> About {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let running = std::env::current_exe().ok().and_then(|e| running(&e));
    let installed = std::fs::read_to_string(Path::new(INSTALLED).join("RELEASE")).ok().and_then(|t| release(&t));
    let host = read("/proc/sys/kernel/hostname").trim().to_string();
    let parts = [host, cpu(&read("/proc/cpuinfo")), memory(&read("/proc/meminfo")), renderer.map(|r| gpu(&r)).unwrap_or_default()];
    let computer = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ");
    let folder = nova_paths::xdg::tilde(nova_paths::user_dirs::folder("DOCUMENTS").display().to_string());
    About { folder, ..about(running, installed, crate::session::dev_build::on(), os_name(&read("/etc/os-release")), computer, nova_time::today()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_files_say() {
        let r = release("sha=0b8c13a473d39cc30c3f3416f2a08e060c7f45ef\ndate=2026-11-15T12:14:25Z\nbranch=(detached)\n").unwrap();
        assert_eq!(r.sha, "0b8c13a473d39cc30c3f3416f2a08e060c7f45ef");
        assert_eq!(r.date, Some("2026-11-15T12:14:25Z".parse().unwrap()));
        assert_eq!(release("date=x"), None, "no sha: no release");
        let with = |date: &str| release(&format!("sha=a\ndate={date}\n")).unwrap().date;
        assert_eq!(with("2026-11-15T14:14:25+02:00"), r.date, "an offset: the same moment");
        assert_eq!(with("2026-11-15T12:14:25.5Z").map(|d| d.as_millisecond()), Some(1_794_744_865_500));
        assert_eq!(with("15.11.2026"), None, "not RFC 3339: no date");
        assert_eq!(os_name("NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 26.04.1 LTS\"\n"), "Ubuntu 26.04.1 LTS");
        assert_eq!(cpu("processor\t: 0\nmodel name\t: AMD Ryzen 9 9900X 12-Core Processor\n"), "AMD Ryzen 9 9900X");
        assert_eq!(cpu("model name\t: Intel(R) Core(TM) i7-8700 CPU @ 3.20GHz\n"), "Intel(R) Core(TM) i7-8700 CPU @ 3.20GHz");
        assert_eq!(cpu("model name\t: AMD Ryzen 7 7840HS w/ Radeon 780M Graphics\n"), "AMD Ryzen 7 7840HS w/ Radeon 780M Graphics");
        assert_eq!(memory("MemTotal:       62357228 kB\n"), "64 ГБ");
        assert_eq!(memory("MemTotal:       16303580 kB\n"), "16 ГБ");
        assert_eq!(memory(""), "");
        assert_eq!(gpu("AMD Radeon Graphics (radeonsi, raphael_mendocino, LLVM 20.1.2, DRM 3.64, 7.0.0)"), "AMD Radeon Graphics");
        assert_eq!(gpu("llvmpipe (LLVM 20.1.2, 256 bits)"), "llvmpipe (программная отрисовка)");
    }

    #[test]
    fn the_build_is_the_running_one_and_a_newer_one_waits() {
        let now = civil::date(2026, 11, 15);
        let at = |d, h| Some(nova_time::zone().to_timestamp(civil::date(2026, 11, d).at(h, 14, 0, 0)).unwrap());
        let a = Release { sha: "0b8c13a473d39cc3".into(), date: at(15, 13) };
        let b = Release { sha: "bc4e2b28a921bbf1".into(), date: at(14, 2) };
        let same = about(Some(a.clone()), Some(a.clone()), false, "Ubuntu".into(), "pc".into(), now);
        assert_eq!((same.build.as_str(), same.installed.as_str(), same.waiting), ("Сборка 0b8c13a4 от 15.11.2026", "сегодня, 13:14", false));
        let newer = about(Some(b.clone()), Some(a.clone()), false, String::new(), String::new(), now);
        assert!(newer.waiting && newer.build.starts_with("Сборка bc4e2b28"), "{newer:?}");
        let dev = about(Some(b), Some(a), true, String::new(), String::new(), now);
        assert_eq!((dev.build.as_str(), dev.waiting), ("Сборка из рабочей папки · dev", false), "dev says so, honestly");
        let none = about(None, None, false, String::new(), String::new(), now);
        assert_eq!((none.installed.as_str(), none.dev), ("", true), "nothing installed, not run from a release: dev");
        assert_eq!(when(at(14, 2).unwrap(), now), "вчера, 02:14");
        assert_eq!(when(at(2, 2).unwrap(), now), "02.11.2026");
    }

    #[test]
    fn the_running_release_is_found_above_its_program() {
        let root = std::env::temp_dir().join(format!("nova-about-{}", std::process::id()));
        let bin = root.join("releases/abc/target/release");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(root.join("releases/abc/RELEASE"), "sha=abcdef0123\n").unwrap();
        assert_eq!(running(&bin.join("nova-comp")).map(|r| r.sha), Some("abcdef0123".into()));
        assert_eq!(running(&root.join("nova-comp")), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
