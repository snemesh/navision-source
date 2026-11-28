// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether the GPU is a virtual machine's (VMware, VirtualBox, QEMU,
//! Hyper-V), and so whether glass blurs. Such a GPU runs every draw through
//! its host, and the textures a blur makes each frame are made there too:
//! under VMware the dock's glass stalled the compositor for up to 484 ms as
//! it grew (`docs/MONITOR.md`, «В виртуальной машине»; KWin likewise turns
//! its blur off where the GPU cannot carry it). Glass there is plain unless
//! the person asks for the blur (`glass.blur_in_vm` in `settings.json`).

//! So does a GL that draws on the CPU behind a real card's driver (Mesa's
//! llvmpipe when the card's own userspace driver is missing: NVIDIA
//! without its EGL libraries, an Intel or AMD card without Mesa's driver):
//! the DRM driver's name says nothing of it, the GL renderer's does
//! ([`drawn_by`]).

use nova_paint::{PlateStyle, Prim};
use std::{
    borrow::Cow,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};

/// DRM drivers of virtual GPUs, by the name the kernel gives them.
const VIRTUAL: [&str; 7] = ["vmwgfx", "virtio_gpu", "qxl", "vboxvideo", "bochs", "hyperv_drm", "cirrus-qemu"];

/// DRM drivers of the firmware's frame buffer: a monitor without a GPU
/// driver, drawn in software.
const FIRMWARE: [&str; 4] = ["simpledrm", "efidrm", "vesadrm", "ofdrm"];

/// A GPU whose drawing is too slow for the blur.
fn weak(driver: &str) -> Option<&'static str> {
    VIRTUAL.iter().chain(FIRMWARE.iter()).find(|v| **v == driver).copied()
}

/// Whether `driver` is the firmware's frame buffer: no GPU driver loaded,
/// everything drawn on the CPU.
pub fn is_firmware_display(driver: &str) -> bool {
    FIRMWARE.contains(&driver)
}

/// Mesa's renderers that draw on the CPU, as `GL_RENDERER` names them.
const SOFTWARE: [&str; 4] = ["llvmpipe", "softpipe", "swrast", "lavapipe"];

/// Whether the GL renderer `name` (`GL_RENDERER`) draws on the CPU.
pub fn is_software_renderer(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SOFTWARE.iter().any(|s| name.contains(s))
}

/// This process draws on the CPU ([`drawn_by`]).
static SOFTWARE_GL: AtomicBool = AtomicBool::new(false);

/// The compositor made its GL context on a monitor's GPU and tells what
/// draws in it (`GL_RENDERER`): a software one makes the GPU a weak one
/// from here on, whatever card and driver the machine has. Returns whether
/// it is. Not for NovaOS's programs: one that draws on the CPU keeps the
/// glass its compositor has — the two must look alike, and with Remote
/// Navision the picture is drawn by the client's GPU, not the server's.
pub fn drawn_by(renderer: &str) -> bool {
    let _ = RENDERER.set(renderer.to_string());
    let software = is_software_renderer(renderer);
    if software {
        SOFTWARE_GL.store(true, Ordering::Relaxed);
    }
    software
}

/// The GL renderer the compositor draws with, as it named itself
/// ([`drawn_by`]): Settings → О системе says it. Unset in NovaOS's apps and
/// in headless and nested compositors.
static RENDERER: OnceLock<String> = OnceLock::new();

/// [`RENDERER`], once the compositor's backend has told it.
pub fn renderer() -> Option<&'static str> {
    RENDERER.get().map(String::as_str)
}

/// The device the compositor draws on, as its backend found it
/// ([`decide_device`]); unset in NovaOS's apps.
static DEVICE: OnceLock<Option<&'static str>> = OnceLock::new();

/// The compositor's device, when it is a weak one of any kind (virtual or
/// the firmware's); unset in NovaOS's apps.
static WEAK_DEVICE: OnceLock<Option<&'static str>> = OnceLock::new();

/// The compositor's backend tells which DRM driver it draws with: the
/// monitor's GPU (`None`: headless and nested backends, which draw on what
/// is not a virtual machine's GPU even inside one). A machine with a GPU
/// passed through beside a virtual one is then judged by the one in use.
pub fn decide_device(driver: Option<&str>) {
    let _ = DEVICE.set(driver.and_then(|d| is_virtual([d.to_string()])));
    let _ = WEAK_DEVICE.set(driver.and_then(weak));
}

/// The virtual GPU's driver, if NovaOS draws on one: the compositor's own
/// device ([`decide_device`]), else (an app) any card of the machine, read
/// once from `/sys/class/drm/card*/device/driver`.
pub fn virtual_gpu() -> Option<&'static str> {
    if let Some(device) = DEVICE.get() {
        return *device;
    }
    is_virtual(card_drivers().iter().cloned())
}

/// The weak GPU's driver, if NovaOS draws on one: a virtual machine's or
/// the firmware's frame buffer (no GPU driver loaded). Read as
/// [`virtual_gpu`] is.
pub fn weak_gpu() -> Option<&'static str> {
    if SOFTWARE_GL.load(Ordering::Relaxed) {
        return Some("software GL");
    }
    if let Some(device) = WEAK_DEVICE.get() {
        return *device;
    }
    card_drivers().iter().find_map(|d| weak(d))
}

