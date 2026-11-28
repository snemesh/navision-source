// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `ui_act`: do something to one element — press, focus, set its text or
//! value — by its id from `ui_tree`/`ui_find` or by its words, in one call,
//! and answer with what changed ([`super::diff`]) instead of a picture.
//!
//! At work the app does it itself over AT-SPI (Action, EditableText,
//! Component, Value); an app that cannot gets the hands at once on the
//! element's centre. In the human manner the hands do it at the human
//! pace, as a person would — what a test session or a recording should see.

use super::{
    diff::{self, Line, Win},
    element::Rect,
    find::Query,
    look::{line, locate, Window, BUDGET, SEARCH_VISITS},
    place::Place,
    walk::{walk_nodes, AccessibleSource, Kept, Limits},
};

/// What to do to an element.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Its main action: press a button, toggle a switch, open a menu item,
    /// follow a link, select a list item.
    Press,
    /// Give it the keyboard.
    Focus,
    /// Replace what a text field holds.
    SetText(String),
    /// Move a slider or spin button to a value.
    SetValue(f64),
}

impl Act {
    /// What was done, as the answer begins.
    fn verb(&self) -> &'static str {
        match self {
            Act::Press => "Pressed",
            Act::Focus => "Focused",
            Act::SetText(_) => "Filled",
            Act::SetValue(_) => "Set",
        }
    }
}

/// Which element: by its id, or the best match of words and a role.
#[derive(Debug, Clone)]
pub enum Pick {
    Id(String),
    Query(Query),
}

/// A gesture of the hands, at the manner's pace.
#[derive(Debug, Clone, PartialEq)]
pub enum Hand {
    Click(f64, f64),
    Keys(String),
    Type(String),
}

/// What is around an act: the desktop's windows, the hands, the screen.
pub trait Around {
    fn windows(&self) -> Vec<Win>;
    fn hand(&self, hand: Hand) -> Result<(), String>;
    /// Wait for the screen to settle → a few words of how it went.
    fn settle(&self) -> String;
    /// Whether the manner is a person's.
    fn human(&self) -> bool;
}

/// The action of an element's list to do for a press: the first that
/// presses, else the first there is.
pub fn pick_action(names: &[String]) -> Option<usize> {
    const PRESSING: [&str; 8] = ["click", "press", "activate", "toggle", "jump", "open", "select", "default"];
    PRESSING.iter().find_map(|p| names.iter().position(|n| n.eq_ignore_ascii_case(p))).or((!names.is_empty()).then_some(0))
}

/// Elements read at most to find the one and see what changed.
const LIMITS: Limits = Limits { depth: usize::MAX, keep: SEARCH_VISITS, visits: SEARCH_VISITS, time: BUDGET };

/// The element of `kept` that `pick` names → its index; an error lists
/// the candidates when words fit several equally.
pub(super) fn choose(kept: &[Kept], pick: &Pick, place: &Place) -> Result<usize, String> {
    match pick {
        Pick::Id(id) => {
            let gone = || format!("No element #{id} there now: it went away or the id is of another window. ui_find it again.");
            let mut same = kept.iter().enumerate().filter(|(_, k)| k.id == *id);
            match (same.next(), same.next()) {
                (None, _) => Err(gone()),
                (Some((i, _)), None) => Ok(i),
                // A walk gives unique ids (`walk::Ids`); were two to share one
                // anyway, pressing the first would press what was not named.
                (Some(_), Some(_)) => Err(format!("Several elements are #{id} now: ui_find the one by its words and act on it so.")),
            }
        }
        Pick::Query(q) => {
            // Better words first; then one that is on screen and enabled.
            let rank = |k: &Kept| {
                let shown = k.element.bounds.is_some_and(|b| place.inside(&place.desktop(b)));
                q.score(&k.element).map(|s| (s, shown as u32, !k.element.states.disabled() as u32))
            };
            let mut hits: Vec<(_, usize)> = kept.iter().enumerate().filter_map(|(i, k)| rank(k).map(|r| (r, i))).collect();
            hits.sort_by_key(|(r, _)| std::cmp::Reverse(*r));
            match hits.as_slice() {
                [] => Err("Nothing there matches those words: ui_tree shows what there is.".into()),
                [(best, _), (next, _), ..] if best == next => {
                    let same: Vec<String> = hits.iter().take_while(|(r, _)| r == best).take(8).map(|(_, j)| line(&kept[*j], place, true)).collect();
                    Err(format!("{} elements fit equally; act on one by its id:\n{}", same.len(), same.join("\n")))
                }
                [(_, i), ..] => Ok(*i),
            }
        }
    }
}

