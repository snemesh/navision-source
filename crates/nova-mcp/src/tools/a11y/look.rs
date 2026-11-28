// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The answers of the a11y tools, over any [`AccessibleSource`]: find a
//! window's app and toplevel, walk it, and write what is there in lines an
//! agent reads — bounds in desktop pixels, ready for `click`.

use super::{
    device::DevicePixels,
    element::{clip, Element, Rect, States},
    find::Query,
    place::{best_toplevel, candidates, AppFacts, Matched, Place, Toplevel},
    walk::{walk_in, AccessibleSource, Cut, Kept, Limits, Walked},
};
use nova_ipc::WindowInfo;
use std::time::{Duration, Instant};

/// How long one answer may walk an app.
pub const BUDGET: Duration = Duration::from_secs(2);
/// Elements read at most by a search.
pub(super) const SEARCH_VISITS: usize = 5000;
/// Matches `ui_find` lists.
const FIND_MAX: usize = 25;

const HINT: &str = "Act on an element with ui_act and its #id: it tells what changed. Bounds are logical desktop pixels x,y w×h (the centre is x + w/2, y + h/2) for the hands when an app gives nothing to act on.";

/// Why there is no tree, and what to do instead.
const NO_TREE: &str = "Its app has no accessibility tree on the bus. GTK and Firefox expose one by themselves, Qt with QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1 (NovaOS starts apps with it), Chromium, Chrome and Electron only when started with ACCESSIBILITY_ENABLED=1 in their environment (NovaOS starts them so; one started before that, or while the accessibility bus was down, has none until it is restarted — ask the user before restarting their browser), NovaOS's own apps while an assistive client listens (these tools ask; a NovaOS app older than this one has none); games have none. Use screenshot to see it instead.";

/// Why a window of a nested desk is not looked for by name.
const NOT_ON_THIS_BUS: &str = "Its process has no accessibility tree on the bus these tools read, and that bus is the user's, not this \
testing desktop's: an app of the same name there is the user's own window, not this one, so it is not used. Use screenshot to see the \
window, and click with text or shot to act on it.";

/// A NovaOS window, as far as the tools need it.
#[derive(Debug, Clone)]
pub struct Window {
    pub id: u64,
    pub title: String,
    pub app_id: String,
    pub pid: Option<u32>,
    /// The app's area on the desktop.
    pub content: Rect,
    /// The app's surface on the desktop, its own shadow included.
    pub surface: Option<Rect>,
    pub focused: bool,
    /// The scale of its monitor (1 when unknown).
    pub scale: f64,
    /// Whether an app may be taken for it by name when its process has no
    /// tree on the bus: not when the bus is the user's and the window is on
    /// a nested desk, where a same-named app is the user's own (#1170).
    pub by_name: bool,
}

impl From<&WindowInfo> for Window {
    fn from(w: &WindowInfo) -> Self {
        let rect = |f: nova_ipc::Frame| Rect::new(f.x as f64, f.y as f64, f.w as f64, f.h as f64);
        Self { id: w.id, title: w.title.clone(), app_id: w.app_id.clone(), pid: w.pid, content: rect(w.content.unwrap_or(w.frame)), surface: w.surface.map(rect), focused: w.focused, scale: 1.0, by_name: true }
    }
}

/// A window's toplevel in its app's tree.
pub struct Located<N> {
    pub app: String,
    pub pid: Option<u32>,
    pub matched: Matched,
    pub top: N,
    pub place: Place,
    /// Chromium's device pixels to undo while walking.
    pub device: Option<DevicePixels>,
}

