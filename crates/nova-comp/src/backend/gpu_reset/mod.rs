// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A GPU reset survived (#998): the renderer's context is made to hear of
//! one, asked after every pass of frames whether it was lost, and a lost
//! one is replaced by a new renderer with everything drawn on the old.
//!
//! As wlroots does (render/egl.c, gles2/pass.c): the EGL context is made
//! with `EGL_EXT_create_context_robustness` and the reset strategy
//! `EGL_LOSE_CONTEXT_ON_RESET_EXT`, and `glGetGraphicsResetStatusKHR` is
//! trusted only when the context says that is its strategy. Mesa's
//! radeonsi aborts the process on a reset of a context made without it
//! (`amdgpu_ctx_set_sw_reset_status`) — the compositor that left with its
//! queue's reset on 2026-11-13 (#1533) — and with it records the reset
//! and refuses the context's work; the question is a CPU-side flag, no
//! ioctl and no wait for the GPU. A driver without the extension gets the
//! context it always got and keeps the old behaviour: frames that fail
//! are tried again ([`crate::frame::clock::OutputFrame::failed`]).
//!
//! The backends own what was drawn on a renderer and make it anew
//! (`backend/udev/reset.rs`, `backend/headless/reset.rs`); [`Watch`] keeps
//! the state of a loss and when to try again; [`recover()`] ties them
//! together and lets go of what the core keeps of the old renderer.

mod recover;
mod watch;

pub(crate) use recover::{ready, recover, Port};
pub(crate) use watch::{Loss, Now, Watch};
use smithay::backend::{
    egl::{context::ContextPriority, EGLContext, EGLDisplay},
    renderer::gles::{ffi, GlesRenderer},
};
use std::ffi::CStr;

/// Asks whether the renderer's context was lost to a GPU reset. A second
/// way to ask comes as another implementation: a test's ([`Staged`]), a
/// Vulkan renderer's device-lost one day.
pub(crate) trait Probe {
    /// Whether the context was lost since the last question; `None` while
    /// it is fine (or the context cannot tell).
    fn lost(&mut self, renderer: &mut GlesRenderer) -> Option<Loss>;
    /// Whether this context hears of resets at all (the log says so once).
    fn hears(&self) -> bool;
}

/// A context made without the reset strategy: it cannot tell.
struct Deaf;

impl Probe for Deaf {
    fn lost(&mut self, _: &mut GlesRenderer) -> Option<Loss> {
        None
    }
    fn hears(&self) -> bool {
        false
    }
}

/// `glGetGraphicsResetStatus(KHR|EXT)`: a GL enum, `GL_NO_ERROR` while fine.
type GetStatus = unsafe extern "system" fn() -> u32;

/// GL_KHR_robustness / GL_EXT_robustness (the same values in both).
const RESET_NOTIFICATION_STRATEGY: u32 = 0x8256;
const LOSE_CONTEXT_ON_RESET: u32 = 0x8252;
const GUILTY_CONTEXT_RESET: u32 = 0x8253;
const INNOCENT_CONTEXT_RESET: u32 = 0x8254;

/// The context's own answer, when it is made to lose itself on a reset.
struct Gl {
    status: GetStatus,
}

impl Probe for Gl {
    fn lost(&mut self, renderer: &mut GlesRenderer) -> Option<Loss> {
        let status = self.status;
        // Safety: the function was loaded for this kind of context and the
        // renderer makes its context current before calling.
        let got = renderer.with_context(|_| unsafe { status() });
        match got {
            Ok(0) => None,
            Ok(GUILTY_CONTEXT_RESET) => Some(Loss::Guilty),
            Ok(INNOCENT_CONTEXT_RESET) => Some(Loss::Innocent),
            Ok(_) => Some(Loss::Unknown),
            // Not even current: as good as lost.
            Err(_) => Some(Loss::Unknown),
        }
    }
    fn hears(&self) -> bool {
        true
    }
}

