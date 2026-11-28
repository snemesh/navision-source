// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the probes learned, typed: the rules of [`crate::verdict`] read
//! these, never the report's text. `None` is «not read», never «fine».

/// A graphics card on the PCI bus (or a virtual one).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Card {
    /// `card1`.
    pub name: String,
    /// PCI vendor and device, `0x10de`, `0x1b81`.
    pub vendor: String,
    pub device: String,
    /// «NVIDIA GeForce GTX 1070» from `lspci`, else the ids.
    pub model: String,
    /// The kernel driver bound to it (`nvidia`, `nouveau`, `amdgpu`,
    /// `simpledrm`); `None`: none is.
    pub driver: Option<String>,
    /// The firmware showed the boot screen on it.
    pub boot_vga: bool,
}

impl Card {
    pub fn nvidia(&self) -> bool {
        self.vendor == "0x10de"
    }

    /// Intel's or AMD's: Mesa drives it.
    pub fn mesa(&self) -> bool {
        matches!(self.vendor.as_str(), "0x8086" | "0x1002")
    }
}

/// What the compositor said it draws with (its log, `gpu: drawing with`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing {
    pub driver: String,
    pub renderer: String,
    pub version: String,
    /// The line as read (redacted).
    pub line: String,
}

impl Drawing {
    /// Mesa draws on the processor.
    pub fn software(&self) -> bool {
        let r = self.renderer.to_ascii_lowercase();
        ["llvmpipe", "softpipe", "swrast", "lavapipe"].iter().any(|s| r.contains(s))
    }
}

/// Pressure stall information: share of time some (or all) tasks waited,
/// percent over the last minute.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pressure {
    pub some60: f32,
    pub full60: f32,
}

/// Space on one filesystem.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Space {
    pub mount: String,
    pub total: u64,
    pub free: u64,
}

/// A drive's health as udisks2 says it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DriveHealth {
    pub name: String,
    pub failing: bool,
    pub warnings: Vec<String>,
    pub bad_sectors: Option<u64>,
}

/// Lines of the kernel's journal of this boot, sorted by what they are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KernelEvents {
    /// The kernel's journal could be read.
    pub read: bool,
    pub gpu: Vec<String>,
    pub disk: Vec<String>,
    pub oom: Vec<String>,
    /// Machine checks, PCIe AER, firmware bugs.
    pub hardware: Vec<String>,
    pub thermal: Vec<String>,
    /// The NVIDIA module refused (taint, signature, version mismatch).
    pub nvidia_load: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub virtual_machine: Option<String>,
    pub cards: Vec<Card>,
    /// Graphics modules loaded (`/proc/modules`).
    pub modules: Vec<String>,
    /// The loaded NVIDIA module's version (`/proc/driver/nvidia/version`).
    pub nvidia_loaded: Option<String>,
    /// `nvidia_drm.modeset`.
    pub nvidia_modeset: Option<bool>,
    /// NVIDIA driver packages installed (`dpkg`); `None`: not asked.
    pub nvidia_packages: Option<Vec<String>>,
    /// An NVIDIA module exists for the running kernel (`modinfo nvidia`).
    pub nvidia_module_built: Option<bool>,
    /// The NVIDIA driver's version, loaded or built for this kernel:
    /// `580.95.05` is `[580, 95, 5]`.
    pub nvidia_version: Option<Vec<u32>>,
    /// NVIDIA's EGL platform for Wayland (`libnvidia-egl-wayland1`) is
    /// there: without it programs fall back to the CPU on NVIDIA's driver.
    pub nvidia_egl_wayland: Option<bool>,
    /// NVIDIA's sleep is set up: `nvidia-suspend/resume/hibernate` enabled
    /// and video memory kept (`NVreg_PreserveVideoMemoryAllocations=1`).
    pub nvidia_sleep: Option<bool>,
    /// The newest NVIDIA driver `ubuntu-drivers list` offers
    /// (`nvidia-driver-580`); asked only when the one there is old.
    pub nvidia_offered: Option<String>,
    /// Mesa's packages EGL and GBM need on Intel and AMD that are not installed.
    pub mesa_missing: Vec<String>,
    /// `nouveau` is blacklisted in `/etc/modprobe.d` or the command line.
    pub nouveau_blacklisted: bool,
    pub secure_boot: Option<bool>,
    /// `nomodeset` on the kernel's command line.
    pub nomodeset: bool,
    pub drawing: Option<Drawing>,
    /// The running compositor takes explicit sync (`linux-drm-syncobj`):
    /// told by the compositor that started the report.
    pub explicit_sync: Option<bool>,
    pub mem_total: u64,
    pub mem_available: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub cpu_pressure: Option<Pressure>,
    pub mem_pressure: Option<Pressure>,
    pub io_pressure: Option<Pressure>,
    pub threads: usize,
    pub load1: Option<f32>,
    /// The busiest programs now: name and share of the whole processor.
    pub busiest: Vec<(String, f32)>,
    pub cpu_celsius: Option<f32>,
    /// Times the processor's cores slowed for heat since boot (Intel).
    pub throttled: Option<u64>,
    pub spaces: Vec<Space>,
    /// `None`: udisks2 not asked or did not answer.
    pub drives: Option<Vec<DriveHealth>>,
    pub kernel: KernelEvents,
    /// Programs that crashed in the last week (`coredumpctl`), by name.
    pub crashes: Vec<String>,
    pub failed_units: Vec<String>,
    /// Panics and crash lines in NovaOS's own logs.
    pub nova_panics: Vec<String>,
}
