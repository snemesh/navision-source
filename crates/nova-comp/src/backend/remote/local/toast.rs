// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The toast over the dock, for a client that draws it itself: where the
//! shell put it in a screen's scene and what it says, named by the moment
//! it came so the client slides a new one in and not the same one again.

use super::port::Shell;
use super::{serial, PartNow};
use nova_core::OutputId;
use nova_remote_protocol::scene::local::{toast::ToastModel, Model};
use nova_shell_ui::Scene;

/// The toast of `output`'s `scene`, while it shows there.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let span = scene.parts.toast.clone()?;
    let toast = shell.toast()?;
    let (screen, zone) = shell.place(output);
    let model = ToastModel {
        serial: serial(toast.since()),
        text: toast.text().to_string(),
        zone: nova_anim::RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h),
    };
    Some(PartNow { span, model: Model::Toast(model), pictures: Vec::new() })
}
