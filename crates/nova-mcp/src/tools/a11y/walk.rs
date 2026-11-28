// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where elements come from ([`AccessibleSource`]) and a walk down a tree of
//! them that stops at a depth, a number of elements and a time budget, and
//! says where it stopped.

use super::{
    act::Act,
    device::DevicePixels,
    element::{Element, Rect},
};
use std::{
    collections::{hash_map::DefaultHasher, HashSet},
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};

/// An app that put its tree on the accessibility bus.
#[derive(Debug, Clone, PartialEq)]
pub struct App<N> {
    pub root: N,
    /// The process that registered it, when the bus knows it.
    pub pid: Option<u32>,
}

/// Accessible elements of the apps on this desktop: AT-SPI on a live
/// session ([`super::atspi::Atspi`]), a fake in tests.
pub trait AccessibleSource {
    /// A handle of one element; hashing it gives the element's short id.
    type Node: Clone + Hash;
    /// Every app with a tree.
    fn apps(&self) -> Result<Vec<App<Self::Node>>, String>;
    /// One element and the handles of its children. Apps can hang: an
    /// implementation gives up on a call after a short timeout.
    fn element(&self, node: &Self::Node) -> Result<Element<Self::Node>, String>;
    /// The toolkit an app's root names (`Chromium`, `GTK`…), when it says.
    fn toolkit(&self, _root: &Self::Node) -> Option<String> {
        None
    }
    /// Do `act` to an element through the app itself (AT-SPI's Action,
    /// EditableText, Component, Value) → what was done, in a few words.
    /// An error: the app cannot, and the caller may use the hands instead.
    fn act(&self, _node: &Self::Node, _act: &Act) -> Result<String, String> {
        Err("this source cannot act".into())
    }
}

/// How far a walk goes.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Levels of shown elements below the root (folded ones do not count).
    pub depth: usize,
    /// Elements kept.
    pub keep: usize,
    /// Elements read, kept or not.
    pub visits: usize,
    pub time: Duration,
}

/// Levels of the real tree, whatever is folded: a guard against cycles.
const MAX_REAL_DEPTH: usize = 80;
/// Failed reads in a row that mean the app does not answer.
const MAX_FAILURES: usize = 3;

/// Why a walk did not see everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cut {
    Depth,
    Keep,
    Visits,
    Time,
    /// Reads failed: the app hangs or went away.
    Failing,
}

/// An element a walk kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    /// Short id: stable while the app keeps the element.
    pub id: String,
    /// Shown level below the root (the root is 0).
    pub level: usize,
    pub element: Element<()>,
    /// Children not walked because of the depth.
    pub hidden: usize,
}

#[derive(Debug, Default)]
pub struct Walked {
    pub kept: Vec<Kept>,
    /// Sorted, each once.
    pub cuts: Vec<Cut>,
    pub visits: usize,
}

impl Walked {
    fn cut(&mut self, cut: Cut) {
        if let Err(at) = self.cuts.binary_search(&cut) {
            self.cuts.insert(at, cut);
        }
    }
}

/// Walk down from `root`, depth first in the app's order. Hidden elements
/// are skipped with what is inside them; `keep` decides which elements get
/// a line (and a level of their own), the rest are walked through.
pub fn walk<S: AccessibleSource>(src: &S, root: &S::Node, limits: Limits, keep: impl Fn(&Element<S::Node>) -> bool) -> Walked {
    walk_in(src, root, limits, None, keep)
}

/// The nearest bounds above an element, and whether they counted in device pixels.
type Above = Option<(Rect, bool)>;

/// [`walk`], with the bounds of elements in device pixels undone on the way
/// (`device`: Chromium on a scaled monitor). The bounds kept are then all
/// in the toplevel's window coordinates.
pub fn walk_in<S: AccessibleSource>(src: &S, root: &S::Node, limits: Limits, device: Option<DevicePixels>, keep: impl Fn(&Element<S::Node>) -> bool) -> Walked {
    walk_nodes(src, root, limits, device, keep).0
}