/// The app and toplevel that are `w`: same process first, then names.
pub fn locate<S: AccessibleSource>(src: &S, w: &Window) -> Result<Located<S::Node>, String> {
    let start = Instant::now();
    let apps = src.apps().map_err(|e| format!("the accessibility registry does not answer: {e}"))?;
    let mut facts: Vec<AppFacts> = apps.iter().map(|a| AppFacts { pid: a.pid, name: String::new() }).collect();
    let mut found = candidates(w.pid, &w.app_id, &w.title, &facts);
    let mut roots: Vec<Option<Element<S::Node>>> = vec![None; apps.len()];
    if found.is_empty() && !w.by_name {
        return Err(format!("Window {} «{}» ({}): {NOT_ON_THIS_BUS}", w.id, w.title, w.app_id));
    }
    if found.is_empty() {
        // No process to go by: read the apps' names (a hung one is skipped).
        for (i, app) in apps.iter().enumerate() {
            if start.elapsed() > BUDGET {
                break;
            }
            if let Ok(root) = src.element(&app.root) {
                facts[i].name = root.name.clone();
                roots[i] = Some(root);
            }
        }
        found = candidates(w.pid, &w.app_id, &w.title, &facts);
    }
    let not_found = || format!("Window {} «{}» ({}): {NO_TREE}", w.id, w.title, w.app_id);
    let mut best: Option<(u32, Located<S::Node>, S::Node)> = None;
    for (i, matched) in found {
        let Some(root) = roots[i].take().or_else(|| src.element(&apps[i].root).ok()) else { continue };
        let tops: Vec<(S::Node, Toplevel)> = root
            .children
            .iter()
            .filter_map(|n| src.element(n).ok().map(|e| (n.clone(), Toplevel { name: e.name, bounds: e.bounds, active: e.states.has(States::ACTIVE), visible: e.states.visible() })))
            .collect();
        let shapes: Vec<Toplevel> = tops.iter().map(|(_, t)| t.clone()).collect();
        let Some((at, score)) = best_toplevel(&shapes, &w.title, w.content, w.focused) else { continue };
        if best.as_ref().is_none_or(|(b, _, _)| score > *b) {
            let (top, shape) = tops[at].clone();
            let place = Place::new(w.content, w.surface, shape.bounds);
            best = Some((score, Located { app: root.name.clone(), pid: apps[i].pid, matched, top, place, device: None }, apps[i].root.clone()));
        }
        if score >= 8 || start.elapsed() > BUDGET {
            break;
        }
    }
    let (_, mut loc, root) = best.ok_or_else(not_found)?;
    if w.scale > 1.0 {
        loc.device = DevicePixels::new(src.toolkit(&root).as_deref(), w.scale);
    }
    Ok(loc)
}

/// `ui_tree`: the window's elements, indented by level.
pub fn tree<S: AccessibleSource>(src: &S, w: &Window, depth: usize, max: usize) -> Result<String, String> {
    let loc = locate(src, w)?;
    let limits = Limits { depth, keep: max, visits: (max * 20).clamp(500, SEARCH_VISITS), time: BUDGET };
    let walked = walk_in(src, &loc.top, limits, loc.device, |e| e.notable());
    let mut out = header(w, &loc);
    for k in &walked.kept {
        out.push_str(&"  ".repeat(k.level));
        out.push_str(&line(k, &loc.place, false));
        out.push('\n');
    }
    out.push_str(&footer(&walked, max));
    Ok(out)
}

/// `ui_find`: the elements that match, best first.
pub fn find<S: AccessibleSource>(src: &S, w: &Window, query: &Query) -> Result<String, String> {
    let loc = locate(src, w)?;
    let limits = Limits { depth: usize::MAX, keep: SEARCH_VISITS, visits: SEARCH_VISITS, time: BUDGET };
    let walked = walk_in(src, &loc.top, limits, loc.device, |e| query.score(e).is_some());
    let mut hits: Vec<(u32, &Kept)> = walked.kept.iter().filter_map(|k| query.score(&k.element).map(|s| (s, k))).collect();
    hits.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    let mut out = header(w, &loc);
    if hits.is_empty() {
        out.push_str("Nothing matches. Try other words, ui_tree to see what is there, or a screenshot.\n");
    } else {
        out.push_str(&format!("{} match{}, best first:\n", hits.len(), if hits.len() == 1 { "" } else { "es" }));
    }
    for (_, k) in hits.iter().take(FIND_MAX) {
        out.push_str(&line(k, &loc.place, true));
        out.push('\n');
    }
    if hits.len() > FIND_MAX {
        out.push_str(&format!("…and {} more: say more precisely.\n", hits.len() - FIND_MAX));
    }
    out.push_str(&footer(&Walked { cuts: walked.cuts.into_iter().filter(|c| *c != Cut::Keep).collect(), ..Walked::default() }, 0));
    Ok(out)
}

