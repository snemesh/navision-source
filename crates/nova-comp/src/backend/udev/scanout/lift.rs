// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What of the shell lies only over a window's own margin goes under the
//! window, so that the window can go on a plane. A client that draws its
//! own frame (Claude Desktop) has a margin round its window geometry for
//! its shadow, mostly transparent; the glow of a dock icon or the shadow of
//! a top bar pill reaches into it (live 2026-10-30: «sharp texture over it
//! at 393x306» and «… 180x180»), and Smithay puts nothing on an overlay
//! plane under an element drawn on the primary plane. Drawn under the
//! window instead, such an element shows through the margin as before,
//! only beneath the client's own faint shadow there: two translucent
//! darkenings, the same in either order to the eye.
//!
//! Only a window with a buffer a plane could show (a dmabuf) is made room
//! for: one of shared memory is drawn on the primary plane anyway, and
//! moving the shell under it would only lose the shadow over it (the test
//! monitor saw the Dock's icon shadow gone over a Files window,
//! `scripts/check-kms`).
//!
//! Only what misses the window geometry (its body) is moved, and only to
//! just under the window's largest surface; anything over the body stays
//! over it, and the window is drawn as before. A slice of a shell shadow
//! is the exception: the tray pill's reaches some 35 px into a window under
//! the top bar (live 2026-10-30, after #545), and goes under the window
//! too, so the window covers the faint end of it. Nothing moves under what
//! it was drawn over and what stays: the icons of a dock whose plate reaches
//! the body stay on the plate (live 2026-10-30: the icons vanished from the
//! dock on the monitor, while a screenshot, drawn without this, had them).
//! Nothing moves either while something of the shell stays over the
//! surface (a menu, a plate, the window on top), or in a frame that puts
//! no window on a plane (the pointer over one): the window is drawn into
//! the picture then, and a moved shadow only changes how it looks — and
//! changes it only in the frames a window is drawn on its own, not from
//! the flat layer, so the outline of a window on top blinked as the one
//! under it drew (live 2026-10-31).

use crate::{render::compose::Composed, windows::wm::WindowManager};
use smithay::{
    backend::renderer::element::{Element, Id},
    output::Output,
    utils::{Physical, Rectangle, Scale},
    wayland::{
        compositor::{with_surface_tree_downward, TraversalAction},
        seat::WaylandFocus,
    },
};

/// Move under each window on `output` what lies only over its margin in
/// `composed` (first = topmost) at `scale` ([`lifted`]).
pub(in crate::backend::udev) fn lift(composed: &mut Vec<Composed<'_>>, windows: &WindowManager, output: &Output, scale: Scale<f64>) {
    for window in windows.windows_on(output) {
        let Some(root) = window.wl_surface() else { continue };
        let mut ids: Vec<Id> = Vec::new();
        let mut displayable = false;
        with_surface_tree_downward(
            &root,
            (),
            |_, _, _| TraversalAction::DoChildren(()),
            |surface, states, _| {
                ids.push(Id::from_wayland_resource(surface));
                // The walk holds `states`: read them, never `with_states` again.
                displayable |= super::dmabuf_in(states).is_some();
            },
            |_, _, _| true,
        );
        // A window of shared memory never goes on a plane: nothing to make
        // room for, and the shell is drawn over it as the scene has it.
        if !displayable {
            continue;
        }
        let Some(at) = composed.iter().position(|e| *e.id() == ids[0]) else { continue };
        // The body: the window geometry, from the root surface's corner.
        let origin = composed[at].geometry(scale).loc;
        let geo = window.geometry();
        let body = Rectangle::<i32, Physical>::new(origin + geo.loc.to_f64().to_physical(scale).to_i32_round(), geo.size.to_f64().to_physical(scale).to_i32_round());
        let rects: Vec<Rectangle<i32, Physical>> = composed.iter().map(|e| e.geometry(scale)).collect();
        let own: Vec<bool> = composed.iter().map(|e| ids.contains(e.id())).collect();
        let shadow: Vec<bool> = composed.iter().map(Composed::is_shadow).collect();
        if let Some(order) = lifted(&rects, &own, &shadow, body) {
            tracing::debug!(?body, "shell elements moved under a window that a plane could show");
            let mut taken: Vec<Option<Composed<'_>>> = std::mem::take(composed).into_iter().map(Some).collect();
            composed.extend(order.into_iter().filter_map(|i| taken[i].take()));
        }
    }
}

