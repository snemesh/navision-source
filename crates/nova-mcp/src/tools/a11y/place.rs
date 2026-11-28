// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which accessible app and toplevel are a NovaOS window, and how the app's
//! window coordinates become desktop pixels for `click`.
//!
//! On Wayland an app does not know where its window is, so AT-SPI's screen
//! coordinates are not to be trusted; window coordinates are, and NovaOS
//! knows where the window's content starts.

use super::element::Rect;

/// What the bus tells about an app, for matching it to a window.
#[derive(Debug, Clone, PartialEq)]
pub struct AppFacts {
    pub pid: Option<u32>,
    /// The app root's accessible name (often the program's name).
    pub name: String,
}

/// How an app was matched to a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Matched {
    Process,
    Name,
}

/// The apps that may be `window`'s, best first: the same process, then a
/// name that matches the window's app id or title.
pub fn candidates(pid: Option<u32>, app_id: &str, title: &str, apps: &[AppFacts]) -> Vec<(usize, Matched)> {
    let by_pid: Vec<(usize, Matched)> = apps.iter().enumerate().filter(|(_, a)| pid.is_some() && a.pid == pid).map(|(i, _)| (i, Matched::Process)).collect();
    if !by_pid.is_empty() {
        return by_pid;
    }
    apps.iter().enumerate().filter(|(_, a)| names_match(&a.name, app_id, title)).map(|(i, _)| (i, Matched::Name)).collect()
}

/// Lowercase letters and digits only: `org.gnome.TextEditor` → `orggnometexteditor`.
fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn names_match(app: &str, app_id: &str, title: &str) -> bool {
    let app = squash(app);
    if app.len() < 3 {
        return false;
    }
    let last = squash(app_id.rsplit('.').next().unwrap_or(app_id));
    let id = squash(app_id);
    app == last || app == id || (!last.is_empty() && (app.contains(&last) || last.contains(&app))) || squash(title).contains(&app)
}

/// A toplevel of an app (a child of its root).
#[derive(Debug, Clone, PartialEq)]
pub struct Toplevel {
    pub name: String,
    pub bounds: Option<Rect>,
    pub active: bool,
    pub visible: bool,
}

/// How well a toplevel fits the window; `None` when it cannot be it.
pub fn fit(t: &Toplevel, title: &str, content: Rect, focused: bool) -> Option<u32> {
    let name = t.name.trim();
    let title = title.trim();
    let mut score = 0;
    if !name.is_empty() && name == title {
        score += 8;
    } else if !name.is_empty() && !title.is_empty() && (title.contains(name) || name.contains(title)) {
        score += 4;
    }
    if let Some(b) = t.bounds {
        if (b.w - content.w).abs() <= 4.0 && (b.h - content.h).abs() <= 4.0 {
            score += 2;
        }
    }
    if t.active && focused {
        score += 2;
    }
    if t.visible {
        score += 1;
    }
    (score > 0).then_some(score)
}

/// The best toplevel for the window, and its score.
pub fn best_toplevel(toplevels: &[Toplevel], title: &str, content: Rect, focused: bool) -> Option<(usize, u32)> {
    let mut best: Option<(usize, u32)> = None;
    for (i, t) in toplevels.iter().enumerate() {
        if let Some(score) = fit(t, title, content, focused) {
            if best.is_none_or(|(_, b)| score > b) {
                best = Some((i, score));
            }
        }
    }
    best
}

/// The most an app's shadow may add to its toplevel, both sides together.
const SHADOW_MAX: f64 = 200.0;
/// Sizes this close are the same (rounding, a border).
const SAME: f64 = 4.0;

/// The same size, give or take [`SAME`].
fn same_size(a: &Rect, b: &Rect) -> bool {
    (a.w - b.w).abs() <= SAME && (a.h - b.h).abs() <= SAME
}

/// Window coordinates of one toplevel to desktop pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// The window's content on the desktop.
    content: Rect,
    /// The desktop point the toplevel's corner is at.
    base: (f64, f64),
    /// The toplevel's own corner in its window coordinates (usually 0,0).
    origin: (f64, f64),
    /// App pixels per desktop pixel: 1, unless the app counts in device
    /// pixels (its toplevel is clearly bigger than the content).
    factor: f64,
}

