// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Graphics: each card with the kernel driver bound to it, the monitors
//! on it, the graphics modules loaded, NVIDIA's driver (loaded, installed,
//! built for this kernel, `modeset`), what NovaOS's compositor said it
//! draws with (its log at start, `gpu: drawing with`), whether it takes
//! explicit sync, and the Vulkan devices programs see.

use super::Ctx;
use crate::facts::{Card, Drawing};
use crate::model::Section;

/// Graphics modules worth naming when loaded.
const MODULES: &[&str] = &["nvidia", "nvidia_drm", "nvidia_modeset", "nvidia_uvm", "nouveau", "amdgpu", "radeon", "i915", "xe", "simpledrm", "efidrm",
    "vesadrm", "vmwgfx", "virtio_gpu", "vkms"];

/// NVIDIA's packages of Ubuntu: the driver, its DKMS source, prebuilt modules.
const NVIDIA_PACKAGES: &[&str] = &["nvidia-driver-", "nvidia-dkms-", "linux-modules-nvidia-", "nvidia-kernel-", "libnvidia-gl-", "nvidia-utils-"];

/// Mesa's packages without which EGL and GBM do not start on Intel and AMD
/// (`scripts/session-packages` installs them).
pub const MESA_PACKAGES: &[&str] = &["libgl1-mesa-dri", "libegl-mesa0", "libgbm1"];

/// NVIDIA's sleep units: each wanted by systemd's sleep it hooks.
const SLEEP_UNITS: &[(&str, &str)] = &[("nvidia-suspend.service", "systemd-suspend.service"), ("nvidia-resume.service", "systemd-suspend.service"),
    ("nvidia-hibernate.service", "systemd-hibernate.service")];

/// The first `580.95.05` of a line as numbers (`/proc/driver/nvidia/version`, `modinfo -F version`).
pub fn version(line: &str) -> Option<Vec<u32>> {
    line.split_whitespace().find_map(|w| {
        let parts: Vec<u32> = w.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
        (parts.len() >= 2 && parts[0] >= 100).then_some(parts)
    })
}

/// The newest `nvidia-driver-NNN` of `ubuntu-drivers list` (a desktop
/// driver before a `-server` one of the same number).
pub fn offered(list: &str) -> Option<String> {
    let number = |name: &str| name.strip_prefix("nvidia-driver-")?.split('-').next()?.parse::<u32>().ok();
    list.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| number(w).is_some())
        .max_by_key(|w| (number(w), !w.ends_with("-server"), !w.contains("-open")))
        .map(str::to_string)
}

/// Graphics modules in `/proc/modules`.
pub fn loaded(modules: &str) -> Vec<String> {
    modules.lines().filter_map(|l| l.split_whitespace().next()).filter(|m| MODULES.contains(m)).map(str::to_string).collect()
}

/// Installed packages of `/var/lib/dpkg/status` whose names start with one of `prefixes`.
pub fn installed(status: &str, prefixes: &[&str]) -> Vec<String> {
    status
        .split("\n\n")
        .filter_map(|stanza| {
            let field = |k: &str| stanza.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(": ").map(str::trim));
            let name = field("Package")?;
            let ok = field("Status").is_some_and(|s| s.ends_with(" installed"));
            (ok && prefixes.iter().any(|p| name.starts_with(p))).then(|| format!("{name} {}", field("Version").unwrap_or("")))
        })
        .collect()
}

/// The compositor's `gpu: drawing with` line (as `nova_comp::backend::udev::gpu_info` writes it), the last in `log`.
pub fn drawing(log: &str) -> Option<Drawing> {
    let line = log.lines().rev().map(crate::redact::strip_ansi).find(|l| l.contains("gpu: drawing with"))?;
    let after = |key: &str, until: &str| -> String {
        let Some(at) = line.find(key) else { return String::new() };
        let rest = &line[at + key.len()..];
        rest[..rest.find(until).unwrap_or(rest.len())].trim().trim_matches('"').to_string()
    };
    Some(Drawing { driver: after("driver=", " "), renderer: after("gl_renderer=", " gl_version="), version: after("gl_version=", "\n"), line })
}

