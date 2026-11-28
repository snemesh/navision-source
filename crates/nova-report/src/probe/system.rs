// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system: the distribution, the kernel and what it was started with,
//! the NovaOS build that runs, how long the machine is up, whether it is a
//! virtual one, Secure Boot, and the few variables of the environment that
//! change how graphics are drawn (only those: never the whole environment).

use super::{time, Ctx};
use crate::model::Section;
use std::path::{Path, PathBuf};

/// Words of the kernel's command line that change graphics or memory; the
/// rest of it (the root disk, `crashkernel`) is left out.
const CMDLINE_KEYS: &[&str] = &[
    "nomodeset", "nvidia-drm.modeset", "nvidia-drm.fbdev", "nvidia.NVreg_PreserveVideoMemoryAllocations", "nouveau.modeset",
    "modprobe.blacklist", "rd.driver.blacklist", "module_blacklist", "i915.modeset", "amdgpu.dc", "amdgpu.ppfeaturemask",
    "radeon.modeset", "mem", "maxcpus", "nosmt", "mitigations", "pcie_aspm", "iommu", "amd_iommu", "intel_iommu", "acpi",
];

/// Variables that change how programs draw, shown with their value.
const GRAPHICS_ENV: &[&str] = &[
    "LIBGL_ALWAYS_SOFTWARE", "NOVA_SOFTWARE_RENDER", "GALLIUM_DRIVER", "MESA_LOADER_DRIVER_OVERRIDE", "__GLX_VENDOR_LIBRARY_NAME",
    "__EGL_VENDOR_LIBRARY_FILENAMES", "GBM_BACKEND", "__NV_PRIME_RENDER_OFFLOAD", "WLR_NO_HARDWARE_CURSORS", "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP", "DRI_PRIME",
];

/// Kernel taint bits worth a word (`Documentation/admin-guide/tainted-kernels.rst`).
const TAINTS: &[(u32, &str)] = &[
    (0, "проприетарный модуль"),
    (1, "модуль загружен силой"),
    (4, "машинная проверка процессора (MCE)"),
    (5, "сбой страницы памяти"),
    (7, "ядро было в состоянии ошибки (oops)"),
    (9, "предупреждение ядра (WARN)"),
    (12, "модуль вне дерева ядра"),
    (13, "неподписанный модуль"),
];

/// The words of `cmdline` that [`CMDLINE_KEYS`] name.
pub fn cmdline_words(cmdline: &str) -> Vec<String> {
    cmdline.split_whitespace().filter(|w| CMDLINE_KEYS.contains(&w.split('=').next().unwrap_or(""))).map(str::to_string).collect()
}

/// The taint bits of `mask` in words.
pub fn taints(mask: u64) -> Vec<&'static str> {
    TAINTS.iter().filter(|(bit, _)| mask >> bit & 1 == 1).map(|(_, w)| *w).collect()
}

/// The compositor's program: our parent when it started us, else the
/// user's running `nova-comp`.
fn compositor(cx: &Ctx<'_>) -> Option<PathBuf> {
    let root = cx.host.root();
    let exe = |pid: &str| std::fs::read_link(root.path(&format!("proc/{pid}/exe"))).ok();
    let is_comp = |pid: &str| root.line(&format!("proc/{pid}/comm")).as_deref() == Some("nova-comp");
    let parent = root.text("proc/self/stat").and_then(|s| s.rsplit(')').next()?.split_whitespace().nth(1).map(str::to_string));
    if let Some(p) = parent.filter(|p| is_comp(p)) {
        return exe(&p);
    }
    // The session's own draws on the monitor (`--backend udev`); stands and
    // agents' desks are nested copies.
    let comps: Vec<String> = root.names("proc").into_iter().filter(|n| n.bytes().all(|b| b.is_ascii_digit()) && is_comp(n)).collect();
    let on_monitor = |p: &String| root.text(&format!("proc/{p}/cmdline")).is_some_and(|c| c.contains("--backend\0udev"));
    comps.iter().find(|p| on_monitor(p)).or(comps.first()).and_then(|p| exe(p))
}

