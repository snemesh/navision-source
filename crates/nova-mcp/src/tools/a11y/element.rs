// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One accessible element as the tools see it — role, name, states, value,
//! bounds — and which of them are worth a line for an agent.

/// A rectangle: window coordinates from the app, or desktop pixels once
/// placed ([`super::place::Place`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn centre(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.x + other.w && other.x < self.x + self.w && self.y < other.y + other.h && other.y < self.y + self.h
    }
}

/// AT-SPI states (`org.a11y.atspi.Accessible.GetState`: two 32-bit words,
/// bit n is state n of `AtspiStateType`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct States(pub u64);

impl States {
    pub const ACTIVE: u32 = 1;
    pub const CHECKED: u32 = 4;
    pub const DEFUNCT: u32 = 6;
    pub const EDITABLE: u32 = 7;
    pub const ENABLED: u32 = 8;
    pub const EXPANDABLE: u32 = 9;
    pub const EXPANDED: u32 = 10;
    pub const FOCUSED: u32 = 12;
    pub const PRESSED: u32 = 20;
    pub const SELECTED: u32 = 23;
    pub const SENSITIVE: u32 = 24;
    pub const SHOWING: u32 = 25;
    pub const VISIBLE: u32 = 30;
    pub const INDETERMINATE: u32 = 32;

    /// From the two words of `GetState`.
    pub fn from_words(words: &[u32]) -> Self {
        let lo = words.first().copied().unwrap_or(0) as u64;
        let hi = words.get(1).copied().unwrap_or(0) as u64;
        Self(lo | hi << 32)
    }

    #[cfg(test)]
    pub fn of(bits: &[u32]) -> Self {
        Self(bits.iter().fold(0, |s, b| s | 1 << b))
    }

    pub fn has(&self, state: u32) -> bool {
        self.0 & (1 << state) != 0
    }

    /// On screen, or at least not hidden. An app that reports no states at
    /// all is taken at its word that the element is there.
    pub fn visible(&self) -> bool {
        self.0 == 0 || (!self.has(Self::DEFUNCT) && (self.has(Self::VISIBLE) || self.has(Self::SHOWING)))
    }

    pub fn disabled(&self) -> bool {
        self.0 != 0 && !self.has(Self::ENABLED) && !self.has(Self::SENSITIVE)
    }
}

/// An element read from an app, with handles of its children (`N`, not
/// read yet).
#[derive(Debug, Clone, PartialEq)]
pub struct Element<N> {
    /// AT-SPI role name: `push button`, `entry`, `frame`, `label`, …
    pub role: String,
    pub name: String,
    pub description: String,
    pub states: States,
    /// What a text field holds, where a slider stands; never a password.
    pub value: Option<String>,
    /// Relative to the app's toplevel window (AT-SPI window coordinates).
    pub bounds: Option<Rect>,
    pub children: Vec<N>,
}

impl<N> Element<N> {
    /// The same element without its children's handles.
    pub fn alone(&self) -> Element<()> {
        Element {
            role: self.role.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            states: self.states,
            value: self.value.clone(),
            bounds: self.bounds,
            children: Vec::new(),
        }
    }

    /// Worth a line in a tree: it says something, or can be used and is
    /// somewhere to click. Nameless panels, sections and fillers are folded
    /// away, and so are nameless buttons with no place (Chrome keeps dozens).
    pub fn notable(&self) -> bool {
        let s = self.states;
        let says = !self.name.trim().is_empty() || self.value.is_some() || [States::FOCUSED, States::CHECKED, States::SELECTED, States::PRESSED, States::EDITABLE].iter().any(|b| s.has(*b));
        says || ((interactive(&self.role) || LANDMARKS.contains(&self.role.as_str())) && self.bounds.is_some_and(|b| !b.is_empty()))
    }

    /// The states an agent acts on, in words.
    pub fn state_words(&self) -> Vec<&'static str> {
        let s = self.states;
        let mut words = Vec::new();
        for (bit, word) in [(States::FOCUSED, "focused"), (States::CHECKED, "checked"), (States::INDETERMINATE, "mixed"), (States::PRESSED, "pressed"), (States::SELECTED, "selected")] {
            if s.has(bit) {
                words.push(word);
            }
        }
        if s.has(States::EXPANDED) {
            words.push("expanded");
        } else if s.has(States::EXPANDABLE) {
            words.push("collapsed");
        }
        // An entry is editable by nature; a `text` that is (GTK's entry) is said so.
        if s.has(States::EDITABLE) && !matches!(self.role.as_str(), "entry" | "password text" | "spin button") {
            words.push("editable");
        }
        if s.disabled() && interactive(&self.role) {
            words.push("disabled");
        }
        words
    }
}

