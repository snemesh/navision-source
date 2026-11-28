// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! linux-dmabuf: GPU clients (browsers, Electron apps, Vulkan and GL programs)
//! hand over the buffers they rendered instead of copying every frame
//! through shared memory. Without it they fall back to software composition.
//! Explicit sync for those buffers (linux-drm-syncobj) is offered here too
//! ([`super::syncobj`]).

use crate::state::NovaState;
use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, format::FormatSet},
        drm::{DrmNode, NodeType},
    },
    delegate_dmabuf, delegate_drm_syncobj,
    wayland::{
        dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        drm_syncobj::{DrmSyncobjHandler, DrmSyncobjState},
    },
};

impl DmabufHandler for NovaState {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.protocols.dmabuf
    }

    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        // A buffer the renderer cannot import is refused now, not drawn as a hole later.
        if self.protocols.dmabuf_import.as_mut().is_some_and(|import| import(&dmabuf)) {
            let _ = notifier.successful::<NovaState>();
        } else {
            notifier.failed();
        }
    }
}
delegate_dmabuf!(NovaState);

impl DrmSyncobjHandler for NovaState {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.protocols.syncobj.as_mut()
    }
}
delegate_drm_syncobj!(NovaState);

impl NovaState {
    /// Advertise the formats the renderer on `gpu` can import. `import`
    /// test-imports each client buffer into that renderer. Without a GPU
    /// (the software renderer, `backend::headless`) there is no device to
    /// name: version 3 of the protocol, formats only, and clients bring
    /// buffers they made themselves (udmabuf).
    pub fn init_dmabuf(&mut self, gpu: Option<DrmNode>, formats: FormatSet, import: impl FnMut(&Dmabuf) -> bool + 'static) {
        self.protocols.dmabuf_import = Some(Box::new(import));
        let Some(gpu) = gpu else {
            self.protocols.dmabuf.create_global::<NovaState>(&self.dh, formats);
            tracing::info!("linux-dmabuf enabled without a device (software renderer)");
            return;
        };
        // Clients allocate on the render node of the same GPU.
        let main = gpu.node_with_type(NodeType::Render).and_then(Result::ok).unwrap_or(gpu);
        match DmabufFeedbackBuilder::new(main.dev_id(), formats.clone()).build() {
            Ok(feedback) => {
                self.protocols.dmabuf.create_global_with_default_feedback::<NovaState>(&self.dh, &feedback);
            }
            Err(err) => {
                tracing::warn!(%err, "dmabuf feedback unavailable; advertising formats only");
                self.protocols.dmabuf.create_global::<NovaState>(&self.dh, formats);
            }
        }
        tracing::info!(node = %main, "linux-dmabuf enabled");
    }

    /// Offer explicit sync on `device` (the GPU the compositor draws with)
    /// when its kernel driver can wait on syncobjs ([`super::syncobj`]).
    pub fn init_syncobj(&mut self, device: &smithay::backend::drm::DrmDeviceFd, driver: Option<&str>) {
        if self.protocols.syncobj.is_none() {
            self.protocols.syncobj = super::syncobj::offer::<NovaState>(&self.dh, device, driver);
        }
    }
}
