// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The graphics processor from its DRM device (`/sys/class/drm/card*/device`):
//! how busy it is, its memory and its clock. amdgpu says all of it; other
//! drivers say less, and what they do not say is `None`. A virtual one
//! (VMware, VirtualBox, QEMU) says nothing of that: the host draws for it.

use crate::fs::Root;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gpu {
    /// «Radeon», «Intel», «NVIDIA», «VMware SVGA»: by the PCI vendor.
    pub vendor: String,
    /// A virtual machine's adapter: its load, clock and heat are the
    /// host's, and the guest is told none of them.
    pub hosted: bool,
    /// Share of time busy, 0..=1.
    pub busy: Option<f32>,
    /// Its own memory, bytes (an integrated one's carve-out).
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    /// System memory it maps (GTT).
    pub gtt_used: Option<u64>,
    pub gtt_total: Option<u64>,
    /// The shader clock now and the highest step, MHz.
    pub clock: Option<u32>,
    pub clock_max: Option<u32>,
}

/// `pp_dpm_sclk`: `0: 600Mhz\n1: 700Mhz\n2: 2200Mhz *` — the current step
/// wears the star.
pub fn parse_steps(text: &str) -> (Option<u32>, Option<u32>) {
    let mhz = |l: &str| l.split_whitespace().nth(1)?.to_ascii_lowercase().trim_end_matches("mhz").parse::<u32>().ok();
    let now = text.lines().find(|l| l.trim_end().ends_with('*')).and_then(mhz);
    let max = text.lines().filter_map(mhz).max();
    (now, max)
}

/// The name by PCI vendor and device, and whether a host draws for it.
fn vendor(id: &str, device: &str) -> (&'static str, bool) {
    match (id, device) {
        ("0x1002", _) => ("Radeon", false),
        ("0x8086", _) => ("Intel", false),
        ("0x10de", _) => ("NVIDIA", false),
        ("0x15ad", _) => ("VMware SVGA", true),
        ("0x80ee", _) => ("VirtualBox", true),
        ("0x1414", _) => ("Hyper-V", true),
        // Red Hat's: virtio-gpu (0x1050) and QXL (0x0100) under QEMU.
        ("0x1af4", _) => ("virtio-gpu", true),
        ("0x1b36", "0x0100") => ("QXL", true),
        // QEMU's standard VGA (bochs-drm).
        ("0x1234", _) => ("QEMU VGA", true),
        _ => ("Графика", false),
    }
}

pub fn read(root: &Root) -> Option<Gpu> {
    // The first card with a device (render nodes and connectors, `card1-HDMI-A-1`, are not cards).
    let is_card = |n: &String| n.starts_with("card") && !n.contains('-') && root.path(&format!("sys/class/drm/{n}/device/vendor")).exists();
    let card = root.names("sys/class/drm").into_iter().find(is_card)?;
    let dev = format!("sys/class/drm/{card}/device");
    let num = |f: &str| root.number::<u64>(&format!("{dev}/{f}"));
    let (clock, clock_max) = root.text(&format!("{dev}/pp_dpm_sclk")).map_or((None, None), |t| parse_steps(&t));
    let id = |f: &str| root.line(&format!("{dev}/{f}")).unwrap_or_default();
    let (name, hosted) = vendor(&id("vendor"), &id("device"));
    Some(Gpu {
        vendor: name.to_string(),
        hosted,
        busy: num("gpu_busy_percent").map(|p| (p as f32 / 100.0).clamp(0.0, 1.0)),
        vram_used: num("mem_info_vram_used"),
        vram_total: num("mem_info_vram_total"),
        gtt_used: num("mem_info_gtt_used"),
        gtt_total: num("mem_info_gtt_total"),
        clock,
        clock_max,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::fake::Fake;

    #[test]
    fn current_step_wears_the_star() {
        assert_eq!(parse_steps("0: 600Mhz\n1: 700Mhz\n2: 2200Mhz *\n"), (Some(2200), Some(2200)));
        assert_eq!(parse_steps("0: 600Mhz *\n1: 2200Mhz\n"), (Some(600), Some(2200)));
    }

    #[test]
    fn reads_the_first_card_with_a_device() {
        let f = Fake::new("gpu");
        f.file("sys/class/drm/card1-HDMI-A-1/status", "connected\n")
            .file("sys/class/drm/card1/device/vendor", "0x1002\n")
            .file("sys/class/drm/card1/device/gpu_busy_percent", "12\n")
            .file("sys/class/drm/card1/device/mem_info_vram_used", "1433440256\n")
            .file("sys/class/drm/card1/device/mem_info_vram_total", "2147483648\n")
            .file("sys/class/drm/renderD128/x", "");
        let g = read(&f.root()).expect("a card");
        assert_eq!(g.vendor, "Radeon");
        assert_eq!(g.busy, Some(0.12));
        assert_eq!(g.vram_total, Some(2147483648));
        assert_eq!(g.clock, None, "no pp_dpm_sclk: no clock");
        assert!(!g.hosted);
    }

    #[test]
    fn a_virtual_machines_adapter_is_named_and_hosted() {
        let f = Fake::new("gpu-vm");
        f.file("sys/class/drm/card0/device/vendor", "0x15ad\n").file("sys/class/drm/card0/device/device", "0x0405\n");
        let g = read(&f.root()).expect("a card");
        assert_eq!((g.vendor.as_str(), g.hosted, g.busy), ("VMware SVGA", true, None));
        assert_eq!(vendor("0x1af4", "0x1050"), ("virtio-gpu", true));
        assert_eq!(vendor("0x1b36", "0x0100"), ("QXL", true));
        assert_eq!(vendor("0x1b36", "0x000d"), ("Графика", false), "Red Hat's other devices are no adapter of ours");
    }
}