/// `vulkaninfo --summary`'s devices: «name — driver (info)».
pub fn vulkan_devices(out: &str) -> Vec<String> {
    let mut devices = Vec::new();
    let (mut name, mut driver) = (String::new(), String::new());
    for l in out.lines() {
        let Some((k, v)) = l.split_once('=') else { continue };
        let v = v.trim().to_string();
        match k.trim() {
            "deviceName" => name = v,
            "driverName" => driver = v,
            "driverInfo" => devices.push(format!("{} — {driver} ({v})", std::mem::take(&mut name))),
            _ => {}
        }
    }
    devices
}

/// The monitor's name in an EDID (its descriptor `0xFC`).
pub fn edid_name(edid: &[u8]) -> Option<String> {
    (edid.len() >= 128).then_some(())?;
    (0..4).map(|i| 54 + i * 18).find_map(|at| {
        let d = edid.get(at..at + 18)?;
        (d[0] == 0 && d[1] == 0 && d[3] == 0xFC).then(|| String::from_utf8_lossy(&d[5..]).trim_end_matches(['\n', ' ', '\0']).trim().to_string())
    })
}

pub fn read(cx: &mut Ctx<'_>) -> Section {
    let mut s = Section::new("Графика");
    cards(cx, &mut s);
    let root = cx.host.root().clone();
    let modules = root.text("proc/modules").map(|t| loaded(&t)).unwrap_or_default();
    s.row("Модули графики", if modules.is_empty() { "ни одного".into() } else { modules.join(", ") });
    cx.facts.modules = modules;
    if cx.facts.cards.iter().any(Card::nvidia) {
        nvidia(cx, &mut s);
        nvidia_setup(cx, &mut s);
    }
    if cx.facts.cards.iter().any(Card::mesa) {
        mesa(cx, &mut s);
    }
    compositor(cx, &mut s);
    if let Some(out) = cx.run("устройства Vulkan", "vulkaninfo", &["--summary"]) {
        s.block("Vulkan (vulkaninfo --summary)", vulkan_devices(&out).iter().map(|l| cx.red.line(l)).collect(), 10);
    }
    s
}

/// The DRM cards of `/sys/class/drm`, merged with what `lspci` named.
fn cards(cx: &mut Ctx<'_>, s: &mut Section) {
    let root = cx.host.root().clone();
    let names: Vec<String> = root.names("sys/class/drm").into_iter().filter(|n| n.starts_with("card") && !n.contains('-')).collect();
    let mut cards = std::mem::take(&mut cx.facts.cards);
    for name in &names {
        let dev = format!("sys/class/drm/{name}/device");
        let link = std::fs::read_link(root.path(&dev)).ok();
        let bus = link.as_ref().and_then(|l| l.file_name()).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let slot = bus.strip_prefix("0000:").unwrap_or(&bus).to_string();
        let driver = std::fs::read_link(root.path(&format!("{dev}/driver"))).ok().and_then(|d| d.file_name().map(|f| f.to_string_lossy().into_owned()));
        let at = cards.iter().position(|c| c.name == slot).unwrap_or_else(|| {
            cards.push(Card { name: slot.clone(), model: bus.clone(), ..Default::default() });
            cards.len() - 1
        });
        let c = &mut cards[at];
        c.vendor = root.line(&format!("{dev}/vendor")).unwrap_or_default();
        c.device = root.line(&format!("{dev}/device")).unwrap_or_default();
        c.boot_vga = root.line(&format!("{dev}/boot_vga")).as_deref() == Some("1");
        c.driver = c.driver.clone().or(driver);
        let link = match (root.line(&format!("{dev}/current_link_speed")), root.line(&format!("{dev}/current_link_width"))) {
            (Some(speed), Some(width)) => format!(", PCIe {speed} x{width}"),
            _ => String::new(),
        };
        let model = if c.model.is_empty() { format!("{} {}", c.vendor, c.device) } else { c.model.clone() };
        let drv = c.driver.clone().map_or_else(|| "драйвер не привязан".into(), |d| format!("драйвер {d}"));
        s.row(format!("Карта {name}"), cx.red.line(&format!("{model} — {drv}{}{link}", if c.boot_vga { ", основная" } else { "" })));
        for out in root.names("sys/class/drm").into_iter().filter(|n| n.starts_with(&format!("{name}-"))) {
            let status = root.line(&format!("sys/class/drm/{out}/status")).unwrap_or_default();
            if status != "connected" {
                continue;
            }
            let mode = root.line(&format!("sys/class/drm/{out}/modes")).unwrap_or_default();
            let edid = std::fs::read(root.path(&format!("sys/class/drm/{out}/edid"))).ok().and_then(|e| edid_name(&e));
            let port = out.trim_start_matches(&format!("{name}-")).to_string();
            s.row(format!("Монитор {port}"), format!("{}{mode}", edid.map_or(String::new(), |e| format!("{e}, "))));
        }
    }
    // A card lspci saw that has no DRM device: no driver drives it.
    for c in cards.iter_mut().filter(|c| c.vendor.is_empty()) {
        let bus = format!("sys/bus/pci/devices/0000:{}", c.name);
        c.vendor = root.line(&format!("{bus}/vendor")).unwrap_or_default();
        c.device = root.line(&format!("{bus}/device")).unwrap_or_default();
        if !names.iter().any(|n| root.path(&format!("sys/class/drm/{n}/device")).canonicalize().ok() == root.path(&bus).canonicalize().ok()) {
            s.row(format!("Карта {}", c.name), cx.red.line(&format!("{} — нет устройства DRM: драйвер её не ведёт", c.model)));
        }
    }
    if names.is_empty() {
        cx.gap("карты DRM", "в /sys/class/drm нет ни одной карты");
    }
    cx.facts.cards = cards;
}

