// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the compositor draws with, said once in its log at start: the DRM
//! driver of the monitor's GPU and the GL renderer behind it, with a warning
//! when that is the CPU or a driver that leaves the card slow. Without it a
//! log from another machine could not tell why NovaOS lags there (Smithay's
//! own «GL Renderer» line is under the `smithay=warn` filter).

use smithay::backend::renderer::gles::{ffi, GlesRenderer};
use std::ffi::{c_char, CStr};

/// Why the drawing will be slow on this GPU, if it will.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    /// Mesa draws on the CPU: no GPU driver for the card, or none at all.
    Software,
    /// nouveau: NVIDIA cards before Turing (GTX 10xx and older) stay at
    /// their boot clocks under it.
    Nouveau,
}

/// The verdict for `driver` (the DRM driver's name) and the GL renderer's
/// string.
fn verdict(driver: Option<&str>, renderer: &str) -> Option<Verdict> {
    if nova_render::gpu::is_software_renderer(renderer) || driver.is_some_and(nova_render::gpu::is_firmware_display) {
        Some(Verdict::Software)
    } else if driver == Some("nouveau") {
        Some(Verdict::Nouveau)
    } else {
        None
    }
}

/// One GL string of the current context.
fn gl_string(gl: &ffi::Gles2, name: ffi::types::GLenum) -> String {
    // Safety: the context is current inside `with_context`; GetString
    // returns a static NUL-terminated string or null.
    let ptr = unsafe { gl.GetString(name) };
    if ptr.is_null() {
        return String::new();
    }
    // Safety: non-null, NUL-terminated, owned by the GL implementation.
    unsafe { CStr::from_ptr(ptr as *const c_char) }.to_string_lossy().into_owned()
}

/// Say in the log what the compositor draws with (`driver`: the monitor
/// GPU's DRM driver), and warn when it will be slow. The GL renderer's
/// name comes back, when it could be read (the frame's quality and the
/// check at login, [`crate::system::gpu_check`]).
pub(super) fn report(driver: Option<&str>, renderer: &mut GlesRenderer) -> Option<String> {
    let Ok((vendor, name, version)) =
        renderer.with_context(|gl| (gl_string(gl, ffi::VENDOR), gl_string(gl, ffi::RENDERER), gl_string(gl, ffi::VERSION)))
    else {
        tracing::warn!(driver = driver.unwrap_or("?"), "gpu: cannot read the GL renderer");
        return None;
    };
    let driver = driver.unwrap_or("?");
    tracing::info!(driver, gl_vendor = %vendor, gl_renderer = %name, gl_version = %version, "gpu: drawing with");
    // A CPU's GL behind a real card's driver is as weak as no driver at all:
    // glass goes plain there too ([`nova_render::gpu::drawn_by`]).
    nova_render::gpu::drawn_by(&name);
    match verdict(Some(driver), &name) {
        Some(Verdict::Software) => tracing::warn!(
            driver,
            gl_renderer = %name,
            "gpu: drawing on the CPU — the card's own driver is not loaded (reboot after installing it; NVIDIA: \
             nvidia-smi, lsmod | grep nvidia); glass is drawn without blur unless asked (glass.blur_in_vm)"
        ),
        Some(Verdict::Nouveau) => tracing::warn!(
            gl_renderer = %name,
            "gpu: nouveau — NVIDIA cards before RTX 20 run at boot clocks under it; install NVIDIA's driver \
             (ubuntu-drivers install, GTX 10xx: nvidia-driver-580) and reboot"
        ),
        None => {}
    }
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cpu_and_nouveau_are_told_apart_from_a_gpu() {
        assert_eq!(verdict(Some("simpledrm"), "llvmpipe (LLVM 20.1.2, 256 bits)"), Some(Verdict::Software));
        assert_eq!(verdict(Some("simpledrm"), ""), Some(Verdict::Software), "the firmware's display alone says so");
        assert_eq!(verdict(Some("i915"), "llvmpipe (LLVM 20.1.2, 256 bits)"), Some(Verdict::Software), "LIBGL_ALWAYS_SOFTWARE");
        assert_eq!(verdict(Some("nouveau"), "NV134"), Some(Verdict::Nouveau));
        assert_eq!(verdict(Some("nvidia-drm"), "NVIDIA GeForce GTX 1070/PCIe/SSE2"), None);
        assert_eq!(verdict(Some("amdgpu"), "AMD Radeon Graphics (radeonsi, gfx1103_r1, LLVM 20.1.2, DRM 3.64)"), None);
        assert_eq!(verdict(None, "Mesa Intel(R) Graphics (ADL GT2)"), None);
    }
}