/// [`walk_in`], with the handle of each element kept, in the same order:
/// what to act on.
pub fn walk_nodes<S: AccessibleSource>(
    src: &S,
    root: &S::Node,
    limits: Limits,
    device: Option<DevicePixels>,
    keep: impl Fn(&Element<S::Node>) -> bool,
) -> (Walked, Vec<S::Node>) {
    let start = Instant::now();
    let mut out = Walked::default();
    let mut nodes = Vec::new();
    let mut ids = Ids::default();
    let mut failures = 0;
    // (node, shown level, real depth, the nearest bounds above)
    let mut stack: Vec<(S::Node, usize, usize, Above)> = vec![(root.clone(), 0, 0, None)];
    while let Some((node, level, depth, above)) = stack.pop() {
        if out.visits >= limits.visits {
            out.cut(Cut::Visits);
            break;
        }
        if start.elapsed() > limits.time {
            out.cut(Cut::Time);
            break;
        }
        out.visits += 1;
        let mut el = match src.element(&node) {
            Ok(el) => {
                failures = 0;
                el
            }
            Err(_) => {
                failures += 1;
                if failures >= MAX_FAILURES {
                    out.cut(Cut::Failing);
                    break;
                }
                continue;
            }
        };
        if depth > 0 && !el.states.visible() {
            continue;
        }
        let mut here = above;
        if let (Some(d), Some(b)) = (device, el.bounds) {
            let (b, counted) = d.undo(b, above);
            el.bounds = Some(b);
            here = Some((b, counted));
        } else if let Some(b) = el.bounds {
            here = Some((b, false));
        }
        let shown = depth == 0 || keep(&el);
        if shown {
            if out.kept.len() >= limits.keep {
                out.cut(Cut::Keep);
                break;
            }
            out.kept.push(Kept { id: ids.take(&node), level, element: el.alone(), hidden: 0 });
            nodes.push(node.clone());
        }
        let child_level = if shown { level + 1 } else { level };
        if el.children.is_empty() {
            continue;
        }
        if child_level > limits.depth || depth + 1 > MAX_REAL_DEPTH {
            if let Some(k) = out.kept.last_mut().filter(|_| shown) {
                k.hidden = el.children.len();
            }
            out.cut(Cut::Depth);
            continue;
        }
        for child in el.children.into_iter().rev() {
            stack.push((child, child_level, depth + 1, here));
        }
    }
    (out, nodes)
}

/// The id an element gets when no other of its walk has it: four letters
/// and digits from the handle.
#[cfg(test)]
pub(super) fn short_id(node: &impl Hash) -> String {
    spell(hash_of(node), SHORT_ID)
}

/// Letters of an id most elements get: 36⁴ ≈ 1.7 M ids, short to read and
/// type; two elements of one walk that share them are told apart by [`Ids`].
const SHORT_ID: u32 = 4;

/// Letters at most of an id made longer to stay unique within a walk:
/// 36¹² is more than a 64-bit hash has, so past it only a number helps.
const LONG_ID: u32 = 12;

fn hash_of(node: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    node.hash(&mut h);
    h.finish()
}

/// The last `len` base-36 digits of `n`.
fn spell(n: u64, len: u32) -> String {
    let mut n = n % 36u64.saturating_pow(len).max(1);
    let mut id = Vec::with_capacity(len as usize);
    for _ in 0..len {
        id.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
    }
    id.reverse();
    String::from_utf8(id).unwrap_or_default()
}

/// The ids given in one walk: an element whose short id an earlier one of
/// the walk took gets a longer one of the same hash, so no two elements a
/// tool lists share an id, and an act by id cannot reach another element
/// (review 25.11: ~7 shared ids in a tree of 5000). A walk goes in the same
/// order each time, so the first keeps the short id; when it is gone, the
/// longer id names nothing and the act says so instead of guessing.
#[derive(Default)]
pub(super) struct Ids(HashSet<String>);

impl Ids {
    /// The id of `node`, unique among the ids this walk gave.
    pub(super) fn take(&mut self, node: &impl Hash) -> String {
        let h = hash_of(node);
        let mut id = (SHORT_ID..=LONG_ID).step_by(2).map(|len| spell(h, len)).find(|id| !self.0.contains(id));
        let id = id.take().unwrap_or_else(|| (2..).map(|k| format!("{}-{k}", spell(h, LONG_ID))).find(|id| !self.0.contains(id)).unwrap_or_default());
        self.0.insert(id.clone());
        id
    }
}