fn nvidia(cx: &mut Ctx<'_>, s: &mut Section) {
    let root = cx.host.root().clone();
    let loaded = root.line("proc/driver/nvidia/version").map(|l| cx.red.line(&l));
    s.row("Драйвер NVIDIA загружен", loaded.clone().unwrap_or_else(|| "нет".into()));
    cx.facts.nvidia_loaded = loaded;
    let modeset = root.line("sys/module/nvidia_drm/parameters/modeset");
    if let Some(m) = &modeset {
        s.row("nvidia_drm.modeset", m.clone());
        cx.facts.nvidia_modeset = Some(m == "Y");
    }
    if let Some(f) = root.line("sys/module/nvidia_drm/parameters/fbdev") {
        s.row("nvidia_drm.fbdev", f);
    }
    match root.text("var/lib/dpkg/status") {
        Some(status) => {
            let pk = installed(&status, NVIDIA_PACKAGES);
            s.row("Пакеты NVIDIA", if pk.is_empty() { "не установлены".into() } else { pk.join(", ") });
            cx.facts.nvidia_packages = Some(pk);
        }
        None => cx.gap("пакеты NVIDIA", "нет базы dpkg (/var/lib/dpkg/status): не Debian/Ubuntu"),
    }
    match cx.host.run("modinfo", &["-F", "version", "nvidia"]) {
        crate::host::Ran::Out(v) => {
            s.row("Модуль nvidia для этого ядра", format!("есть, версия {}", v.trim()));
            cx.facts.nvidia_module_built = Some(true);
            cx.facts.nvidia_version = cx.facts.nvidia_loaded.as_deref().and_then(version).or_else(|| version(&v));
        }
        crate::host::Ran::Failed(..) => {
            s.row("Модуль nvidia для этого ядра", "нет (modinfo его не нашёл)");
            cx.facts.nvidia_module_built = Some(false);
        }
        other => {
            let why = other.why("modinfo");
            cx.gap("модуль nvidia для ядра", why);
        }
    }
    let blacklisted = ["etc/modprobe.d", "lib/modprobe.d", "usr/lib/modprobe.d"].iter().any(|dir| {
        root.names(dir).iter().any(|f| root.text(&format!("{dir}/{f}")).is_some_and(|t| t.lines().any(|l| l.trim() == "blacklist nouveau")))
    });
    cx.facts.nouveau_blacklisted |= blacklisted;
    s.row("nouveau в чёрном списке", if cx.facts.nouveau_blacklisted { "да" } else { "нет" });
}

