// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The windows, for a client that draws them itself: where each rests on
//! a screen and what its frame shows, its surfaces from where its content
//! starts, and the motions that started lately, for the client to pose
//! each window on its own clock as the compositor does.

use super::port::Shell;
use super::PartNow;
use nova_core::OutputId;
use nova_paint::Prim;
use nova_remote_protocol::scene::local::{
    windows::{WinStart, WindowsModel},
    Model,
};
use nova_shell_ui::{LayerSlot, Scene};

/// `output`'s windows, while the client can draw them as the server does.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let now = shell.windows(output)?;
    let (screen, zone) = shell.place(output);
    let model = WindowsModel {
        zone: nova_anim::RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h),
        windows: now.windows,
        starts: now.starts,
        spark: now.spark,
        desks: now.desks,
    };
    Some(PartNow { span: span(scene), model: Model::Windows(Box::new(model)), pictures: Vec::new() })
}

/// Whether a client that has `kept` has `now` too: a tab's reveal told
/// again with the same event is the same to it, however long ago it
/// started by now, as it times the circle from the event (`bar::same`).
pub(super) fn same(kept: &WindowsModel, now: &WindowsModel) -> bool {
    let mut now = now.clone();
    for ((n, start), (k, told)) in now.starts.iter_mut().zip(&kept.starts) {
        if let (WinStart::TabReveal { id, event, ago_ms }, WinStart::TabReveal { id: kid, event: kevent, ago_ms: kago }) = (start, told) {
            if n == k && id == kid && event == kevent {
                *ago_ms = *kago;
            }
        }
    }
    now == *kept
}

/// The windows' prims in `scene`, one after another; with none, where
/// they would go (a closed window the client still lets go is drawn there).
fn span(scene: &Scene) -> std::ops::Range<usize> {
    match (scene.parts.windows.first(), scene.parts.windows.last()) {
        (Some((_, first)), Some((_, last))) => first.start..last.end,
        _ => {
            let below = scene.prims.iter().position(|p| matches!(p, Prim::Layers(LayerSlot::Below))).map_or(0, |i| i + 1);
            below..below
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::WindowId;

    #[test]
    fn the_windows_are_one_span_or_an_empty_one_where_they_would_go() {
        let mut scene = Scene { prims: vec![Prim::Layers(LayerSlot::Below), Prim::Content { window: WindowId(1) }], ..Scene::default() };
        assert_eq!(span(&scene), 1..1, "none yet: after the layers under them");
        scene.parts.windows = vec![(WindowId(1), 1..2), (WindowId(2), 2..2)];
        assert_eq!(span(&scene), 1..2);
    }

    /// T61b: the reveal of a new tab is told with how long ago it started,
    /// which grows each frame; the client times the circle from the event,
    /// so the same event told later is no new model. A new event is; a
    /// client that has none (a new one) gets it with the time as it is then.
    #[test]
    fn t61b_a_tab_reveal_told_again_later_is_not_sent_again() {
        use super::super::{parts, Kept, LocalNow};
        use nova_remote_protocol::{blob::BlobId, scene::local::Draws};
        let now = |event: u32, ago_ms: u32| {
            let model = WindowsModel {
                zone: nova_anim::RectF::new(0.0, 32.0, 1280.0, 768.0),
                windows: vec![],
                starts: vec![(u64::from(event), WinStart::TabReveal { id: WindowId(5), event, ago_ms })],
                spark: false,
                desks: Default::default(),
            };
            LocalNow { draws: Draws::ALL, parts: vec![PartNow { span: 0..0, model: Model::Windows(Box::new(model)), pictures: vec![] }], ..LocalNow::default() }
        };
        let mut kept = Kept::default();
        let first = parts(&now(4, 16), &kept, &mut |_| BlobId::of(&[]));
        assert_eq!(first.models.len(), 1, "the reveal goes");
        first.keep(&mut kept);
        let later = parts(&now(4, 400), &kept, &mut |_| BlobId::of(&[]));
        assert!(later.models.is_empty() && !later.changed(&kept), "the same event, later: no frame for it");
        assert_eq!(parts(&now(5, 0), &kept, &mut |_| BlobId::of(&[])).models.len(), 1, "a new event goes");
        let fresh = parts(&now(4, 400), &Kept::default(), &mut |_| BlobId::of(&[]));
        let told = fresh.models.first().and_then(|m| match m {
            Model::Windows(w) => w.starts.first().cloned(),
            _ => None,
        });
        assert_eq!(told, Some((4, WinStart::TabReveal { id: WindowId(5), event: 4, ago_ms: 400 })), "a new client: the time as it is now");
    }
}