/// The context's question, if it was made to lose itself on a reset and
/// says so (wlroots' check: `GL_KHR_robustness` and the strategy queried).
fn gl_probe(renderer: &mut GlesRenderer) -> Option<Gl> {
    renderer
        .with_context(|gl| {
            // Safety: plain queries on the current context; the strings are
            // the driver's, NUL-terminated.
            let extensions = unsafe {
                let p = gl.GetString(ffi::EXTENSIONS);
                if p.is_null() {
                    return None;
                }
                CStr::from_ptr(p as *const _).to_string_lossy().into_owned()
            };
            let has = |name: &str| extensions.split(' ').any(|e| e == name);
            let name = if has("GL_KHR_robustness") {
                "glGetGraphicsResetStatusKHR"
            } else if has("GL_EXT_robustness") {
                "glGetGraphicsResetStatusEXT"
            } else {
                return None;
            };
            let mut strategy = 0;
            // Safety: a query of one integer into a valid place.
            unsafe { gl.GetIntegerv(RESET_NOTIFICATION_STRATEGY, &mut strategy) };
            if strategy as u32 != LOSE_CONTEXT_ON_RESET {
                return None;
            }
            // Safety: EGL loads GL entry points by name; null when unknown.
            let f = unsafe { smithay::backend::egl::get_proc_address(name) };
            // Safety: the entry point has this signature in both extensions.
            (!f.is_null()).then(|| Gl { status: unsafe { std::mem::transmute::<*const std::ffi::c_void, GetStatus>(f) } })
        })
        .ok()
        .flatten()
}

/// The compositor's context on `display`: one that hears of GPU resets and
/// asks to go first, as far as the driver gives each. Display composition
/// should not wait behind background application GPU work; drivers may
/// ignore the priority or reject it without privileges, and may lack the
/// reset strategy: the plain context is the portable fallback.
pub(crate) fn context(display: &EGLDisplay) -> Result<EGLContext, smithay::backend::egl::Error> {
    let high = Some(ContextPriority::High);
    EGLContext::new_lose_on_reset(display, high)
        .or_else(|err| {
            tracing::debug!(?err, "no context that hears of GPU resets");
            EGLContext::new_with_priority(display, ContextPriority::High)
        })
        .or_else(|err| {
            tracing::debug!(?err, "GPU priority hint unavailable; using normal context");
            EGLContext::new(display)
        })
}

/// A renderer on `display` and its question about resets.
pub(crate) fn renderer(display: &EGLDisplay) -> anyhow::Result<(GlesRenderer, Box<dyn Probe>)> {
    let context = context(display)?;
    // Safety: the renderer is used only on this thread, as every backend's.
    let mut renderer = unsafe { GlesRenderer::new(context) }?;
    let probe: Box<dyn Probe> = match gl_probe(&mut renderer) {
        Some(gl) => Box::new(gl),
        None => Box::new(Deaf),
    };
    Ok((renderer, probe))
}

/// A test's GPU reset (`NOVA_TEST_GPU_RESET=PATH`, headless checks only):
/// the context is said to be lost after the first pass of frames that
/// finds the file `PATH`, once; before and after, `inner` is asked. A look
/// at the file per pass, only while a check stages a reset.
pub(crate) struct Staged {
    trigger: Option<std::path::PathBuf>,
    inner: Box<dyn Probe>,
}

impl Staged {
    /// `inner`, or a staged reset ahead of it when the variable asks for one.
    pub(crate) fn from_env(inner: Box<dyn Probe>) -> Box<dyn Probe> {
        match std::env::var_os("NOVA_TEST_GPU_RESET").filter(|v| !v.is_empty()) {
            Some(path) => {
                tracing::info!(trigger = ?path, "a GPU reset is staged for a check");
                Box::new(Staged { trigger: Some(path.into()), inner })
            }
            None => inner,
        }
    }

    /// This pass's staged answer: the reset once the trigger is there.
    fn next(&mut self) -> Option<Loss> {
        let path = self.trigger.as_ref()?;
        path.exists().then(|| {
            self.trigger = None;
            Loss::Innocent
        })
    }
}

impl Probe for Staged {
    fn lost(&mut self, renderer: &mut GlesRenderer) -> Option<Loss> {
        self.next().or_else(|| self.inner.lost(renderer))
    }
    /// As the real context: the log tells whether this GPU would hear.
    fn hears(&self) -> bool {
        self.inner.hears()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_staged_reset_comes_once_when_its_file_is_there() {
        let dir = std::env::temp_dir().join(format!("nova-staged-reset-{}", std::process::id()));
        let _ = std::fs::remove_file(&dir);
        let mut s = Staged { trigger: Some(dir.clone()), inner: Box::new(Deaf) };
        assert_eq!(s.next(), None, "no file, no reset");
        std::fs::write(&dir, b"").unwrap();
        assert_eq!(s.next(), Some(Loss::Innocent));
        assert_eq!(s.next(), None, "once");
        std::fs::remove_file(&dir).unwrap();
        assert!(!s.hears(), "as the context it stands in front of");
    }

    #[test]
    fn a_deaf_context_is_never_said_to_be_lost() {
        assert!(!Deaf.hears());
    }
}
