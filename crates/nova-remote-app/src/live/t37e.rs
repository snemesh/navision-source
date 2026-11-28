// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T37e: an app window drawn here from its scene is shown
//! again (it was minimized, or on another desktop). The compositor starts
//! a copy of its pixels as it shows it, the app sends a new frame of its
//! scene, and both come in one frame of the Mac, numbered by one count.
//! The frame is drawn, and `Presented` goes for it: the compositor holds
//! the app's frame callbacks until it is told (nova-comp
//! backend/remote/windows.rs, `presented < serial`).
//!
//! The window is driven as the app drives it: the connection's news
//! through [`Live::news`] with a GPU, then one frame of the window
//! ([`draw`]), then the frame on the glass ([`Live::shown`]).

use super::testkit::*;
use super::*;
use crate::windows::Upload;
use nova_anim::RectF;
use nova_core::WindowId;
use nova_remote_protocol::scene::{Delta, Frame, Lenient, Piece, Place};
use nova_remote_protocol::surface::{AppBody, AppFrame, Rect, SurfaceId};

const A: SurfaceId = SurfaceId(5);
/// Where the scene puts window A, in points: its pixels 200 × 120 at scale 2.
const AT: RectF = RectF { x: 200.0, y: 100.0, w: 100.0, h: 60.0 };
const PX: (u32, u32) = (200, 120);

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
        nova_render_wgpu::offscreen::for_test()
}

/// Frame `serial` of A's scene, whole.
fn app_frame(serial: u64) -> AppFrame {
    let body = AppBody::Whole(vec![Lenient::Known(Piece::Prim(Prim::Opacity(1.0)))]);
    AppFrame { id: A, serial, epoch: 1, at_us: 0, size: (AT.w, AT.h), scale: 2.0, motion: true, body, hints: None, done: true }
}

/// Copy `serial` of A's pixels, whole, all `byte`.
fn copy(serial: u64, byte: u8) -> FromNet {
    let upload = Upload { moves: vec![], rects: vec![(Rect::new(0, 0, PX.0, PX.1), vec![byte; (PX.0 * PX.1 * 4) as usize])] };
    FromNet::Committed { id: A, serial, upload }
}

/// The screen's frame: A's content where [`AT`] says.
fn screen() -> Frame {
    let mut f = frame(1, &[], vec![]);
    f.prims = Delta::whole(&[Piece::Prim(Prim::Content { window: WindowId(A.0) })]);
    f.places = vec![Place { window: WindowId(A.0), surface: A, rect: AT, radius: 0.0, alpha: 1.0 }];
    f
}

/// The serials of A told `Presented` since last asked.
fn presented(rx: &mut tokio::sync::mpsc::UnboundedReceiver<ToNet>) -> Vec<u64> {
    sent(rx)
        .into_iter()
        .filter_map(|m| match m {
            ToNet::Surface(surface::ToServer::Presented { id, serial }) if id == A => Some(serial),
            _ => None,
        })
        .collect()
}

/// Acceptance T37e (2): copy 3 and frame 4 of A in one frame of the Mac:
/// A shows its scene, and the server hears `Presented` for the copy and
/// for frame 4.
#[test]
fn a_copy_and_a_newer_scene_frame_in_one_mac_frame_are_both_told_presented() {
    let Some((device, queue)) = gpu() else { return };
    let gpu = Some((&device, &queue));
    let t0 = Instant::now();
    let (mut live, mut rx) = wired();
    let _renderer = crate::shot::renderer(&device, &queue, &mut live);
    welcomed(&mut live, Offers::default(), t0);
    assert!(arrive(&mut live, screen(), t0), "the harness: the screen's frame is taken");

    // A comes by its pixels (copy 1), then by its scene (frame 2).
    hear(&mut live, FromNet::Size { id: A, width: PX.0, height: PX.1, scale: 2.0 }, gpu, t0);
    hear(&mut live, copy(1, 0x40), gpu, t0);
    hear(&mut live, FromNet::Scene(Box::new(app_frame(2))), gpu, t0);
    draw(&mut live, t0);
    live.shown();
    assert!(live.windows.shows_scene(A), "the harness: A shows its scene");
    assert_eq!(presented(&mut rx), [1, 2], "the harness: copy 1 and frame 2 told");

    // Shown again: copy 3 and frame 4 in one frame of the Mac.
    hear(&mut live, copy(3, 0x80), gpu, t0 + ms(16));
    hear(&mut live, FromNet::Scene(Box::new(app_frame(4))), gpu, t0 + ms(16));
    draw(&mut live, t0 + ms(16));
    live.shown();
    assert!(live.windows.shows_scene(A), "frame 4 is newer than copy 3: A shows its scene");
    assert_eq!(presented(&mut rx), [3, 4], "Presented for copy 3 and for frame 4: the app is not held");

    // The next frame of the Mac: nothing new, nothing told again.
    draw(&mut live, t0 + ms(32));
    live.shown();
    assert!(live.windows.shows_scene(A), "A still shows its scene");
    assert_eq!(presented(&mut rx), Vec::<u64>::new(), "frame 4 told once");
}
