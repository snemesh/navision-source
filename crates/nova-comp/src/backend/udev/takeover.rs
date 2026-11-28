// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the monitors pass from the compositor before us to us, and from us
//! to the next one at a restart (docs/adr/0001-screen-stays-on-restart.md).
//!
//! [`KeepMode`], on by default ([`enabled`]), takes a monitor as it is when
//! its CRTC already runs the mode its settings want — the first commit is
//! then a page flip, not a modeset, and the monitor keeps its signal. At a
//! restart on a seat `nova-hold` holds (`NOVA_HOLD_SEAT`), it leaves the GPU
//! as it is: the holder keeps our last frame on screen and the console out
//! until the next compositor flips its own. [`Modeset`] is what NovaOS did
//! before: every CRTC off as the GPU opens, each monitor lit in the mode of
//! its settings, the screen dark as we leave — keep-mode switched off, and
//! the way back from anything keep-mode cannot read or the GPU refuses.

use smithay::{
    backend::drm::DrmDeviceFd,
    reexports::drm::control::{
        atomic::AtomicModeReq, connector, crtc, property, AtomicCommitFlags, Device, Mode, RawResourceHandle, ResourceHandle,
    },
};

/// Keep-mode is on unless turned off: `NOVA_KEEP_MODE=0`, or the file
/// `~/.config/nova/keep-mode-off` (`NOVA_KEEP_MODE=1` turns it on despite
/// the file). Read as the GPU opens and again as a restart leaves, so it
/// can be turned off without leaving the session; `nova-hold` reads the same.
pub fn enabled() -> bool {
    decide(std::env::var("NOVA_KEEP_MODE").ok().as_deref(), || nova_paths::xdg::config_home().join("nova").join("keep-mode-off").exists())
}

/// The variable says, if it is `1` or `0`; else it is on unless the
/// switch-off file is there.
fn decide(var: Option<&str>, off_file: impl FnOnce() -> bool) -> bool {
    match var {
        Some("1") => true,
        Some("0") => false,
        _ => !off_file(),
    }
}

/// How the monitors are taken and left.
pub(super) trait Takeover {
    /// Turn every CRTC off as the GPU opens (`DrmDevice::new`).
    fn reset_on_open(&self) -> bool;

    /// Before the first scan: the CRTC each monitor is lit on — the one
    /// that drives it now, kept as it is if it runs the mode its settings
    /// want first (`wishes`). The other lit CRTCs are turned off. An error: the GPU's
    /// state is unknown, and the caller resets it all.
    fn adopt(&self, fd: &DrmDeviceFd, wishes: &[(connector::Handle, Option<Mode>)]) -> Result<Vec<(connector::Handle, crtc::Handle)>, String>;

    /// A restart ends: whether to leave the GPU as it is — lit, ours,
    /// with our last frame — for the seat's holder to hand over. Then
    /// nothing of ours may tear it down on the way out.
    fn leave(&self) -> bool;
}

/// The way of [`enabled`].
pub(super) fn chosen() -> Box<dyn Takeover> {
    if enabled() {
        Box::new(KeepMode)
    } else {
        Box::new(Modeset)
    }
}

/// Every monitor gets a modeset; the screen goes dark between compositors.
pub(super) struct Modeset;

impl Takeover for Modeset {
    fn reset_on_open(&self) -> bool {
        true
    }

    fn adopt(&self, _: &DrmDeviceFd, _: &[(connector::Handle, Option<Mode>)]) -> Result<Vec<(connector::Handle, crtc::Handle)>, String> {
        Ok(Vec::new())
    }

    fn leave(&self) -> bool {
        false
    }
}

/// A monitor already in the right mode keeps it; our last frame stays.
pub(super) struct KeepMode;

impl Takeover for KeepMode {
    fn reset_on_open(&self) -> bool {
        false
    }

