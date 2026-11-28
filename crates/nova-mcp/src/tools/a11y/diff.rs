// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What an act changed, in lines an agent reads instead of a screenshot:
//! elements whose role, name, states or value changed, elements that came
//! and went, and windows that opened, closed or took the focus. Elements
//! that only moved (a scroll, a relayout) are not news.

/// An element's line as `ui_tree` writes it, by its id.
pub type Line = (String, String);

/// A window: id, title, focused.
pub type Win = (u64, String, bool);

/// Lines of each kind shown at most.
const CHANGED_MAX: usize = 20;
const NEW_MAX: usize = 25;
const GONE_MAX: usize = 10;

/// What tells an element apart from itself before: the line without its
/// place (` · x,y w×h…`).
fn meaning(line: &str) -> &str {
    line.split(" · ").next().unwrap_or(line)
}

/// The elements' news between `before` and `after`.
pub fn elements(before: &[Line], after: &[Line]) -> String {
    let was = |id: &str| before.iter().find(|(i, _)| i == id).map(|(_, l)| l.as_str());
    let is = |id: &str| after.iter().any(|(i, _)| i == id);
    let changed: Vec<String> = after
        .iter()
        .filter_map(|(id, now)| was(id).filter(|old| meaning(old) != meaning(now)).map(|old| format!("{}  (was: {})", now.trim(), meaning(old).trim())))
        .collect();
    let new: Vec<&str> = after.iter().filter(|(id, _)| was(id).is_none()).map(|(_, l)| l.trim()).collect();
    let gone: Vec<&str> = before.iter().filter(|(id, _)| !is(id)).map(|(_, l)| meaning(l).trim()).collect();
    if changed.is_empty() && new.is_empty() && gone.is_empty() {
        return "Nothing changed in the window's tree (an app may tell late, or not at all: ui_tree or a screenshot to be sure).\n".into();
    }
    let mut out = String::new();
    section(&mut out, "Changed", &changed, CHANGED_MAX);
    section(&mut out, "New", &new, NEW_MAX);
    section(&mut out, "Gone", &gone, GONE_MAX);
    out
}

fn section<S: AsRef<str>>(out: &mut String, head: &str, lines: &[S], max: usize) {
    if lines.is_empty() {
        return;
    }
    out.push_str(&format!("{head} ({}):\n", lines.len()));
    for l in lines.iter().take(max) {
        out.push_str("  ");
        out.push_str(l.as_ref());
        out.push('\n');
    }
    if lines.len() > max {
        out.push_str(&format!("  …and {} more: ui_tree shows them.\n", lines.len() - max));
    }
}

/// The windows' news: opened, closed, the focus moved.
pub fn windows(before: &[Win], after: &[Win]) -> String {
    let mut out = String::new();
    for (id, title, _) in after.iter().filter(|(id, _, _)| !before.iter().any(|b| b.0 == *id)) {
        out.push_str(&format!("Window {id} «{title}» opened.\n"));
    }
    for (id, title, _) in before.iter().filter(|(id, _, _)| !after.iter().any(|a| a.0 == *id)) {
        out.push_str(&format!("Window {id} «{title}» closed.\n"));
    }
    let focus = |ws: &[Win]| ws.iter().find(|w| w.2).map(|w| w.0);
    if let (Some(id), true) = (focus(after), focus(before) != focus(after)) {
        let title = after.iter().find(|w| w.0 == id).map_or("", |w| w.1.as_str());
        out.push_str(&format!("The focus is now on window {id} «{title}».\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(id: &str, text: &str) -> Line {
        (id.into(), format!("#{id} {text}"))
    }

    #[test]
    fn states_values_and_names_are_news_and_a_move_is_not() {
        let before = [l("a", "check box \"Wi-Fi\" · 1,1 10×10"), l("b", "entry = \"\" · 1,20 10×10"), l("c", "label \"Hi\" · 1,40 9×9")];
        let after = [l("a", "check box \"Wi-Fi\" [checked] · 1,1 10×10"), l("b", "entry = \"\" · 5,90 10×10"), l("c", "label \"Hi\" · 1,40 9×9")];
        let text = elements(&before, &after);
        assert!(text.starts_with("Changed (1):\n  #a check box \"Wi-Fi\" [checked] · 1,1 10×10  (was: #a check box \"Wi-Fi\")\n"), "{text}");
        assert!(!text.contains("#b") && !text.contains("New") && !text.contains("Gone"), "{text}");
    }

    #[test]
    fn what_came_and_went_is_listed_and_bounded() {
        let before = [l("a", "push button \"Save\" · 1,1 1×1")];
        let after: Vec<Line> = (0..30).map(|i| l(&format!("n{i}"), &format!("label \"{i}\""))).collect();
        let text = elements(&before, &after);
        assert!(text.contains("New (30):\n  #n0 label \"0\"\n"), "{text}");
        assert!(text.contains("  …and 5 more: ui_tree shows them.\n"), "{text}");
        assert!(text.contains("Gone (1):\n  #a push button \"Save\"\n"), "{text}");
        assert!(elements(&before, &before).starts_with("Nothing changed"));
    }

    #[test]
    fn windows_that_open_close_and_take_the_focus() {
        let before = [(1, "Notes".to_string(), true), (2, "Old".to_string(), false)];
        let after = [(1, "Notes".to_string(), false), (3, "Save as".to_string(), true)];
        assert_eq!(windows(&before, &after), "Window 3 «Save as» opened.\nWindow 2 «Old» closed.\nThe focus is now on window 3 «Save as».\n");
        assert_eq!(windows(&before, &before), "");
    }
}