/// What build `exe` is: an installed release (`/usr/lib/novaos/releases/<sha>/…`)
/// with its `RELEASE` file, or a working copy.
pub fn build_of(exe: &Path, release: Option<&str>) -> String {
    let field = |k: &str| release.and_then(|t| t.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=').map(str::trim)));
    match (field("sha"), field("date")) {
        (Some(sha), date) => format!("установленная сборка {} от {}", &sha[..sha.len().min(10)], date.unwrap_or("?")),
        _ if exe.starts_with("/usr/lib/novaos") => "установленная сборка (без файла RELEASE)".into(),
        _ => "сборка из рабочей папки (dev)".into(),
    }
}

pub fn read(cx: &mut Ctx<'_>) -> Section {
    let mut s = Section::new("Система");
    let root = cx.host.root().clone();
    let os = root.text("etc/os-release").and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())));
    s.row("Дистрибутив", os.unwrap_or_else(|| "не известен (нет /etc/os-release)".into()));
    s.row("Ядро", cx.line("proc/sys/kernel/osrelease").unwrap_or_default());
    match compositor(cx) {
        Some(exe) => {
            let release = exe.ancestors().nth(3).and_then(|dir| std::fs::read_to_string(dir.join("RELEASE")).ok());
            s.row("NovaOS", build_of(&exe, release.as_deref()));
        }
        None => {
            s.row("NovaOS", "компоновщик не найден среди процессов");
            cx.gap("версия NovaOS", "процесс nova-comp этого пользователя не найден: отчёт сделан не из сеанса NovaOS");
        }
    }
    let up = root.text("proc/uptime").and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok());
    if let Some(up) = up {
        s.row("Работает с загрузки", time::span(up as u64));
        s.row("Время загрузки", time::local(time::now() - up as i64));
    }
    let cmdline = root.text("proc/cmdline").unwrap_or_default();
    let words = cmdline_words(&cmdline);
    cx.facts.nomodeset = words.iter().any(|w| w == "nomodeset");
    cx.facts.nouveau_blacklisted |= words.iter().any(|w| w.contains("blacklist") && w.contains("nouveau"));
    s.row("Параметры ядра (графика, память)", if words.is_empty() { "особых нет".into() } else { words.join(" ") });
    if let Some(mask) = cx.line("proc/sys/kernel/tainted").and_then(|t| t.parse::<u64>().ok()) {
        let t = taints(mask);
        s.row("Метки ядра (taint)", if mask == 0 { "нет".to_string() } else { format!("{mask}: {}",
            if t.is_empty() { "прочие".into() } else { t.join(", ") }) });
    }
    virtualization(cx, &mut s);
    secure_boot(cx, &mut s);
    let env: Vec<String> = GRAPHICS_ENV.iter().filter_map(|k| std::env::var(k).ok().map(|v| format!("{k}={}", cx.red.line(&v)))).collect();
    s.row("Переменные графики", if env.is_empty() { "не заданы".into() } else { env.join(" ") });
    s
}

fn virtualization(cx: &mut Ctx<'_>, s: &mut Section) {
    let kind = cx.host.run("systemd-detect-virt", &[]);
    // It ends with 1 and says `none` on bare metal.
    let said = match &kind {
        crate::host::Ran::Out(o) => o.trim().to_string(),
        crate::host::Ran::Failed(Some(1), _) => "none".into(),
        other => {
            let why = other.why("systemd-detect-virt");
            cx.gap("виртуализация", why);
            return;
        }
    };
    if said == "none" || said.is_empty() {
        s.row("Виртуальная машина", "нет");
    } else {
        s.row("Виртуальная машина", said.clone());
        cx.facts.virtual_machine = Some(said);
    }
}

fn secure_boot(cx: &mut Ctx<'_>, s: &mut Section) {
    if !cx.host.root().path("sys/firmware/efi").exists() {
        s.row("Secure Boot", "нет: загрузка через BIOS, без UEFI");
        cx.facts.secure_boot = Some(false);
        return;
    }
    // mokutil asks the firmware's variables, readable by anyone.
    let out = cx.host.run("mokutil", &["--sb-state"]);
    let text = match &out {
        crate::host::Ran::Out(o) => o.clone(),
        // Some versions end with 1 when Secure Boot is off, saying so.
        crate::host::Ran::Failed(_, said) if said.contains("SecureBoot") => said.clone(),
        other => {
            let why = other.why("mokutil");
            cx.gap("Secure Boot", why);
            return;
        }
    };
    let on = text.contains("SecureBoot enabled");
    cx.facts.secure_boot = Some(on);
    s.row("Secure Boot", if on { "включён" } else { "выключен" });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_words_of_graphics_and_memory_are_kept() {
        let words = cmdline_words("BOOT_IMAGE=/vmlinuz root=UUID=abc ro quiet splash nomodeset nvidia-drm.modeset=1 crashkernel=2G");
        assert_eq!(words, ["nomodeset", "nvidia-drm.modeset=1"]);
    }

    #[test]
    fn taints_read_as_words() {
        assert_eq!(taints(0), Vec::<&str>::new());
        assert_eq!(taints(1 | 1 << 12 | 1 << 13), ["проприетарный модуль", "модуль вне дерева ядра", "неподписанный модуль"]);
    }

    #[test]
    fn the_build_is_told_from_its_release_file() {
        let exe = Path::new("/usr/lib/novaos/releases/141cf9cd776ad409e178b2560f213b6eec8b025f/target/release/nova-comp");
        let release = "sha=141cf9cd776ad409e178b2560f213b6eec8b025f\ndate=2026-11-14T16:47:44Z\nsubject=Train\n";
        assert_eq!(build_of(exe, Some(release)), "установленная сборка 141cf9cd77 от 2026-11-14T16:47:44Z");
        assert_eq!(build_of(Path::new("/home/u/projects/NovaOS/target/release/nova-comp"), None), "сборка из рабочей папки (dev)");
    }
}