/// Roles a person clicks, types into or drags.
pub fn interactive(role: &str) -> bool {
    INTERACTIVE.contains(&role)
}

/// Role names differ between toolkits and AT-SPI versions (`push button`
/// became `button`): both are here.
const INTERACTIVE: [&str; 25] = [
    "push button", "button", "toggle button", "check box", "radio button", "menu item", "check menu item", "radio menu item", "combo box", "entry", "password text", "spin button", "slider", "scroll bar",
    "link", "page tab", "list item", "tree item", "table cell", "menu", "switch", "push button menu", "toggle", "editbar", "dial",
];

/// Roles that frame a part of the window, worth a line even without a name.
const LANDMARKS: [&str; 10] = ["frame", "window", "dialog", "alert", "menu bar", "tool bar", "page tab list", "list", "tree", "table"];

/// Text for a line: one line, at most `max` characters.
pub fn clip(text: &str, max: usize) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let mut cut: String = one.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(role: &str, name: &str, states: &[u32]) -> Element<()> {
        Element { role: role.into(), name: name.into(), description: String::new(), states: States::of(states), value: None, bounds: None, children: Vec::new() }
    }

    #[test]
    fn states_come_from_two_words() {
        let s = States::from_words(&[1 << States::FOCUSED | 1 << States::VISIBLE, 1]);
        assert!(s.has(States::FOCUSED) && s.has(States::VISIBLE) && s.has(States::INDETERMINATE));
        assert!(!s.has(States::CHECKED));
    }

    #[test]
    fn hidden_and_defunct_elements_are_not_visible() {
        assert!(States::of(&[States::SHOWING]).visible());
        assert!(States::of(&[States::VISIBLE, States::ENABLED]).visible());
        assert!(!States::of(&[States::ENABLED]).visible());
        assert!(!States::of(&[States::VISIBLE, States::DEFUNCT]).visible());
        assert!(States::default().visible(), "no states at all: taken as there");
    }

    #[test]
    fn nameless_containers_are_folded() {
        assert!(!el("panel", "", &[States::VISIBLE]).notable());
        assert!(!el("filler", "  ", &[]).notable());
        assert!(el("panel", "Sidebar", &[]).notable());
        let placed = |mut e: Element<()>| {
            e.bounds = Some(Rect::new(1.0, 1.0, 20.0, 20.0));
            e
        };
        assert!(placed(el("push button", "", &[])).notable(), "an icon button is still a button");
        assert!(placed(el("dialog", "", &[])).notable());
        assert!(!el("button", "", &[States::VISIBLE]).notable(), "a nameless button with nowhere to click");
        assert!(el("section", "", &[States::FOCUSED]).notable());
    }

    #[test]
    fn states_in_words() {
        let mut b = el("check box", "Wi-Fi", &[States::CHECKED, States::FOCUSED, States::VISIBLE, States::SENSITIVE]);
        assert_eq!(b.state_words(), ["focused", "checked"]);
        b.states = States::of(&[States::VISIBLE, States::EXPANDABLE]);
        assert_eq!(b.state_words(), ["collapsed", "disabled"]);
        b.states = States::of(&[States::VISIBLE, States::ENABLED, States::EXPANDABLE, States::EXPANDED]);
        assert_eq!(b.state_words(), ["expanded"]);
        let label = el("label", "Off", &[States::VISIBLE]);
        assert!(label.state_words().is_empty(), "a label is not disabled for being insensitive");
        let entry = el("entry", "", &[States::EDITABLE, States::ENABLED]);
        assert!(entry.state_words().is_empty(), "an entry is editable by nature");
    }

    #[test]
    fn clip_makes_one_short_line() {
        assert_eq!(clip("a\n  b\tc", 10), "a b c");
        assert_eq!(clip("абвгдеёжз", 5), "абвг…");
    }

    #[test]
    fn rect_centre_and_overlap() {
        let r = Rect::new(10.0, 20.0, 30.0, 40.0);
        assert_eq!(r.centre(), (25.0, 40.0));
        assert!(r.overlaps(&Rect::new(39.0, 59.0, 5.0, 5.0)));
        assert!(!r.overlaps(&Rect::new(40.0, 20.0, 5.0, 5.0)));
        assert!(Rect::new(0.0, 0.0, 0.0, 5.0).is_empty());
    }
}