/// `ui_focused`: the element with keyboard focus in window `w`.
pub fn focused<S: AccessibleSource>(src: &S, w: &Window) -> Result<String, String> {
    let loc = locate(src, w)?;
    let limits = Limits { depth: usize::MAX, keep: SEARCH_VISITS, visits: SEARCH_VISITS, time: BUDGET };
    let walked = walk_in(src, &loc.top, limits, loc.device, |e| e.states.has(States::FOCUSED));
    let mut out = header(w, &loc);
    // The deepest focused element: a focused container holds the real one.
    match walked.kept.iter().rev().find(|k| k.element.states.has(States::FOCUSED)) {
        Some(k) => {
            out.push_str("Keyboard focus (type_text goes here):\n");
            out.push_str(&line(k, &loc.place, true));
            out.push('\n');
        }
        None => out.push_str("No element reports keyboard focus: the app may not tell. Take a screenshot to see where the caret is.\n"),
    }
    out.push_str(&footer(&Walked { cuts: walked.cuts.into_iter().filter(|c| *c != Cut::Keep).collect(), ..Walked::default() }, 0));
    Ok(out)
}

fn header<N>(w: &Window, loc: &Located<N>) -> String {
    let pid = loc.pid.map_or(String::new(), |p| format!(", pid {p}"));
    let how = match loc.matched {
        Matched::Process => "found by its process",
        Matched::Name => "found by name: may be another window of the same app",
    };
    let c = loc.place.content();
    format!("Window {} «{}» ({}), content at {}: accessible app «{}»{pid}, {how}.\n{HINT}\n", w.id, w.title, w.app_id, bounds(&c), loc.app)
}

/// `#id role "name" [states] = "value" · x,y w×h`, with the centre when asked.
pub(super) fn line(k: &Kept, place: &Place, centre: bool) -> String {
    let e = &k.element;
    let mut s = format!("#{} {}", k.id, e.role);
    if !e.name.trim().is_empty() {
        s.push_str(&format!(" \"{}\"", clip(&e.name, 80)));
    }
    if !e.description.trim().is_empty() && e.description.trim() != e.name.trim() {
        s.push_str(&format!(" ({})", clip(&e.description, 60)));
    }
    let states = e.state_words();
    if !states.is_empty() {
        s.push_str(&format!(" [{}]", states.join(", ")));
    }
    if let Some(v) = &e.value {
        s.push_str(&format!(" = \"{}\"", clip(v, 60)));
    }
    match e.bounds.filter(|b| !b.is_empty()) {
        Some(b) => {
            let d = place.desktop(b);
            s.push_str(&format!(" · {}", bounds(&d)));
            if !place.inside(&d) {
                s.push_str(" · outside the window (scroll to it)");
            } else if centre {
                let (x, y) = d.centre();
                s.push_str(&format!(" · centre {},{}", x.round() as i64, y.round() as i64));
            }
        }
        None => s.push_str(" · no bounds"),
    }
    if k.hidden > 0 {
        s.push_str(&format!(" · +{} inside", k.hidden));
    }
    s
}

/// `x,y w×h`, whole pixels.
fn bounds(r: &Rect) -> String {
    let n = |v: f64| v.round() as i64;
    format!("{},{} {}×{}", n(r.x), n(r.y), n(r.w), n(r.h))
}