/// The DRM drivers of the machine's cards, read once from
/// `/sys/class/drm/card*/device/driver`.
fn card_drivers() -> &'static [String] {
    static FOUND: OnceLock<Vec<String>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let Ok(cards) = std::fs::read_dir("/sys/class/drm") else { return Vec::new() };
        cards
            .filter_map(|card| {
                let name = card.ok()?.file_name().into_string().ok()?;
                // Cards only: not their connectors (`card0-Virtual-1`) or render nodes.
                if !name.starts_with("card") || name.contains('-') {
                    return None;
                }
                let link = std::fs::read_link(format!("/sys/class/drm/{name}/device/driver")).ok()?;
                Some(link.file_name()?.to_string_lossy().into_owned())
            })
            .collect()
    })
}

/// The first of `drivers` that is a virtual GPU's.
fn is_virtual(drivers: impl IntoIterator<Item = String>) -> Option<&'static str> {
    drivers.into_iter().find_map(|d| VIRTUAL.iter().find(|v| **v == d).copied())
}

/// Glass is drawn without its blur: the person's `blur_in_vm` when set,
/// else whenever the GPU is a weak one ([`weak_gpu`]).
pub fn plain_glass(blur_in_vm: Option<bool>) -> bool {
    decide(blur_in_vm, weak_gpu().is_some())
}

fn decide(blur_in_vm: Option<bool>, virtual_gpu: bool) -> bool {
    virtual_gpu && blur_in_vm != Some(true)
}

/// `prims` with each glass's backdrop drawn plain: a rounded fill of its
/// ground (and its veil over that) instead of what lies under it blurred.
/// The translucent plate over it then reads as matte glass, as with
/// macOS's «Reduce transparency», and nothing is made through the GPU.
pub fn without_blur(prims: &[Prim]) -> Cow<'_, [Prim]> {
    if !prims.iter().any(|p| matches!(p, Prim::Backdrop { .. })) {
        return Cow::Borrowed(prims);
    }
    Cow::Owned(prims.iter().map(|p| match p {
        Prim::Backdrop { id, rect, style } => {
            let ground = style.ground.mix(nova_theme::Color { a: style.ground.a, ..style.veil }, style.veil.a);
            let fill = nova_theme::Color { a: ground.a * style.alpha, ..ground };
            Prim::Plate { id: id.clone(), rect: *rect, style: PlateStyle::fill(style.radius, fill, fill) }
        }
        other => other.clone(),
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_machines_driver_is_known() {
        assert_eq!(is_virtual(["vmwgfx".to_string()]), Some("vmwgfx"));
        assert_eq!(is_virtual(["amdgpu".to_string(), "virtio_gpu".to_string()]), Some("virtio_gpu"));
        assert_eq!(is_virtual(["amdgpu".to_string(), "i915".to_string()]), None);
    }

    #[test]
    fn the_firmwares_frame_buffer_is_weak_but_not_virtual() {
        // A card whose driver did not load: blur off, but none of a VM's pacing.
        assert_eq!(weak("simpledrm"), Some("simpledrm"));
        assert_eq!(is_virtual(["simpledrm".to_string()]), None);
        assert!(is_firmware_display("efidrm"));
        assert_eq!(weak("virtio_gpu"), Some("virtio_gpu"));
        for real in ["amdgpu", "i915", "xe", "nvidia-drm", "nvidia", "nouveau"] {
            assert_eq!(weak(real), None, "{real} has a GPU behind it");
        }
    }

    #[test]
    fn a_gl_that_draws_on_the_cpu_is_told_by_its_renderer() {
        assert!(is_software_renderer("llvmpipe (LLVM 20.1.2, 256 bits)"));
        assert!(is_software_renderer("Mesa softpipe"));
        for gpu in ["AMD Radeon Graphics (radeonsi, gfx1103_r1, LLVM 20.1.2, DRM 3.64)", "NVIDIA GeForce GTX 1070/PCIe/SSE2", "Mesa Intel(R) Graphics (ADL GT2)", ""] {
            assert!(!is_software_renderer(gpu), "{gpu}");
        }
    }

    #[test]
    fn a_backdrop_becomes_a_fill_of_its_ground() {
        use nova_anim::RectF;
        use nova_paint::BackdropStyle;
        use nova_theme::Color;
        let ground = Color::rgba(0.1, 0.1, 0.2, 0.9);
        let rect = RectF::new(10.0, 10.0, 200.0, 100.0);
        let glass = Prim::Backdrop { id: "menu-backdrop".into(), rect, style: BackdropStyle::frosted(12.0, 20.0, 1.4, ground) };
        let text = Prim::Plate { id: "menu".into(), rect, style: PlateStyle::fill(12.0, Color::WHITE, Color::WHITE) };
        let prims = [glass, text.clone()];
        let out = without_blur(&prims);
        match &out[0] {
            Prim::Plate { id, rect: r, style } => {
                assert_eq!((id.as_str(), *r, style.radius, style.top), ("menu-backdrop", rect, 12.0, ground));
            }
            other => panic!("not a plate: {other:?}"),
        }
        assert_eq!(out[1], text, "the rest stays as it is");
        assert!(matches!(without_blur(&[text]), Cow::Borrowed(_)), "nothing to change, nothing copied");
    }

    #[test]
    fn glass_is_plain_only_in_a_vm_unless_asked() {
        assert!(decide(None, true));
        assert!(decide(Some(false), true));
        assert!(!decide(Some(true), true), "the person asked for the blur");
        assert!(!decide(None, false), "real hardware blurs");
        assert!(!decide(Some(false), false), "the setting is about virtual machines only");
    }
}