#[cfg(test)]
pub(super) mod fake {
    //! A tree in memory, as an app would expose it.
    use super::*;
    use crate::tools::a11y::element::{Rect, States};
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
    };

    pub struct Fake {
        pub apps: Vec<App<u32>>,
        pub nodes: HashMap<u32, Element<u32>>,
        /// Each read takes this long.
        pub slow: Duration,
        /// These fail to read.
        pub broken: Vec<u32>,
        pub reads: Cell<usize>,
        /// What every app's root says its toolkit is.
        pub toolkit: Option<String>,
        /// Acts done, in order; only interactive elements take one.
        pub acted: RefCell<Vec<(u32, Act)>>,
    }

    impl Fake {
        pub fn new() -> Self {
            Self { apps: Vec::new(), nodes: HashMap::new(), slow: Duration::ZERO, broken: Vec::new(), reads: Cell::new(0), toolkit: None, acted: RefCell::default() }
        }

        /// Add element `id` under `parent` (0: none).
        pub fn add(&mut self, id: u32, parent: u32, role: &str, name: &str, bounds: Option<Rect>) -> &mut Element<u32> {
            if parent != 0 {
                self.nodes.get_mut(&parent).expect("parent first").children.push(id);
            }
            self.nodes.insert(
                id,
                Element { role: role.into(), name: name.into(), description: String::new(), states: States::of(&[States::VISIBLE, States::SHOWING, States::ENABLED]), value: None, bounds, children: Vec::new() },
            );
            self.nodes.get_mut(&id).unwrap()
        }
    }

    impl AccessibleSource for Fake {
        type Node = u32;
        fn apps(&self) -> Result<Vec<App<u32>>, String> {
            Ok(self.apps.clone())
        }
        fn element(&self, node: &u32) -> Result<Element<u32>, String> {
            self.reads.set(self.reads.get() + 1);
            if !self.slow.is_zero() {
                std::thread::sleep(self.slow);
            }
            if self.broken.contains(node) {
                return Err(format!("{node} does not answer"));
            }
            self.nodes.get(node).cloned().ok_or_else(|| format!("no element {node}"))
        }
        fn toolkit(&self, _root: &u32) -> Option<String> {
            self.toolkit.clone()
        }
        fn act(&self, node: &u32, act: &Act) -> Result<String, String> {
            let el = self.nodes.get(node).ok_or("gone")?;
            if !crate::tools::a11y::element::interactive(&el.role) {
                return Err(format!("{} has no action", el.role));
            }
            self.acted.borrow_mut().push((*node, act.clone()));
            Ok("click".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;
    use crate::tools::a11y::element::States;

    const WIDE: Limits = Limits { depth: 10, keep: 100, visits: 1000, time: Duration::from_secs(5) };

    /// frame › panel (nameless) › [button "OK", panel › label "Deep"], hidden button.
    fn tree() -> Fake {
        let mut f = Fake::new();
        f.add(1, 0, "frame", "Win", None);
        f.add(2, 1, "panel", "", None);
        f.add(3, 2, "push button", "OK", None);
        f.add(4, 2, "panel", "", None);
        f.add(5, 4, "label", "Deep", None);
        f.add(6, 1, "push button", "Hidden", None).states = States::of(&[States::ENABLED]);
        f.add(7, 6, "label", "Inside hidden", None);
        f
    }

    fn names(w: &Walked) -> Vec<(usize, &str)> {
        w.kept.iter().map(|k| (k.level, k.element.name.as_str())).collect()
    }

    #[test]
    fn folded_containers_take_no_level_and_hidden_ones_are_skipped() {
        let f = tree();
        let w = walk(&f, &1, WIDE, |e| e.notable());
        assert_eq!(names(&w), [(0, "Win"), (1, "OK"), (1, "Deep")]);
        assert!(w.cuts.is_empty());
        assert_eq!(f.reads.get(), 6, "the hidden button's insides are never read");
    }

    #[test]
    fn depth_cuts_and_says_how_much_is_inside() {
        let mut f = tree();
        f.add(8, 3, "label", "Icon", None);
        let w = walk(&f, &1, Limits { depth: 1, ..WIDE }, |e| e.notable());
        assert_eq!(names(&w), [(0, "Win"), (1, "OK"), (1, "Deep")]);
        assert_eq!(w.kept[1].hidden, 1, "the button's label is below the depth");
        assert_eq!(w.cuts, [Cut::Depth]);
    }

    #[test]
    fn keep_and_visits_cut() {
        let f = tree();
        let w = walk(&f, &1, Limits { keep: 2, ..WIDE }, |e| e.notable());
        assert_eq!(names(&w), [(0, "Win"), (1, "OK")]);
        assert_eq!(w.cuts, [Cut::Keep]);
        let w = walk(&f, &1, Limits { visits: 2, ..WIDE }, |e| e.notable());
        assert_eq!((w.visits, w.cuts.as_slice()), (2, [Cut::Visits].as_slice()));
    }

    #[test]
    fn time_cuts_a_slow_app() {
        let mut f = tree();
        f.slow = Duration::from_millis(15);
        let w = walk(&f, &1, Limits { time: Duration::from_millis(20), ..WIDE }, |e| e.notable());
        assert_eq!(w.cuts, [Cut::Time]);
        assert!(w.visits < 6, "{}", w.visits);
    }

    #[test]
    fn a_broken_branch_is_skipped_and_a_dead_app_stops_the_walk() {
        let mut f = tree();
        f.broken = vec![3];
        let w = walk(&f, &1, WIDE, |e| e.notable());
        assert_eq!(names(&w), [(0, "Win"), (1, "Deep")]);
        let mut f2 = Fake::new();
        f2.add(1, 0, "frame", "Win", None);
        for id in 2..6 {
            f2.add(id, 1, "push button", "x", None);
        }
        f2.broken = vec![2, 3, 4, 5];
        let w = walk(&f2, &1, WIDE, |e| e.notable());
        assert_eq!(w.cuts, [Cut::Failing]);
    }

    #[test]
    fn device_pixels_are_undone_below_the_element_that_counts_in_them() {
        use crate::tools::a11y::element::Rect;
        // Chromium at ×1.5: the frame in logical pixels, the page and its
        // field in device pixels, a page without bounds between them.
        let mut f = Fake::new();
        f.add(1, 0, "frame", "Win", Some(Rect::new(0.0, 0.0, 1170.0, 649.0)));
        f.add(2, 1, "push button", "Back", Some(Rect::new(18.0, 56.0, 34.0, 34.0)));
        f.add(3, 1, "document web", "Page", Some(Rect::new(24.0, 229.5, 1707.0, 696.0)));
        f.add(4, 3, "panel", "", None);
        f.add(5, 4, "entry", "Field", Some(Rect::new(36.0, 328.5, 277.5, 33.0)));
        let at = |w: &Walked, name: &str| w.kept.iter().find(|k| k.element.name == name).and_then(|k| k.element.bounds);
        let d = DevicePixels::new(Some("Chromium"), 1.5);
        let w = walk_in(&f, &1, WIDE, d, |e| e.notable());
        assert_eq!(at(&w, "Back"), Some(Rect::new(18.0, 56.0, 34.0, 34.0)));
        assert_eq!(at(&w, "Page"), Some(Rect::new(16.0, 153.0, 1138.0, 464.0)));
        assert_eq!(at(&w, "Field"), Some(Rect::new(24.0, 219.0, 185.0, 22.0)), "under a page in device pixels, through a container without bounds");
        let plain = walk(&f, &1, WIDE, |e| e.notable());
        assert_eq!(at(&plain, "Field"), Some(Rect::new(36.0, 328.5, 277.5, 33.0)), "no device pixels: as the app says");
    }

    #[test]
    fn ids_are_short_and_stable() {
        let f = tree();
        let a = walk(&f, &1, WIDE, |e| e.notable());
        let b = walk(&f, &1, WIDE, |_| true);
        let ok = |w: &Walked| w.kept.iter().find(|k| k.element.name == "OK").unwrap().id.clone();
        assert_eq!(ok(&a), ok(&b), "the same element has the same id in every walk");
        assert_eq!(ok(&a).len(), 4);
        assert_ne!(a.kept[0].id, a.kept[1].id);
    }

    /// Of two handles with one short id, the first walked keeps it and the
    /// second gets a longer one; each walk gives them the same.
    #[test]
    fn a_short_id_taken_twice_grows_for_the_second() {
        let mut seen = std::collections::HashMap::new();
        let (a, b) = (0u32..200_000).find_map(|n| seen.insert(short_id(&n), n).map(|first| (first, n))).expect("a shared short id");
        let walk = || {
            let mut ids = Ids::default();
            (ids.take(&a), ids.take(&b))
        };
        let (ia, ib) = walk();
        assert_eq!(ia, short_id(&a));
        assert_ne!(ia, ib);
        assert_eq!(ib.len(), 6);
        assert_eq!(walk(), (ia, ib), "the same in every walk");
        let mut ids = Ids::default();
        let all: std::collections::HashSet<String> = (0..3).map(|_| ids.take(&a)).collect();
        assert_eq!(all.len(), 3, "even one handle met three times gets three ids");
    }
}