/// The lines of what an agent would see in `ui_tree`, by id.
fn lines(kept: &[Kept], place: &Place) -> Vec<Line> {
    kept.iter().filter(|k| k.element.notable()).map(|k| (k.id.clone(), line(k, place, false))).collect()
}

/// Do `act` to the element `pick` names in window `w`.
pub fn in_window<S: AccessibleSource>(src: &S, w: &Window, pick: &Pick, act: &Act, around: &dyn Around) -> Result<String, String> {
    let loc = locate(src, w)?;
    let (walked, nodes) = walk_nodes(src, &loc.top, LIMITS, loc.device, |_| true);
    let i = choose(&walked.kept, pick, &loc.place)?;
    let target = &walked.kept[i];
    let before = lines(&walked.kept, &loc.place);
    let windows = around.windows();
    let at = target.element.bounds.map(|b| loc.place.desktop(b)).filter(|b| !b.is_empty() && loc.place.inside(b));
    let role = target.element.role.as_str();
    // A disabled element is not to be pressed: its app said so. The hands would press it anyway —
    // «Разрешить» of a program's question is disabled for agents on purpose (nova-brain-app's access.rs).
    if matches!(act, Act::Press) && target.element.states.disabled() && super::element::interactive(role) {
        return Err(format!("{} is disabled: its app does not let it be pressed here. Nothing was pressed.", line(target, &loc.place, false)));
    }
    let how = if around.human() { by_hands(act, at, role, around)? } else { by_app(src, &nodes[i], act, at, role, around)? };
    let settled = around.settle();
    let (after, _) = walk_nodes(src, &loc.top, LIMITS, loc.device, |_| true);
    let mut out = format!("{} {} ({how}). {settled}\n", act.verb(), line(target, &loc.place, false));
    out.push_str(&diff::windows(&windows, &around.windows()));
    out.push_str(&diff::elements(&before, &lines(&after.kept, &loc.place)));
    Ok(out)
}

/// At work: the app does it itself; if it cannot, the hands do it at once.
fn by_app<S: AccessibleSource>(src: &S, node: &S::Node, act: &Act, at: Option<Rect>, role: &str, around: &dyn Around) -> Result<String, String> {
    match src.act(node, act) {
        Ok(how) => Ok(how),
        Err(why) => match act {
            Act::SetValue(_) => Err(format!("Could not set the value: {why}. Drag its handle with the hands.")),
            _ => by_hands(act, at, role, around).map(|how| format!("{how}, as {why}")),
        },
    }
}

/// Roles that hold other elements: their centre is whatever lies there.
/// 2026-11-14 a press by words on a chat's frame (no action of its own,
/// bounds measured at another scale) clicked the centre of what the window
/// showed — «Разрешить» of a Telegram card that had just come (#1506).
const CONTAINERS: [&str; 22] = [
    "frame", "window", "dialog", "alert", "panel", "filler", "scroll pane", "viewport", "section", "document frame", "document web",
    "application", "canvas", "layered pane", "internal frame", "split pane", "page tab list", "tool bar", "menu bar", "list", "tree", "table",
];

/// The hands on the element's centre, at the manner's pace. Never on a
/// container's: a press there lands on whatever is inside at that spot.
fn by_hands(act: &Act, at: Option<Rect>, role: &str, around: &dyn Around) -> Result<String, String> {
    if matches!(act, Act::Press | Act::Focus) && CONTAINERS.contains(&role) {
        return Err(format!(
            "It is a {role}: it holds other elements, and a click at its centre would press whatever lies there. Nothing was clicked. \
             Act on the element inside it by its id (ui_tree or ui_find in it)."
        ));
    }
    let Some(at) = at else {
        return Err("It has no place on screen to click (scrolled away, hidden or without bounds): scroll to it, or try another element.".into());
    };
    let (x, y) = at.centre();
    around.hand(Hand::Click(x, y))?;
    match act {
        Act::Press | Act::Focus => Ok("the hands clicked its centre".into()),
        Act::SetText(text) => {
            around.hand(Hand::Keys("ctrl+a".into()))?;
            if text.is_empty() {
                around.hand(Hand::Keys("backspace".into()))?;
            } else {
                around.hand(Hand::Type(text.clone()))?;
            }
            Ok("the hands clicked it, selected all and typed".into())
        }
        Act::SetValue(_) => Err("A value is set by the app, not the hands: drag its handle instead.".into()),
    }
}

