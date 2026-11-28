// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which toolbar controls fit its width, and where they stand: pure
//! arithmetic on widths, as NSToolbar's visibility priority does it. In a
//! narrow window the search shrinks to its magnifier first, then the
//! controls go into «»» one by one by priority (sorting first, Nova and
//! the search last), the folder's name keeps at least a few letters and
//! is cut with an ellipsis, and nothing ever stands past the bar's edge.

/// Between the back and forward buttons, after them, and between the
/// groups of controls at the right (the bar's gaps as Finder's).
pub(super) const NAV_GAP: f32 = 6.0;
pub(super) const NAV_AFTER: f32 = 12.0;
pub(super) const GAP: f32 = 8.0;
/// Between the folder's name and the first control after it.
pub(super) const TITLE_GAP: f32 = 12.0;
/// The least of the folder's name kept before controls are tucked away:
/// about nine letters of the 15 px semibold title, so a short name
/// («demo», «Загрузки») stays whole and a long one keeps enough to tell
/// it from another before its «…» (a shorter name needs only its own
/// width). Seen on the stand: at 64 a 400 px window cut «demo» to
/// «sneme…» to keep one more button.
pub(super) const TITLE_MIN: f32 = 80.0;

/// A control at the right end of the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Views,
    Sort,
    /// The «⋯» action menu.
    Actions,
    /// «Спросить Nova о папке».
    Ask,
    Search,
    /// «»»: what did not fit.
    More,
}

/// How the search stands in the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Search {
    /// May shrink to its magnifier and go into «»».
    Free,
    /// Typed into or holding a query: stays a field.
    Pinned,
}

/// What the toolbar would hold: the widths it wants.
#[derive(Debug, Clone, Copy)]
pub(super) struct Want {
    /// A round button's side (back, forward, ⋯, Nova, the magnifier, «»»).
    pub button: f32,
    pub views: f32,
    pub sort: f32,
    /// The ⋯ and Nova buttons (a picker has neither).
    pub actions: bool,
    pub search: Search,
    /// The search field, and in a narrower bar.
    pub search_wide: f32,
    pub search_narrow: f32,
    /// The folder's name as wide as it is drawn.
    pub title: f32,
}

/// Where a control stands, from the bar's left edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Slot {
    pub part: Part,
    pub x: f32,
    pub w: f32,
}

/// The toolbar as it fits: the back and forward buttons or none, the
/// room for the folder's name, the controls at the right (left to right,
/// the search being a field when it is wider than a button), and what
/// went into «»».
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Fit {
    pub nav: bool,
    pub title_x: f32,
    pub title_w: f32,
    pub slots: Vec<Slot>,
    pub tucked: Vec<Part>,
}

#[cfg(test)]
impl Fit {
    pub fn slot(&self, part: Part) -> Option<Slot> {
        self.slots.iter().copied().find(|s| s.part == part)
    }
}

/// The steps a narrowing bar takes, lowest priority first: the search
/// field narrower, then its magnifier only, then sorting, the views, ⋯ and
/// Nova into «»», the magnifier last.
const STEPS: [Part; 7] = [Part::Search, Part::Search, Part::Sort, Part::Views, Part::Actions, Part::Ask, Part::Search];

