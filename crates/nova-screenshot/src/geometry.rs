// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rectangles of the picker: a drag's selection, moving and resizing it
//! within its screen. They live in [`nova_core::area`], shared with the
//! shell's overlay automaton.

pub use nova_core::area::*;

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::Rect;
    use nova_shell_ui::handle_points;

    #[test]
    fn a_drag_makes_a_rectangle_whichever_way_it_goes() {
        assert_eq!(between((300.0, 200.0), (100.4, 50.6)), Rect::new(100.0, 51.0, 200.0, 149.0));
        assert_eq!(between((10.0, 10.0), (10.0, 10.0)).w, 0.0);
    }

    #[test]
    fn a_moved_selection_stays_on_its_screen() {
        let s = Rect::new(1920.0, 0.0, 1920.0, 1080.0);
        let r = Rect::new(2000.0, 100.0, 400.0, 300.0);
        assert_eq!(moved_within(r, 50.0, 20.0, s), Rect::new(2050.0, 120.0, 400.0, 300.0));
        assert_eq!(moved_within(r, -500.0, -500.0, s), Rect::new(1920.0, 0.0, 400.0, 300.0));
        assert_eq!(moved_within(r, 5000.0, 5000.0, s), Rect::new(3440.0, 780.0, 400.0, 300.0));
    }

    #[test]
    fn handles_move_their_edges_and_never_turn_the_selection_inside_out() {
        let r = Rect::new(100.0, 100.0, 200.0, 100.0);
        // Bottom right corner.
        assert_eq!(resized(r, 4, (400.0, 260.0)), Rect::new(100.0, 100.0, 300.0, 160.0));
        // Top middle: only the top edge.
        assert_eq!(resized(r, 1, (999.0, 50.0)), Rect::new(100.0, 50.0, 200.0, 150.0));
        // Left middle dragged past the right edge stops short of it.
        assert_eq!(resized(r, 7, (500.0, 0.0)), Rect::new(300.0 - AREA_MIN, 100.0, AREA_MIN, 100.0));
        // The handle points and the indices agree.
        let points = handle_points(r);
        assert_eq!(points[4], (300.0, 200.0));
        assert_eq!(points[7], (100.0, 150.0));
    }

    #[test]
    fn the_panel_starts_with_the_middle_of_the_screen() {
        assert_eq!(default_area(Rect::new(1920.0, 0.0, 1920.0, 1080.0)), Rect::new(2400.0, 270.0, 960.0, 540.0));
    }
}