impl Place {
    /// `content` and `surface` from NovaOS (the surface takes in a shadow
    /// the app draws itself), `toplevel`: the toplevel's own bounds in its
    /// window coordinates. Its size tells what the app counts from: the
    /// content (GTK 4, Qt), the whole surface (GTK 3, Chrome — then NovaOS
    /// knows where it is, or the shadow is taken as even all round), or
    /// device pixels.
    pub fn new(content: Rect, surface: Option<Rect>, toplevel: Option<Rect>) -> Self {
        let at = |base: &Rect, t: &Rect, factor| Self { content, base: (base.x, base.y), origin: (t.x, t.y), factor };
        let Some(t) = toplevel.filter(|t| !t.is_empty()) else { return at(&content, &Rect::new(0.0, 0.0, 0.0, 0.0), 1.0) };
        if content.is_empty() || same_size(&t, &content) {
            return at(&content, &t, 1.0);
        }
        if let Some(s) = surface.filter(|s| same_size(s, &t)) {
            return at(&s, &t, 1.0);
        }
        let (rw, rh) = (t.w / content.w, t.h / content.h);
        if (rw - rh).abs() < 0.03 && (rw - 1.0).abs() > 0.15 && (0.4..=4.0).contains(&rw) {
            return at(&content, &t, rw);
        }
        let (dw, dh) = (t.w - content.w, t.h - content.h);
        if dw > 0.0 && dh > 0.0 && dw <= SHADOW_MAX && dh <= SHADOW_MAX && (dw - dh).abs() <= 16.0 {
            return at(&Rect::new(content.x - dw / 2.0, content.y - dh / 2.0, t.w, t.h), &t, 1.0);
        }
        at(&content, &t, 1.0)
    }

    /// Desktop pixels of a rectangle in the app's window coordinates.
    pub fn desktop(&self, r: Rect) -> Rect {
        let f = self.factor;
        Rect::new(self.base.0 + (r.x - self.origin.0) / f, self.base.1 + (r.y - self.origin.1) / f, r.w / f, r.h / f)
    }

    /// Whether a placed rectangle is in the window's content at all
    /// (scrolled away or clipped elements are not).
    pub fn inside(&self, placed: &Rect) -> bool {
        placed.overlaps(&self.content)
    }