    fn adopt(&self, fd: &DrmDeviceFd, wishes: &[(connector::Handle, Option<Mode>)]) -> Result<Vec<(connector::Handle, crtc::Handle)>, String> {
        let mut kept: Vec<(connector::Handle, crtc::Handle)> = Vec::new();
        for &(conn, wish) in wishes {
            let taken: Vec<crtc::Handle> = kept.iter().map(|k| k.1).collect();
            let lit = lit_on(fd, conn);
            let want = wish.map(Timing::of);
            match choose(lit, want, &taken) {
                Choice::Keep(crtc) => {
                    tracing::info!(connector = ?conn, ?crtc, mode = %want.map(|t| t.label()).unwrap_or_default(), "keep-mode: the monitor is kept as it is, no modeset");
                    kept.push((conn, crtc));
                }
                Choice::Modeset(why) => {
                    let now = lit.map(|l| l.timing.label()).unwrap_or_default();
                    tracing::info!(connector = ?conn, why = why.say(), now = %now, want = %want.map(|t| t.label()).unwrap_or_default(), "keep-mode: the monitor gets a modeset");
                    // On the CRTC that drives it now: turned off first, it
                    // would take one modeset more.
                    if let Some(l) = lit.filter(|l| !taken.contains(&l.crtc)) {
                        kept.push((conn, l.crtc));
                    }
                }
            }
        }
        let ours: Vec<crtc::Handle> = kept.iter().map(|k| k.1).collect();
        let off = turn_off_others(fd, &ours)?;
        if off > 0 {
            tracing::info!(crtcs = off, "keep-mode: turned off what another program left lit");
        }
        Ok(kept)
    }

    fn leave(&self) -> bool {
        held(std::env::var("NOVA_HOLD_SEAT").ok().as_deref())
    }
}

/// `nova-hold` serves this compositor's seat (`NOVA_HOLD_SEAT=1`): without
/// it, logind takes the GPU and restores the console as we go, whatever we
/// leave.
fn held(var: Option<&str>) -> bool {
    var == Some("1")
}

/// A mode by what the monitor sees of it: its timings, not its name or
/// whether the connector calls it preferred — what the kernel compares to
/// decide on a modeset (`drm_mode_equal`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Timing {
    pub clock: u32,
    pub h: (u16, u16, u16, u16, u16),
    pub v: (u16, u16, u16, u16, u16),
    pub flags: u32,
}

impl Timing {
    pub fn of(mode: Mode) -> Self {
        let (hd, vd) = mode.size();
        let (hs, he, ht) = mode.hsync();
        let (vs, ve, vt) = mode.vsync();
        Self { clock: mode.clock(), h: (hd, hs, he, ht, mode.hskew()), v: (vd, vs, ve, vt, mode.vscan()), flags: mode.flags().bits() }
    }

    /// `3840x2160@120.00`, for the log.
    pub fn label(&self) -> String {
        let total = u64::from(self.h.3) * u64::from(self.v.3);
        let hz = if total == 0 { 0.0 } else { f64::from(self.clock) * 1000.0 / total as f64 };
        format!("{}x{}@{hz:.2}", self.h.0, self.v.0)
    }
}

/// What a connector's CRTC runs now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lit<C> {
    pub crtc: C,
    pub timing: Timing,
    /// The CRTC is on (`ACTIVE`): one that is off needs a modeset anyway.
    pub active: bool,
}

/// Why a monitor gets a modeset after all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// No CRTC drives the connector now.
    Dark,
    /// Its CRTC is off.
    Off,
    /// The settings want another mode first.
    OtherMode,
    /// The monitor offers no mode we know of.
    NoWish,
    /// Another monitor keeps that CRTC.
    Taken,
}