/// The new order of elements at `rects` (first = topmost), of which `own`
/// are the window's, whose body is `body`, and `shadow` slices of shell
/// shadows: what lies over the window's largest surface and over its margin
/// but not its body, or is a shadow, goes just under that surface, unless
/// something over the window that stays lies under it. `None`: nothing to
/// move, or something stays over the surface, so the window cannot go on
/// a plane anyway.
fn lifted(rects: &[Rectangle<i32, Physical>], own: &[bool], shadow: &[bool], body: Rectangle<i32, Physical>) -> Option<Vec<usize>> {
    let area = |r: &Rectangle<i32, Physical>| r.size.w.max(0) as i64 * r.size.h.max(0) as i64;
    // The largest; of equals the topmost (Chromium's content over a root
    // of the same size).
    let main = (0..rects.len()).filter(|&i| own[i]).rev().max_by_key(|&i| area(&rects[i]))?;
    // From the window up: what would then lie under something it was over
    // and stays there stays too (a dock icon on the margin, its plate over
    // the body, would go under the plate and vanish); a shadow shows nothing
    // of its own to lose.
    let mut moved: Vec<usize> = Vec::new();
    for i in (0..main).rev() {
        let wanted = !own[i] && rects[i].overlaps(rects[main]) && (shadow[i] || !rects[i].overlaps(body));
        let covered = !shadow[i] && (i + 1..main).any(|j| !moved.contains(&j) && rects[j].overlaps(rects[i]));
        if wanted && !covered {
            moved.push(i);
        }
    }
    moved.reverse();
    // Something of the shell left over the surface keeps the window on
    // the primary plane all the same (the shell draws no buffer a plane
    // takes): moving the rest would change the picture for nothing. Live
    // 2026-10-31: the shadow and outline of a window over another went
    // under the other one each time it drew twice in a row (the cursor
    // over it, its list lit row by row) and came back once it lay still
    // in the flat layer — the outline of the window on top blinked, and
    // never in a screen recording, which is drawn without this.
    let stays = (0..main).any(|i| !own[i] && !moved.contains(&i) && rects[i].overlaps(rects[main]));
    if moved.is_empty() || stays {
        return None;
    }
    let mut order: Vec<usize> = (0..=main).filter(|i| !moved.contains(i)).collect();
    order.extend(&moved);
    order.extend(main + 1..rects.len());
    Some(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_glow_on_the_margin_goes_under_the_window_unless_a_menu_stays_on_its_body() {
        // Topmost first: a dock glow on the bottom margin, the window's
        // content, its root, the wallpaper.
        let surface = r(0, 0, 1000, 800);
        let body = r(20, 15, 960, 740);
        let rects = [r(400, 770, 180, 180), surface, surface, r(0, 0, 4000, 3000)];
        assert_eq!(lifted(&rects, &[false, true, true, false], &[false; 4], body), Some(vec![1, 0, 2, 3]), "the glow just under the content, over the root");
        // A menu over the body keeps the window off the planes: nothing moves.
        let rects = [r(400, 770, 180, 180), r(100, 100, 200, 300), surface, surface, r(0, 0, 4000, 3000)];
        assert_eq!(lifted(&rects, &[false, false, true, true, false], &[false; 5], body), None);
    }

    #[test]
    fn nothing_on_the_margin_moves_nothing() {
        let surface = r(0, 0, 1000, 800);
        let rects = [r(2000, 0, 50, 50), surface, r(0, 0, 4000, 3000)];
        assert_eq!(lifted(&rects, &[false, true, false], &[false; 3], r(20, 15, 960, 740)), None);
        assert_eq!(lifted(&rects, &[false, false, false], &[false; 3], r(20, 15, 960, 740)), None, "no window element: nothing");
    }

    #[test]
    fn what_is_under_the_window_already_stays_where_it_is() {
        let surface = r(0, 0, 1000, 800);
        let rects = [surface, r(400, 770, 180, 180)];
        assert_eq!(lifted(&rects, &[true, false], &[false; 2], r(20, 15, 960, 740)), None);
    }

    #[test]
    fn a_dock_s_icons_on_the_margin_stay_on_its_plate_over_the_body() {
        // Topmost first: an icon below the window's body, on its margin, the
        // dock's plate reaching the body, the window, the wallpaper.
        let surface = r(0, 0, 1000, 800);
        let body = r(20, 15, 960, 740);
        let rects = [r(400, 770, 72, 72), r(300, 745, 400, 108), surface, r(0, 0, 4000, 3000)];
        assert_eq!(lifted(&rects, &[false, false, true, false], &[false; 4], body), None, "the icon would go under the plate");
    }

    #[test]
    fn a_plate_over_the_body_keeps_its_shadow_and_icon_where_they_are() {
        // Topmost first: an icon on the margin, the plate over the body, the
        // plate's shadow, the window: the plate keeps the window off the
        // planes, so its shadow going under would change the picture for nothing.
        let surface = r(0, 0, 1000, 800);
        let body = r(20, 15, 960, 740);
        let rects = [r(400, 770, 72, 72), r(300, 745, 400, 108), r(280, 725, 440, 148), surface];
        assert_eq!(lifted(&rects, &[false, false, false, true], &[false, false, true, false], body), None);
    }

    #[test]
    fn a_shadow_over_the_body_goes_under_the_window_unless_a_plate_stays_over_it() {
        // Topmost first: the tray pill's shadow reaching into the body,
        // (a pill plate over the body,) the window's content, the wallpaper.
        let surface = r(0, 100, 1000, 800);
        let body = r(20, 115, 960, 740);
        let rects = [r(600, -100, 300, 290), surface, r(0, 0, 4000, 3000)];
        assert_eq!(lifted(&rects, &[false, true, false], &[true, false, false], body), Some(vec![1, 0, 2]), "the shadow alone goes under");
        let rects = [r(600, -100, 300, 290), r(650, 110, 100, 20), surface, r(0, 0, 4000, 3000)];
        assert_eq!(lifted(&rects, &[false, false, true, false], &[true, false, false, false], body), None, "the plate keeps the window off the planes: the shadow stays");
    }

    #[test]
    fn the_shadow_of_a_window_over_another_stays_over_it() {
        // Topmost first: the window on top (its controls, content, plate,
        // its shadow and outline reaching over the one under), then the
        // window under, which draws (its list lit under the pointer).
        let under = r(0, 0, 1000, 800);
        let body = r(0, 0, 1000, 800);
        let rects = [r(560, 210, 30, 30), r(400, 200, 600, 500), r(400, 200, 600, 500), r(370, 170, 660, 560), under, r(0, 0, 4000, 3000)];
        let own = [false, false, false, false, true, false];
        let shadow = [false, false, false, true, false, false];
        assert_eq!(lifted(&rects, &own, &shadow, body), None, "the window on top stays over it: nothing moves");
    }
}