/// What NovaOS needs of NVIDIA's driver besides the module: the EGL
/// platform for Wayland, sleep that keeps video memory, a version new
/// enough (and whether Ubuntu offers a newer one).
fn nvidia_setup(cx: &mut Ctx<'_>, s: &mut Section) {
    let root = cx.host.root().clone();
    if cx.facts.nvidia_version.is_none() {
        cx.facts.nvidia_version = cx.facts.nvidia_loaded.as_deref().and_then(version);
    }
    let driver = cx.facts.nvidia_loaded.is_some() || cx.facts.nvidia_packages.as_ref().is_some_and(|p| !p.is_empty());
    if !driver {
        return;
    }
    let egl = root.names("usr/share/egl/egl_external_platform.d").iter().any(|f| f.contains("nvidia_wayland"));
    s.row("EGL для Wayland (libnvidia-egl-wayland1)", if egl { "есть" } else { "нет" });
    cx.facts.nvidia_egl_wayland = Some(egl);
    // An enabled unit is a link there; its target lies under the root only on the machine itself.
    let enabled = SLEEP_UNITS.iter().all(|(unit, by)| std::fs::symlink_metadata(root.path(&format!("etc/systemd/system/{by}.wants/{unit}"))).is_ok());
    let preserve = match root.text("proc/driver/nvidia/params") {
        Some(p) => p.lines().any(|l| l.replace(' ', "") == "PreserveVideoMemoryAllocations:1"),
        None => ["etc/modprobe.d", "lib/modprobe.d", "usr/lib/modprobe.d"].iter().any(|dir| {
            root.names(dir).iter().any(|f| root.text(&format!("{dir}/{f}")).is_some_and(|t| t.lines().any(|l| {
                let l = l.trim();
                !l.starts_with('#') && l.contains("NVreg_PreserveVideoMemoryAllocations=1")
            })))
        }),
    };
    s.row("Сон NVIDIA", match (enabled, preserve) {
        (true, true) => "настроен (службы nvidia-suspend/resume/hibernate, память сохраняется)",
        (false, true) => "службы nvidia-suspend/resume/hibernate не включены",
        (true, false) => "видеопамять не сохраняется (NVreg_PreserveVideoMemoryAllocations)",
        (false, false) => "не настроен",
    });
    cx.facts.nvidia_sleep = Some(enabled && preserve);
    let Some(v) = cx.facts.nvidia_version.clone() else { return };
    s.row("Версия драйвера NVIDIA", v.iter().map(u32::to_string).collect::<Vec<_>>().join("."));
    if crate::verdict::nvidia_old(&v) {
        if let Some(list) = cx.run("драйверы NVIDIA в Ubuntu", "ubuntu-drivers", &["list"]) {
            cx.facts.nvidia_offered = offered(&list);
            s.row("Ubuntu предлагает", cx.facts.nvidia_offered.clone().unwrap_or_else(|| "ничего".into()));
        }
    }
}

/// Mesa's packages for Intel and AMD, as dpkg has them.
fn mesa(cx: &mut Ctx<'_>, s: &mut Section) {
    let Some(status) = cx.host.root().text("var/lib/dpkg/status") else { return };
    let there = installed(&status, MESA_PACKAGES);
    let missing: Vec<String> = MESA_PACKAGES.iter().filter(|p| !there.iter().any(|t| t.split(' ').next() == Some(**p))).map(|p| p.to_string()).collect();
    s.row("Mesa (EGL, GBM)", if missing.is_empty() { "стоит".into() } else { format!("нет пакетов: {}", missing.join(", ")) });
    cx.facts.mesa_missing = missing;
}

fn compositor(cx: &mut Ctx<'_>, s: &mut Section) {
    if let Some(d) = cx.facts.drawing.clone() {
        // Told by the compositor that asked (the check at login).
        s.row("NovaOS рисует через", cx.red.line(&format!("{} — {} ({})", d.driver, d.renderer, d.version)));
    } else {
        log(cx, s);
    }
    sync(cx, s);
}

fn log(cx: &mut Ctx<'_>, s: &mut Section) {
    let log = std::fs::read_to_string(cx.host.state().join("nova-comp.log")).unwrap_or_default();
    match drawing(&log) {
        Some(d) => {
            s.row("NovaOS рисует через", cx.red.line(&format!("{} — {} ({})", d.driver, d.renderer, d.version)));
            cx.facts.drawing = Some(Drawing { line: cx.red.line(&d.line), ..d });
        }
        None => cx.gap(
            "чем рисует NovaOS",
            "в журнале компоновщика нет строки «gpu: drawing with»: сеанс не на мониторе (вложенный, без экрана) или NovaOS старше этой проверки",
        ),
    }
}

