// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A real monitor stood in by the headless backend's virtual ones, to see
//! what Settings → Мониторы says about it without plugging it in:
//! `NOVA_HEADLESS_EDID` names a file with its EDID
//! (`/sys/class/drm/card1-HDMI-A-1/edid`), `NOVA_HEADLESS_DRIVER` the GPU
//! driver to take it as on (`amdgpu`). The virtual monitors then carry its
//! identity, sit on an HDMI cable from that driver, and their modes are
//! its 4:2:0 ones at their CTA-861 clocks. Read
//! once, at the first virtual monitor; unset, nothing changes.

use super::{edid::Identity, link::Wire, modes::Offered};
use std::sync::OnceLock;

/// The monitor stood in, and its cable.
#[derive(Debug, Clone)]
pub struct StandIn {
    pub identity: Identity,
    pub wire: Wire,
}

/// The stand-in the environment names, if any.
pub fn get() -> Option<&'static StandIn> {
    static ONE: OnceLock<Option<StandIn>> = OnceLock::new();
    ONE.get_or_init(|| {
        let path = std::env::var_os("NOVA_HEADLESS_EDID")?;
        let bytes = std::fs::read(&path).inspect_err(|err| tracing::warn!(?path, %err, "cannot read the stand-in EDID")).ok()?;
        let identity = super::edid::parse(&bytes).or_else(|| {
            tracing::warn!(?path, "the stand-in EDID is not one");
            None
        })?;
        Some(StandIn { identity, wire: Wire { hdmi: true, driver: std::env::var("NOVA_HEADLESS_DRIVER").unwrap_or_default() } })
    })
    .as_ref()
}

/// The pixel clock CTA-861 gives a 4K mode, kHz; 0 for others.
fn cta_clock_khz(size: (u16, u16), hz: u32) -> u32 {
    match (size, hz) {
        ((3840 | 4096, 2160), 0..=30) => 297_000,
        ((3840 | 4096, 2160), 31..=60) => 594_000,
        ((3840 | 4096, 2160), 61..=120) => 1_188_000,
        _ => 0,
    }
}

impl StandIn {
    /// A virtual monitor's modes with their clocks, and the monitor's own
    /// 4:2:0 modes of that size the list lacks.
    pub fn modes(&self, mut list: Vec<Offered>) -> Vec<Offered> {
        let hz = |m: &Offered| (m.refresh_mhz as f64 / 1000.0).round() as u32;
        let link = &self.identity.link;
        let Some(native) = list.first().map(|m| m.size) else { return list };
        for &(size, rate) in link.y420_also.iter().chain(&link.y420_only) {
            if size == native && !list.iter().any(|m| m.size == size && hz(m) == rate) {
                list.push(Offered { size, refresh_mhz: rate * 1000, preferred: false, clock_khz: 0 });
            }
        }
        for m in &mut list {
            // 144 Hz has no CTA timing: its clock stays unknown.
            m.clock_khz = cta_clock_khz(m.size, hz(m));
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outputs::link::Sink;

    #[test]
    fn a_4k_virtual_monitor_gains_the_g8s_120_hz_at_its_clock() {
        let g8 = StandIn { identity: Identity { link: Sink { y420_also: vec![((3840, 2160), 60), ((3840, 2160), 120)], ..Default::default() }, ..Default::default() }, wire: Wire::of("HDMI-A-1", "amdgpu") };
        let o = |w, h, hz: u32| Offered { size: (w, h), refresh_mhz: hz * 1000, preferred: false, clock_khz: 0 };
        let list = g8.modes(vec![o(3840, 2160, 60), o(3840, 2160, 144), o(1920, 1080, 60)]);
        let got: Vec<(u32, u32)> = list.iter().map(|m| (m.refresh_mhz / 1000, m.clock_khz)).collect();
        assert_eq!(got, vec![(60, 594_000), (144, 0), (60, 0), (120, 1_188_000)]);
    }
}