impl Why {
    fn say(self) -> &'static str {
        match self {
            Why::Dark => "nothing drives it now",
            Why::Off => "its CRTC is off",
            Why::OtherMode => "its settings want another mode",
            Why::NoWish => "no mode to want",
            Why::Taken => "its CRTC drives another monitor",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice<C> {
    /// Light it on this CRTC in the mode it runs: no modeset.
    Keep(C),
    Modeset(Why),
}

/// Whether a monitor is kept as `lit` shows it: on, in the mode its
/// settings want first (`wish`), on a CRTC no other monitor keeps.
pub(super) fn choose<C: Copy + PartialEq>(lit: Option<Lit<C>>, wish: Option<Timing>, taken: &[C]) -> Choice<C> {
    let Some(lit) = lit else { return Choice::Modeset(Why::Dark) };
    let Some(wish) = wish else { return Choice::Modeset(Why::NoWish) };
    if !lit.active {
        Choice::Modeset(Why::Off)
    } else if taken.contains(&lit.crtc) {
        Choice::Modeset(Why::Taken)
    } else if lit.timing != wish {
        Choice::Modeset(Why::OtherMode)
    } else {
        Choice::Keep(lit.crtc)
    }
}

/// The CRTC that drives `conn` now, its mode and whether it is on.
fn lit_on(fd: &DrmDeviceFd, conn: connector::Handle) -> Option<Lit<crtc::Handle>> {
    let crtc = crtc_of(fd, conn)?;
    let info = fd.get_crtc(crtc).ok()?;
    let mode = info.mode()?;
    let active = prop_value(fd, crtc, "ACTIVE").is_none_or(|v| v != 0);
    Some(Lit { crtc, timing: Timing::of(mode), active })
}

/// By its atomic `CRTC_ID`, else by its encoder (a file without the atomic
/// capability does not see `CRTC_ID`).
fn crtc_of(fd: &DrmDeviceFd, conn: connector::Handle) -> Option<crtc::Handle> {
    if let Some(raw) = prop_value(fd, conn, "CRTC_ID") {
        let res = fd.resource_handles().ok()?;
        return res.crtcs().iter().copied().find(|c| u64::from(u32::from(RawResourceHandle::from(*c))) == raw);
    }
    let encoder = fd.get_connector(conn, false).ok()?.current_encoder()?;
    fd.get_encoder(encoder).ok()?.crtc()
}

/// The value and handle of property `name` of `handle`.
pub(super) fn prop<H: ResourceHandle + Copy>(fd: &DrmDeviceFd, handle: H, name: &str) -> Option<(property::Handle, u64)> {
    let props = fd.get_properties(handle).ok()?;
    let (ids, values) = props.as_props_and_values();
    ids.iter().zip(values).find_map(|(id, value)| {
        let info = fd.get_property(*id).ok()?;
        (info.name().to_bytes() == name.as_bytes()).then_some((*id, *value))
    })
}

fn prop_value<H: ResourceHandle + Copy>(fd: &DrmDeviceFd, handle: H, name: &str) -> Option<u64> {
    prop(fd, handle, name).map(|p| p.1)
}

/// Turn off every lit CRTC but `ours`, with its connectors and planes, in
/// one commit — what `DrmDevice::new` would have done to them. The number
/// turned off.
fn turn_off_others(fd: &DrmDeviceFd, ours: &[crtc::Handle]) -> Result<usize, String> {
    let res = fd.resource_handles().map_err(|e| format!("drm resources: {e}"))?;
    let others: Vec<crtc::Handle> = res
        .crtcs()
        .iter()
        .copied()
        .filter(|c| !ours.contains(c))
        .filter(|c| fd.get_crtc(*c).is_ok_and(|i| i.mode().is_some()) || prop_value(fd, *c, "ACTIVE").is_some_and(|v| v != 0))
        .collect();
    if others.is_empty() {
        return Ok(0);
    }
    let raw = |c: crtc::Handle| u64::from(u32::from(RawResourceHandle::from(c)));
    let mut req = AtomicModeReq::new();
    let mut set = |object: RawResourceHandle, p: Option<(property::Handle, u64)>, name: &str| -> Result<(), String> {
        let (id, _) = p.ok_or_else(|| format!("no property {name} on object {}", u32::from(object)))?;
        req.add_raw_property(object, id, 0);
        Ok(())
    };
    for &c in &others {
        set(c.into(), prop(fd, c, "ACTIVE"), "ACTIVE")?;
        set(c.into(), prop(fd, c, "MODE_ID"), "MODE_ID")?;
    }
    for &conn in res.connectors() {
        if let Some(p) = prop(fd, conn, "CRTC_ID").filter(|p| others.iter().any(|c| raw(*c) == p.1)) {
            set(conn.into(), Some(p), "CRTC_ID")?;
        }
    }
    let planes = fd.plane_handles().map_err(|e| format!("drm planes: {e}"))?;
    for &plane in &planes {
        if let Some(p) = prop(fd, plane, "CRTC_ID").filter(|p| others.iter().any(|c| raw(*c) == p.1)) {
            set(plane.into(), Some(p), "CRTC_ID")?;
            set(plane.into(), prop(fd, plane, "FB_ID"), "FB_ID")?;
        }
    }
    fd.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, req).map_err(|e| format!("turning off the other CRTCs: {e}"))?;
    Ok(others.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(w: u16, h: u16, clock: u32) -> Timing {
        Timing { clock, h: (w, w + 48, w + 80, w + 160, 0), v: (h, h + 3, h + 8, h + 60, 0), flags: 0b101 }
    }

    const QHD_120: (u16, u16, u32) = (2560, 1440, 497_750);
    const UHD_60: (u16, u16, u32) = (3840, 2160, 594_000);

    fn lit(crtc: u32, t: Timing) -> Option<Lit<u32>> {
        Some(Lit { crtc, timing: t, active: true })
    }

    #[test]
    fn the_mode_the_settings_want_is_kept_on_its_crtc() {
        let t = timing(QHD_120.0, QHD_120.1, QHD_120.2);
        assert_eq!(choose(lit(79, t), Some(t), &[]), Choice::Keep(79));
    }

    #[test]
    fn another_mode_gets_a_modeset() {
        // fbcon left the panel's native 4K@60; the settings want 1440p@120.
        let console = timing(UHD_60.0, UHD_60.1, UHD_60.2);
        let wish = timing(QHD_120.0, QHD_120.1, QHD_120.2);
        assert_eq!(choose(lit(79, console), Some(wish), &[]), Choice::Modeset(Why::OtherMode));
    }

    #[test]
    fn the_same_size_at_another_rate_is_another_mode() {
        let at_60 = timing(2560, 1440, 241_500);
        let at_120 = timing(2560, 1440, 497_750);
        assert_eq!(choose(lit(79, at_60), Some(at_120), &[]), Choice::Modeset(Why::OtherMode));
        let mut interlaced = at_120;
        interlaced.flags |= 0x10;
        assert_eq!(choose(lit(79, interlaced), Some(at_120), &[]), Choice::Modeset(Why::OtherMode), "flags count too");
    }

    #[test]
    fn dark_off_or_taken_crtcs_are_not_kept() {
        let t = timing(QHD_120.0, QHD_120.1, QHD_120.2);
        assert_eq!(choose(None::<Lit<u32>>, Some(t), &[]), Choice::Modeset(Why::Dark));
        assert_eq!(choose(Some(Lit { crtc: 79, timing: t, active: false }), Some(t), &[]), Choice::Modeset(Why::Off));
        assert_eq!(choose(lit(79, t), Some(t), &[79]), Choice::Modeset(Why::Taken), "two monitors never share a CRTC");
        assert_eq!(choose(lit(79, t), None, &[]), Choice::Modeset(Why::NoWish));
    }

    #[test]
    fn the_gpu_is_left_only_on_a_held_seat() {
        assert!(held(Some("1")));
        assert!(!held(None), "logind's seat: it restores the console anyway");
        assert!(!held(Some("0")));
    }

    #[test]
    fn a_mode_is_labelled_by_size_and_rate() {
        let t = Timing { clock: 1_188_000, h: (3840, 4016, 4104, 4400, 0), v: (2160, 2168, 2178, 2250, 0), flags: 5 };
        assert_eq!(t.label(), "3840x2160@120.00");
    }

    #[test]
    fn on_by_default_and_turned_off_by_the_file_or_the_variable() {
        assert!(decide(None, || false), "on unless turned off");
        assert!(!decide(None, || true), "keep-mode-off turns it off");
        assert!(!decide(Some("0"), || false));
        assert!(decide(Some("1"), || true), "1 turns it on for one run despite the file");
        assert!(decide(Some("yes"), || false), "anything else leaves it to the file");
    }

    /// What keep-mode would do on this computer's GPU now (reads only):
    /// `cargo test -p nova-comp keep_mode_here -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn keep_mode_here() {
        use smithay::{backend::drm::DrmDeviceFd, utils::DeviceFd};
        let file = std::fs::OpenOptions::new().read(true).write(true).open("/dev/dri/card1").expect("card1");
        let fd = DrmDeviceFd::new(DeviceFd::from(std::os::fd::OwnedFd::from(file)));
        let res = fd.resource_handles().expect("resources");
        for atomic in [false, true] {
            // As DrmDevice::new sets it on the compositor's own file.
            let _ = smithay::reexports::drm::Device::set_client_capability(&fd, smithay::reexports::drm::ClientCapability::Atomic, atomic);
            for &conn in res.connectors() {
                println!("atomic {atomic}: {conn:?}: {:?}", lit_on(&fd, conn));
            }
        }
    }
}