fn sync(cx: &mut Ctx<'_>, s: &mut Section) {
    match cx.facts.explicit_sync {
        Some(on) => s.row("Explicit sync (linux-drm-syncobj)", if on { "поддерживается" } else { "эта версия NovaOS его не поддерживает" }),
        None => cx.gap("explicit sync", "отчёт запущен не из NovaOS: компоновщик не сообщил, поддерживает ли он linux-drm-syncobj"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compositors_line_says_driver_renderer_and_version() {
        let log = "\x1b[2m2026-11-14T16:23:13Z\x1b[0m \x1b[32m INFO\x1b[0m nova_comp::backend::udev::gpu_info: gpu: drawing with \x1b[3mdriver\x1b[0m=\"nvidia-drm\" \
                   gl_vendor=NVIDIA Corporation gl_renderer=NVIDIA GeForce GTX 1070/PCIe/SSE2 gl_version=OpenGL ES 3.2 NVIDIA 580.95.05\n";
        let d = drawing(log).expect("the line");
        assert_eq!((d.driver.as_str(), d.renderer.as_str(), d.version.as_str()), ("nvidia-drm", "NVIDIA GeForce GTX 1070/PCIe/SSE2",
            "OpenGL ES 3.2 NVIDIA 580.95.05"));
        assert!(!d.software());
        let cpu = drawing("gpu: drawing with driver=\"simpledrm\" gl_vendor=Mesa gl_renderer=llvmpipe (LLVM 20.1.2, 256 bits) gl_version=OpenGL ES 3.2 Mesa").unwrap();
        assert!(cpu.software());
        assert_eq!(drawing("nothing"), None);
    }

    #[test]
    fn modules_packages_and_vulkan_are_read() {
        assert_eq!(loaded("nvidia_drm 1 0 - Live\nsnd 1 0 - Live\nnouveau 2 0 - Live\n"), ["nvidia_drm", "nouveau"]);
        let status = "Package: nvidia-driver-580\nStatus: install ok installed\nVersion: 580.95.05-0ubuntu1\n\n\
                      Package: nvidia-dkms-570\nStatus: deinstall ok config-files\nVersion: 570\n\nPackage: vim\nStatus: install ok installed\nVersion: 9\n";
        assert_eq!(installed(status, NVIDIA_PACKAGES), ["nvidia-driver-580 580.95.05-0ubuntu1"], "removed and other packages are not");
        let vk = "\tdeviceName = NVIDIA GeForce GTX 1070\n\tdriverName = NVIDIA\n\tdriverInfo = 580.95.05\n\tdeviceName = llvmpipe\n\tdriverName = llvmpipe\n\tdriverInfo = Mesa\n";
        assert_eq!(vulkan_devices(vk), ["NVIDIA GeForce GTX 1070 — NVIDIA (580.95.05)", "llvmpipe — llvmpipe (Mesa)"]);
    }

    #[test]
    fn versions_and_the_driver_ubuntu_offers() {
        let proc = "NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  560.35.03  Release Build  (dvs-builder@U16-I3-B03-4-3)  Fri Aug 16 2024";
        assert_eq!(version(proc), Some(vec![560, 35, 3]));
        assert_eq!(version("470.256.02\n"), Some(vec![470, 256, 2]));
        assert_eq!(version("NVRM version: x86_64 1.2"), None, "no driver's number");
        let list = "nvidia-driver-470, (kernel modules provided by linux-modules-nvidia-470-generic)\n\
                    nvidia-driver-580-server, (kernel modules provided by linux-modules-nvidia-580-server-generic)\n\
                    nvidia-driver-580, (kernel modules provided by linux-modules-nvidia-580-generic)\nnvidia-driver-580-open\n";
        assert_eq!(offered(list).as_deref(), Some("nvidia-driver-580"));
        assert_eq!(offered("nothing here"), None);
    }

    #[test]
    fn the_monitor_is_named_from_its_edid() {
        let mut edid = vec![0u8; 128];
        edid[72..77].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
        edid[77..90].copy_from_slice(b"U28E590\n     ");
        assert_eq!(edid_name(&edid).as_deref(), Some("U28E590"));
        assert_eq!(edid_name(&[0; 10]), None);
    }
}