/// Do `act` to a place of the shell's chrome: the hands press it (the
/// shell draws itself and has no AT-SPI); `kept` before, `after` once the
/// screen settled.
pub fn in_chrome(kept: &[Kept], pick: &Pick, act: &Act, around: &dyn Around, after: impl FnOnce() -> Vec<Kept>) -> Result<String, String> {
    let place = super::chrome::desktop();
    let i = choose(kept, pick, &place)?;
    let target = &kept[i];
    if !matches!(act, Act::Press | Act::Focus) {
        return Err("The chrome has no fields to fill: press its places, or use the tools for what they do (set_system, set_look, change_setting).".into());
    }
    let Some((x, y)) = target.element.bounds.map(|b| b.centre()) else { return Err("It has no place on screen.".into()) };
    let windows = around.windows();
    around.hand(Hand::Click(x, y))?;
    let settled = around.settle();
    let mut out = format!("{} {} (the hands clicked it). {settled}\n", act.verb(), line(target, &place, false));
    out.push_str(&diff::windows(&windows, &around.windows()));
    out.push_str(&diff::elements(&lines(kept, &place), &lines(&after(), &place)).replace("the window's tree", "the chrome"));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::a11y::{
        element::States,
        walk::{fake::Fake, App},
    };
    use std::cell::RefCell;

    fn desktop() -> Fake {
        let mut f = Fake::new();
        f.add(100, 0, "application", "gnome-text-editor", None);
        f.add(110, 100, "frame", "Notes", Some(Rect::new(0.0, 0.0, 800.0, 556.0))).states = States::of(&[States::VISIBLE, States::SHOWING, States::ACTIVE]);
        f.add(112, 110, "push button", "Save", Some(Rect::new(700.0, 8.0, 80.0, 30.0)));
        f.add(113, 110, "label", "Saved", Some(Rect::new(10.0, 8.0, 80.0, 30.0)));
        f.add(114, 110, "push button", "OK", Some(Rect::new(10.0, 60.0, 80.0, 30.0)));
        f.add(115, 110, "push button", "OK", Some(Rect::new(110.0, 60.0, 80.0, 30.0)));
        f.apps = vec![App { root: 100, pid: Some(10) }];
        f
    }

    fn notes() -> Window {
        Window { id: 4, title: "Notes".into(), app_id: "org.gnome.TextEditor".into(), pid: Some(10), content: Rect::new(100.0, 94.0, 800.0, 556.0), surface: None, focused: true, scale: 1.0, by_name: true }
    }

    #[derive(Default)]
    struct Desk {
        human: bool,
        hands: RefCell<Vec<Hand>>,
        windows: RefCell<Vec<Vec<Win>>>,
    }

    impl Around for Desk {
        fn windows(&self) -> Vec<Win> {
            let mut w = self.windows.borrow_mut();
            if w.len() > 1 {
                w.remove(0)
            } else {
                w.first().cloned().unwrap_or_default()
            }
        }
        fn hand(&self, hand: Hand) -> Result<(), String> {
            self.hands.borrow_mut().push(hand);
            Ok(())
        }
        fn settle(&self) -> String {
            "The screen settled.".into()
        }
        fn human(&self) -> bool {
            self.human
        }
    }

    fn id_of(node: u32) -> String {
        crate::tools::a11y::walk::short_id(&node)
    }

    #[test]
    fn at_work_the_app_presses_it_by_its_id_and_no_hands_move() {
        let f = desktop();
        let desk = Desk::default();
        desk.windows.borrow_mut().extend([vec![(4, "Notes".into(), true)], vec![(4, "Notes".into(), false), (9, "Save as".into(), true)]]);
        let text = in_window(&f, &notes(), &Pick::Id(id_of(112)), &Act::Press, &desk).unwrap();
        assert_eq!(f.acted.borrow().as_slice(), &[(112, Act::Press)]);
        assert!(desk.hands.borrow().is_empty(), "no hands at work");
        assert!(text.starts_with("Pressed #") && text.contains("push button \"Save\"") && text.contains("(click)"), "{text}");
        assert!(text.contains("Window 9 «Save as» opened.") && text.contains("The focus is now on window 9"), "{text}");
    }

    #[test]
    fn words_find_the_element_and_a_tie_asks_which() {
        let f = desktop();
        let desk = Desk::default();
        let save = Pick::Query(Query::new(Some("save"), Some("button")).unwrap());
        in_window(&f, &notes(), &save, &Act::Press, &desk).unwrap();
        assert_eq!(f.acted.borrow()[0].0, 112, "the button, not the label «Saved»");
        let ok = Pick::Query(Query::new(Some("OK"), None).unwrap());
        let err = in_window(&f, &notes(), &ok, &Act::Press, &desk).unwrap_err();
        assert!(err.starts_with("2 elements fit equally") && err.contains("centre 150,169") && err.contains("centre 250,169"), "{err}");
        let gone = in_window(&f, &notes(), &Pick::Id("zzzz".into()), &Act::Press, &desk).unwrap_err();
        assert!(gone.contains("ui_find it again"), "{gone}");
    }

    #[test]
    fn an_app_that_cannot_gets_the_hands_and_a_person_always_does() {
        let f = desktop();
        let desk = Desk::default();
        // A label has no action: the hands click its centre at once.
        let text = in_window(&f, &notes(), &Pick::Id(id_of(113)), &Act::Press, &desk).unwrap();
        assert_eq!(desk.hands.borrow().as_slice(), &[Hand::Click(150.0, 117.0)]);
        assert!(text.contains("the hands clicked its centre, as label has no action"), "{text}");
        let person = Desk { human: true, ..Desk::default() };
        in_window(&f, &notes(), &Pick::Id(id_of(112)), &Act::SetText("hi".into()), &person).unwrap();
        assert_eq!(person.hands.borrow().as_slice(), &[Hand::Click(840.0, 117.0), Hand::Keys("ctrl+a".into()), Hand::Type("hi".into())]);
        assert!(f.acted.borrow().is_empty(), "a person's manner never goes around the hands");
    }

    #[test]
    fn a_disabled_element_is_never_pressed() {
        // «Разрешить» of a program's question is disabled for agents; the hands must not press it either.
        let mut f = desktop();
        f.add(116, 110, "push button", "Разрешить", Some(Rect::new(10.0, 120.0, 80.0, 30.0))).states = States::of(&[States::VISIBLE, States::SHOWING]);
        for desk in [Desk::default(), Desk { human: true, ..Desk::default() }] {
            let err = in_window(&f, &notes(), &Pick::Id(id_of(116)), &Act::Press, &desk).unwrap_err();
            assert!(err.contains("is disabled") && err.contains("Nothing was pressed"), "{err}");
            assert!(desk.hands.borrow().is_empty(), "no hand moved");
        }
        assert!(f.acted.borrow().is_empty());
    }

    #[test]
    fn a_container_is_never_clicked_at_its_centre() {
        // #1506: a press by words on a chat's frame clicked a card's «Разрешить» under its centre.
        let f = desktop();
        for desk in [Desk::default(), Desk { human: true, ..Desk::default() }] {
            let err = in_window(&f, &notes(), &Pick::Id(id_of(110)), &Act::Press, &desk).unwrap_err();
            assert!(err.contains("It is a frame") && err.contains("Nothing was clicked"), "{err}");
            assert!(desk.hands.borrow().is_empty(), "no hand moved");
        }
        assert!(f.acted.borrow().is_empty());
    }

    /// Two elements whose short ids are the same: the shown ids differ,
    /// and an act by the second's id presses the second (review 25.11:
    /// four letters of a hash, ~7 shared ids in a tree of 5000).
    #[test]
    fn two_elements_with_one_short_id_are_told_apart() {
        let mut seen = std::collections::HashMap::new();
        let (a, b) = (200u32..200_000).find_map(|n| seen.insert(id_of(n), n).map(|first| (first, n))).expect("a shared short id");
        let mut f = desktop();
        f.add(a, 110, "push button", "Delete all", Some(Rect::new(10.0, 200.0, 80.0, 30.0)));
        f.add(b, 110, "push button", "Keep", Some(Rect::new(110.0, 200.0, 80.0, 30.0)));
        let loc = locate(&f, &notes()).unwrap();
        let (walked, nodes) = walk_nodes(&f, &loc.top, LIMITS, loc.device, |_| true);
        let id = |n: u32| walked.kept[nodes.iter().position(|x| *x == n).unwrap()].id.clone();
        assert_ne!(id(a), id(b), "each element its own id");
        let desk = Desk::default();
        let result = in_window(&f, &notes(), &Pick::Id(id(b)), &Act::Press, &desk);
        assert_eq!(f.acted.borrow().as_slice(), &[(b, Act::Press)], "pressed «Keep» #{}: {result:?}", id(b));
    }

    #[test]
    fn an_id_two_elements_share_is_refused_not_guessed() {
        let el = |name: &str| Kept { id: "mxju".into(), level: 0, element: crate::tools::a11y::element::Element { role: "push button".into(), name: name.into(), description: String::new(), states: Default::default(), value: None, bounds: None, children: Vec::new() }, hidden: 0 };
        let err = choose(&[el("Delete all"), el("Keep")], &Pick::Id("mxju".into()), &super::super::chrome::desktop()).unwrap_err();
        assert!(err.contains("Several elements"), "{err}");
    }

    #[test]
    fn a_press_takes_the_action_that_presses() {
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pick_action(&names(&["expand or contract", "activate"])), Some(1));
        assert_eq!(pick_action(&names(&["Click"])), Some(0));
        assert_eq!(pick_action(&names(&["showMenu"])), Some(0));
        assert_eq!(pick_action(&[]), None);
    }
}