/// Where a walk stopped, and what to do about it.
fn footer(w: &Walked, max: usize) -> String {
    let mut out = String::new();
    for cut in &w.cuts {
        let why = match cut {
            Cut::Depth => "deeper elements are not shown (+N inside): ui_tree with a bigger depth, or ui_find".to_string(),
            Cut::Keep => format!("stopped at {max} elements (max_nodes): raise it, or ui_find for something specific"),
            Cut::Visits => "too many elements to read them all: ui_find for something specific".to_string(),
            Cut::Time => format!("the {} s budget ran out (a big or slow tree): ui_find, or a smaller depth", BUDGET.as_secs()),
            Cut::Failing => "the app stopped answering".to_string(),
        };
        out.push_str(&format!("Truncated: {why}.\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::a11y::walk::{fake::Fake, App};

    /// Two apps: a text editor (pid 10) with two toplevels, and a hung one.
    fn desktop() -> Fake {
        let mut f = Fake::new();
        f.add(100, 0, "application", "gnome-text-editor", None);
        f.add(101, 100, "frame", "Settings", Some(Rect::new(0.0, 0.0, 400.0, 300.0)));
        f.add(110, 100, "frame", "Notes — Text Editor", Some(Rect::new(0.0, 0.0, 800.0, 556.0))).states = States::of(&[States::VISIBLE, States::SHOWING, States::ACTIVE]);
        f.add(111, 110, "panel", "", Some(Rect::new(0.0, 0.0, 800.0, 556.0)));
        f.add(112, 111, "push button", "Save", Some(Rect::new(700.0, 8.0, 80.0, 30.0)));
        f.add(113, 111, "entry", "", Some(Rect::new(10.0, 50.0, 780.0, 30.0))).value = Some("hello world".into());
        f.nodes.get_mut(&113).unwrap().states = States::of(&[States::VISIBLE, States::SHOWING, States::ENABLED, States::EDITABLE, States::FOCUSED]);
        f.add(114, 111, "push button", "Save as…", Some(Rect::new(600.0, 900.0, 80.0, 30.0)));
        f.add(115, 111, "check box", "Wrap lines", Some(Rect::new(10.0, 100.0, 120.0, 24.0))).states = States::of(&[States::VISIBLE, States::ENABLED, States::CHECKED]);
        f.add(200, 0, "application", "hung", None);
        f.broken = vec![200];
        f.apps = vec![App { root: 200, pid: Some(20) }, App { root: 100, pid: Some(10) }];
        f
    }

    fn notes(pid: Option<u32>) -> Window {
        Window { id: 4, title: "Notes — Text Editor".into(), app_id: "org.gnome.TextEditor".into(), pid, content: Rect::new(100.0, 94.0, 800.0, 556.0), surface: None, focused: true, scale: 1.0, by_name: true }
    }

    #[test]
    fn a_window_is_found_by_process_then_by_name() {
        let f = desktop();
        let loc = locate(&f, &notes(Some(10))).unwrap();
        assert_eq!((loc.top, loc.matched, loc.app.as_str()), (110, Matched::Process, "gnome-text-editor"));
        let loc = locate(&f, &notes(None)).unwrap();
        assert_eq!((loc.top, loc.matched), (110, Matched::Name), "the hung app is skipped");
        let err = locate(&f, &Window { app_id: "foot".into(), title: "~".into(), ..notes(Some(99)) }).err().unwrap();
        assert!(err.contains("no accessibility tree") && err.contains("screenshot"), "{err}");
    }

    #[test]
    fn a_nested_desks_window_never_takes_the_users_same_named_app() {
        // #1170: the stand's window (pid 99) has no tree on the user's bus,
        // where the user's own editor (pid 10) has the same name.
        let f = desktop();
        let stand = Window { by_name: false, ..notes(Some(99)) };
        let err = locate(&f, &stand).err().expect("the user's window was taken for the stand's");
        assert!(err.contains("the user's own window") && err.contains("screenshot"), "{err}");
        let loc = locate(&f, &Window { by_name: false, ..notes(Some(10)) }).unwrap();
        assert_eq!(loc.matched, Matched::Process, "its own process is still found");
    }

    #[test]
    fn the_tree_is_indented_with_desktop_bounds() {
        let text = tree(&desktop(), &notes(Some(10)), 6, 300).unwrap();
        assert!(text.starts_with("Window 4 «Notes — Text Editor» (org.gnome.TextEditor), content at 100,94 800×556: accessible app «gnome-text-editor», pid 10, found by its process.\n"), "{text}");
        let lines: Vec<&str> = text.lines().skip(2).collect();
        assert_eq!(lines.len(), 5, "{text}");
        assert!(lines[0].starts_with('#') && lines[0].contains(" frame \"Notes — Text Editor\" · 100,94 800×556"), "{text}");
        assert!(lines[1].starts_with("  #") && lines[1].ends_with(" push button \"Save\" · 800,102 80×30"), "the nameless panel is folded: {text}");
        assert!(lines[2].ends_with(" entry [focused] = \"hello world\" · 110,144 780×30"), "{text}");
        assert!(lines[3].ends_with(" · outside the window (scroll to it)"), "{text}");
        assert!(lines[4].ends_with(" check box \"Wrap lines\" [checked] · 110,194 120×24"), "{text}");
        assert!(!text.contains("Truncated"), "{text}");
    }

    #[test]
    fn a_small_tree_says_it_is_truncated() {
        let text = tree(&desktop(), &notes(Some(10)), 0, 300).unwrap();
        assert!(text.contains(" · +1 inside") && text.contains("Truncated: deeper elements"), "{text}");
        let text = tree(&desktop(), &notes(Some(10)), 6, 2).unwrap();
        assert!(text.contains("Truncated: stopped at 2 elements (max_nodes)"), "{text}");
    }

    #[test]
    fn find_lists_best_matches_with_their_centres() {
        let q = Query::new(Some("save"), None).unwrap();
        let text = find(&desktop(), &notes(Some(10)), &q).unwrap();
        let lines: Vec<&str> = text.lines().skip(2).collect();
        assert_eq!(lines[0], "2 matches, best first:", "{text}");
        assert!(lines[1].ends_with(" push button \"Save\" · 800,102 80×30 · centre 840,117"), "{text}");
        assert!(lines[2].contains("\"Save as…\""), "{text}");
        let q = Query::new(Some("hello"), Some("entry")).unwrap();
        assert!(find(&desktop(), &notes(Some(10)), &q).unwrap().contains("= \"hello world\" · 110,144 780×30 · centre 500,159"));
        let q = Query::new(Some("nothing like it"), None).unwrap();
        assert!(find(&desktop(), &notes(Some(10)), &q).unwrap().contains("Nothing matches"));
    }

    #[test]
    fn chromium_on_a_scaled_monitor_is_placed_in_logical_pixels() {
        // Chromium at ×1.5 in a headless NovaOS (check-a11y at --scale 1.5):
        // the frame is the surface, the page and its field came ×1.5.
        let mut f = Fake::new();
        f.toolkit = Some("Chromium".into());
        f.add(300, 0, "application", "Google Chrome", None);
        f.add(301, 300, "frame", "Web check", Some(Rect::new(0.0, 0.0, 1170.0, 649.0))).states = States::of(&[States::VISIBLE, States::SHOWING, States::ACTIVE]);
        f.add(302, 301, "document web", "Web check", Some(Rect::new(24.0, 229.5, 1707.0, 696.0)));
        f.add(303, 302, "entry", "", Some(Rect::new(36.0, 328.5, 277.5, 33.0))).value = Some("typed text".into());
        f.nodes.get_mut(&303).unwrap().states = States::of(&[States::VISIBLE, States::SHOWING, States::ENABLED, States::EDITABLE, States::FOCUSED]);
        f.apps = vec![App { root: 300, pid: Some(30) }];
        let w = |scale| Window {
            id: 2,
            title: "Web check".into(),
            app_id: "chromium-browser".into(),
            pid: Some(30),
            content: Rect::new(423.0, 245.0, 1138.0, 607.0),
            surface: Some(Rect::new(407.0, 235.0, 1170.0, 649.0)),
            focused: true,
            scale,
            by_name: true,
        };
        let text = focused(&f, &w(1.5)).unwrap();
        assert!(text.contains("= \"typed text\" · 431,454 185×22 · centre 524,465"), "{text}");
        let text = tree(&f, &w(1.5), 6, 300).unwrap();
        assert!(text.contains("document web \"Web check\" · 423,388 1138×464"), "the page fills the content's bottom: {text}");
        let text = focused(&f, &w(1.0)).unwrap();
        assert!(text.contains("· 443,564 278×33"), "at ×1 the app's numbers stand: {text}");
    }

    #[test]
    fn focused_is_the_deepest_focused_element() {
        let mut f = desktop();
        f.nodes.get_mut(&111).unwrap().states = States::of(&[States::VISIBLE, States::FOCUSED]);
        let text = focused(&f, &notes(Some(10))).unwrap();
        assert!(text.contains("Keyboard focus (type_text goes here):\n#"), "{text}");
        assert!(text.contains(" entry [focused] = \"hello world\""), "{text}");
        f.nodes.get_mut(&113).unwrap().states = States::of(&[States::VISIBLE]);
        f.nodes.get_mut(&111).unwrap().states = States::of(&[States::VISIBLE]);
        assert!(focused(&f, &notes(Some(10))).unwrap().contains("No element reports keyboard focus"));
    }

    #[test]
    fn windows_from_the_compositor_use_the_content_rect() {
        let info: WindowInfo = serde_json::from_value(serde_json::json!({
            "id": 3, "title": "t", "app_id": "a", "workspace": 1, "frame": { "x": 10.0, "y": 50.0, "w": 800.0, "h": 600.0 },
            "focused": true, "maximized": false, "builtin": false, "content": { "x": 10.0, "y": 94.0, "w": 800.0, "h": 556.0 }, "pid": 7,
            "surface": { "x": -16.0, "y": 70.0, "w": 852.0, "h": 608.0 },
        }))
        .unwrap();
        let w = Window::from(&info);
        assert_eq!((w.content, w.pid), (Rect::new(10.0, 94.0, 800.0, 556.0), Some(7)));
        assert_eq!(w.surface, Some(Rect::new(-16.0, 70.0, 852.0, 608.0)));
        let mut old = info.clone();
        old.content = None;
        assert_eq!(Window::from(&old).content, Rect::new(10.0, 50.0, 800.0, 600.0), "an older compositor: the frame");
    }
}