    pub fn content(&self) -> Rect {
        self.content
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(pid: Option<u32>, name: &str) -> AppFacts {
        AppFacts { pid, name: name.into() }
    }

    #[test]
    fn the_same_process_wins_over_names() {
        let apps = [facts(Some(10), "gnome-text-editor"), facts(Some(20), "Google Chrome"), facts(Some(30), "chrome")];
        assert_eq!(candidates(Some(20), "google-chrome", "Docs", &apps), [(1, Matched::Process)]);
        assert_eq!(candidates(Some(99), "google-chrome", "Docs", &apps), [(1, Matched::Name), (2, Matched::Name)]);
        assert_eq!(candidates(None, "org.gnome.TextEditor", "Notes", &apps), [(0, Matched::Name)], "TextEditor is in gnome-text-editor");
        assert!(candidates(None, "foot", "~", &apps).is_empty());
    }

    #[test]
    fn names_match_app_ids_and_titles() {
        assert!(names_match("Claude", "com.anthropic.Claude", "Claude"));
        assert!(names_match("Firefox", "org.mozilla.firefox", "Mozilla Firefox"));
        assert!(names_match("Telegram", "org.telegram.desktop", "Telegram (3)"), "by the title");
        assert!(!names_match("Qt", "org.kde.kate", "Qt notes"), "too short a name");
        assert!(!names_match("gimp", "org.gnome.TextEditor", "Notes"));
    }

    fn top(name: &str, w: f64, active: bool) -> Toplevel {
        Toplevel { name: name.into(), bounds: Some(Rect::new(0.0, 0.0, w, 600.0)), active, visible: true }
    }

    #[test]
    fn the_toplevel_with_the_window_title_is_picked() {
        let content = Rect::new(100.0, 144.0, 800.0, 600.0);
        let tops = [top("Claude", 1302.0, false), top("Settings", 800.0, true), top("Claude — chat", 800.0, false)];
        assert_eq!(best_toplevel(&tops, "Claude — chat", content, false).map(|b| b.0), Some(2), "the exact title");
        assert_eq!(best_toplevel(&tops, "Untitled", content, true).map(|b| b.0), Some(1), "no title fits: the active one of the size");
        let hidden = Toplevel { name: String::new(), bounds: None, active: false, visible: false };
        assert_eq!(best_toplevel(&[hidden], "x", content, false), None);
    }

    #[test]
    fn window_coordinates_land_in_the_content() {
        let p = Place::new(Rect::new(286.0, 246.0, 1302.0, 663.0), None, Some(Rect::new(0.0, 0.0, 1302.0, 663.0)));
        assert_eq!(p.desktop(Rect::new(10.0, 20.0, 60.0, 30.0)), Rect::new(296.0, 266.0, 60.0, 30.0));
        assert!(p.inside(&p.desktop(Rect::new(10.0, 20.0, 60.0, 30.0))));
        assert!(!p.inside(&p.desktop(Rect::new(10.0, 900.0, 60.0, 30.0))), "scrolled below the window");
    }

    #[test]
    fn a_shadow_inside_the_toplevel_is_stepped_over() {
        // GTK 3 with its own title bar, seen live: 26 px of shadow a side.
        let p = Place::new(Rect::new(391.0, 213.0, 1138.0, 607.0), None, Some(Rect::new(0.0, 0.0, 1190.0, 659.0)));
        let close = p.desktop(Rect::new(1132.0, 27.0, 28.0, 28.0));
        assert_eq!((close.x, close.y), (1497.0, 214.0), "the close button is inside the content's right edge");
        let small = Place::new(Rect::new(0.0, 0.0, 300.0, 200.0), None, Some(Rect::new(0.0, 0.0, 352.0, 252.0)));
        assert_eq!(small.desktop(Rect::new(26.0, 26.0, 10.0, 10.0)), Rect::new(0.0, 0.0, 10.0, 10.0), "a small window's shadow is no scale");
    }

    #[test]
    fn an_app_counting_from_its_surface_is_placed_by_it() {
        // Chrome, seen live: the shadow is uneven (16 a side, 11 above,
        // 31 below), and NovaOS knows where the surface is.
        let content = Rect::new(423.0, 245.0, 1138.0, 607.0);
        let surface = Rect::new(407.0, 234.0, 1170.0, 649.0);
        let p = Place::new(content, Some(surface), Some(Rect::new(0.0, 0.0, 1170.0, 649.0)));
        assert_eq!(p.desktop(Rect::new(24.0, 164.0, 185.0, 22.0)), Rect::new(431.0, 398.0, 185.0, 22.0));
        // GTK 4 counts from the content: the surface does not matter.
        let p = Place::new(content, Some(surface), Some(Rect::new(0.0, 0.0, 1138.0, 607.0)));
        assert_eq!(p.desktop(Rect::new(8.0, 8.0, 10.0, 10.0)), Rect::new(431.0, 253.0, 10.0, 10.0));
    }

    #[test]
    fn a_toplevel_not_at_zero_and_device_pixels_are_undone() {
        let p = Place::new(Rect::new(100.0, 100.0, 800.0, 600.0), None, Some(Rect::new(30.0, 40.0, 1600.0, 1200.0)));
        assert_eq!(p.desktop(Rect::new(230.0, 240.0, 100.0, 50.0)), Rect::new(200.0, 200.0, 50.0, 25.0));
        let same = Place::new(Rect::new(0.0, 0.0, 800.0, 600.0), None, Some(Rect::new(0.0, 0.0, 800.0, 600.0)));
        assert_eq!(same.desktop(Rect::new(10.0, 10.0, 10.0, 10.0)), Rect::new(10.0, 10.0, 10.0, 10.0));
        let odd = Place::new(Rect::new(5.0, 6.0, 800.0, 600.0), None, Some(Rect::new(0.0, 0.0, 400.0, 900.0)));
        assert_eq!(odd.desktop(Rect::new(1.0, 2.0, 3.0, 4.0)), Rect::new(6.0, 8.0, 3.0, 4.0), "nothing to make of it: as it is");
        let none = Place::new(Rect::new(5.0, 6.0, 800.0, 600.0), None, None);
        assert_eq!(none.desktop(Rect::new(1.0, 2.0, 3.0, 4.0)), Rect::new(6.0, 8.0, 3.0, 4.0));
    }
}