/// Lay the toolbar out in a bar `room` wide.
pub(super) fn fit(room: f32, want: &Want) -> Fit {
    let b = want.button;
    // Each control's widths from widest to gone (0).
    let mut search: Vec<f32> = match want.search {
        Search::Free => vec![want.search_wide, want.search_narrow, b, 0.0],
        Search::Pinned => vec![want.search_wide, want.search_narrow],
    };
    let (views, sort) = (vec![want.views, 0.0], vec![want.sort, 0.0]);
    let (actions, ask) = if want.actions { (vec![b, 0.0], vec![b, 0.0]) } else { (vec![0.0], vec![0.0]) };
    // The level each control is at: its index in its widths.
    let mut level = [0usize; 5];
    let order = [Part::Views, Part::Sort, Part::Actions, Part::Ask, Part::Search];
    let index = |p: Part| order.iter().position(|&o| o == p).unwrap_or(0);
    let widths = |p: Part, search: &[f32]| -> Vec<f32> {
        match p {
            Part::Views => views.clone(),
            Part::Sort => sort.clone(),
            Part::Actions => actions.clone(),
            Part::Ask => ask.clone(),
            Part::Search | Part::More => search.to_vec(),
        }
    };
    let width_at = |p: Part, level: &[usize; 5], search: &[f32]| widths(p, search)[level[index(p)]];
    let wanted = |p: Part, search: &[f32]| widths(p, search)[0] > 0.0;
    let tucked_of = |level: &[usize; 5], search: &[f32]| -> Vec<Part> { order.into_iter().filter(|&p| wanted(p, search) && width_at(p, level, search) == 0.0).collect() };
    let right = |level: &[usize; 5], search: &[f32]| -> f32 {
        let mut ws: Vec<f32> = order.iter().map(|&p| width_at(p, level, search)).filter(|&w| w > 0.0).collect();
        if !tucked_of(level, search).is_empty() {
            ws.push(b);
        }
        ws.iter().sum::<f32>() + GAP * ws.len().saturating_sub(1) as f32
    };
    let nav_w = 2.0 * b + NAV_GAP + NAV_AFTER;
    let title_need = want.title.clamp(0.0, TITLE_MIN);
    let need = |nav: bool, title: f32, r: f32| (if nav { nav_w } else { 0.0 }) + title + if r > 0.0 { TITLE_GAP + r } else { 0.0 };

    let mut steps = STEPS.iter();
    while need(true, title_need, right(&level, &search)) > room {
        let Some(&p) = steps.next() else { break };
        let i = index(p);
        if level[i] + 1 < widths(p, &search).len() {
            level[i] += 1;
        }
    }
    // Still too wide (a bar narrower than the window allows): the name
    // goes, then a typed-into search narrows, then back and forward.
    let mut title = title_need;
    let mut nav = true;
    if need(nav, title, right(&level, &search)) > room {
        title = 0.0;
    }
    let over = need(nav, title, right(&level, &search)) - room;
    if over > 0.0 && want.search == Search::Pinned {
        let i = index(Part::Search);
        let w = (search[level[i]] - over).max(b);
        search[level[i]] = w;
    }
    if need(nav, title, right(&level, &search)) > room {
        nav = false;
    }
    // And if even the right end does not fit, it goes from its left.
    for p in order {
        if need(nav, title, right(&level, &search)) <= room {
            break;
        }
        let i = index(p);
        level[i] = widths(p, &search).len() - 1;
    }

    // Place the right end from the bar's right edge: «»» last.
    let tucked = tucked_of(&level, &search);
    let mut slots = Vec::new();
    let mut rx = room;
    let mut first = true;
    let mut place = |part: Part, w: f32, slots: &mut Vec<Slot>| {
        if !first {
            rx -= GAP;
        }
        first = false;
        rx -= w;
        slots.push(Slot { part, x: rx, w });
    };
    if !tucked.is_empty() && room >= b {
        place(Part::More, b, &mut slots);
    }
    for p in order.into_iter().rev() {
        let w = width_at(p, &level, &search);
        if w > 0.0 {
            place(p, w, &mut slots);
        }
    }
    slots.retain(|s| s.x >= 0.0);
    slots.reverse();
    let title_x = if nav { nav_w } else { 0.0 };
    let end = slots.first().map_or(room, |s| s.x - TITLE_GAP);
    Fit { nav, title_x, title_w: (end - title_x).max(0.0), slots, tucked }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: f32 = 36.0;

    fn want(search: Search) -> Want {
        Want { button: B, views: 4.0 * 44.0 + 4.0, sort: B + 14.0, actions: true, search, search_wide: 200.0, search_narrow: 150.0, title: 120.0 }
    }

    /// Nothing past the bar's edges, nothing over another, the name
    /// between back and forward and the controls.
    fn check(room: f32, fit: &Fit) {
        if fit.nav {
            assert!(fit.title_x <= room + 0.01, "back and forward inside at {room}: {fit:?}");
        }
        let mut last = fit.title_x + fit.title_w;
        for s in &fit.slots {
            assert!(s.x >= 0.0 && s.x + s.w <= room + 0.01, "inside the bar at {room}: {fit:?}");
            assert!(s.x + 0.01 >= last, "no overlap at {room}: {fit:?}");
            last = s.x + s.w;
        }
    }

    #[test]
    fn a_wide_bar_holds_everything_and_the_name() {
        let f = fit(900.0, &want(Search::Free));
        assert!(f.tucked.is_empty() && f.nav);
        assert_eq!(f.slots.iter().map(|s| s.part).collect::<Vec<_>>(), vec![Part::Views, Part::Sort, Part::Actions, Part::Ask, Part::Search]);
        assert_eq!(f.slot(Part::Search).unwrap().w, 200.0);
        assert!(f.title_w >= 120.0);
        check(900.0, &f);
    }

    #[test]
    fn narrowing_shrinks_the_search_then_tucks_by_priority() {
        let w = want(Search::Free);
        let mut seen = Vec::new();
        let mut room = 900.0;
        while room >= 0.0 {
            let f = fit(room, &w);
            check(room, &f);
            if f.nav && room >= 2.0 * B + NAV_GAP + NAV_AFTER + TITLE_MIN + TITLE_GAP + B {
                assert!(f.title_w + 0.01 >= TITLE_MIN, "the name keeps a few letters at {room}: {f:?}");
            }
            let key = (f.slot(Part::Search).map(|s| s.w), f.tucked.clone());
            if seen.last() != Some(&key) {
                seen.push(key);
            }
            room -= 2.0;
        }
        // The search goes narrow, then a magnifier, before anything is tucked.
        let (search_w, tucked): (Vec<_>, Vec<_>) = seen.iter().cloned().unzip();
        assert_eq!(search_w[0], Some(200.0));
        assert!(search_w.contains(&Some(150.0)) && search_w.contains(&Some(B)));
        let first_tucked = tucked.iter().position(|t| !t.is_empty()).unwrap();
        assert_eq!(search_w[first_tucked], Some(B), "the magnifier first: {seen:?}");
        assert_eq!(tucked[first_tucked], vec![Part::Sort], "sorting goes first");
        // Then one by one: views, ⋯, Nova, the magnifier.
        let orders: Vec<Vec<Part>> = tucked.iter().filter(|t| !t.is_empty()).cloned().collect();
        assert!(orders.contains(&vec![Part::Views, Part::Sort]));
        assert!(orders.contains(&vec![Part::Views, Part::Sort, Part::Actions]));
        assert!(orders.contains(&vec![Part::Views, Part::Sort, Part::Actions, Part::Ask]));
        assert!(orders.contains(&vec![Part::Views, Part::Sort, Part::Actions, Part::Ask, Part::Search]));
    }

    #[test]
    fn a_window_400_wide_keeps_back_forward_the_name_nova_and_more() {
        // 400 wide: the main area 376 between its gutters, 106 of the
        // strip's right end the window's controls.
        let room = 400.0 - 24.0 - 106.0;
        let f = fit(room, &want(Search::Free));
        check(room, &f);
        assert!(f.nav && f.title_w >= TITLE_MIN, "{f:?}");
        assert_eq!(f.slots.last().unwrap().part, Part::More, "«»» at the right end");
        assert!(!f.tucked.is_empty());
    }

    #[test]
    fn a_typed_search_stays_a_field() {
        let room = 270.0;
        let f = fit(room, &want(Search::Pinned));
        check(room, &f);
        let s = f.slot(Part::Search).expect("the field");
        assert!(s.w > B, "a field, not a magnifier: {f:?}");
        assert!(!f.tucked.contains(&Part::Search));
        for room in (0..=900).step_by(3) {
            check(room as f32, &fit(room as f32, &want(Search::Pinned)));
        }
    }

    #[test]
    fn a_picker_has_no_actions_and_a_short_name_needs_only_itself() {
        let mut w = want(Search::Free);
        w.actions = false;
        w.title = 30.0;
        for room in (0..=900).step_by(3) {
            let f = fit(room as f32, &w);
            check(room as f32, &f);
            assert!(f.slot(Part::Ask).is_none() && !f.tucked.contains(&Part::Actions));
        }
    }
}
