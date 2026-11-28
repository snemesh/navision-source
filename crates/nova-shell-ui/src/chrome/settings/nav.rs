// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the Settings window is found around in, as macOS's System Settings
//! has it: the sidebar in groups ([`SIDEBAR`]), a search field over it that
//! finds a section by its names and a single setting by its row's title
//! ([`search`]), back and forward through the sections seen, and the
//! setting a search led to lit up on its page. The window that keeps this
//! (the Settings app) hands it in as [`SettingsNav`]; without it (the
//! panel inside the compositor) the sidebar has its title and no search.

use super::*;

/// The section of the account card over the groups, as macOS tops its
/// sidebar with the account: «имя пользователя · Аккаунты и ключи», no row of its own.
pub const CARD: SectionId = SectionId::Accounts;

/// A group of the sidebar: its rows, a hairline over it, and a caption
/// under the hairline when it has one («Программы»).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavGroup {
    pub label: Option<&'static str>,
    pub rows: &'static [SectionId],
}

impl NavGroup {
    const fn of(rows: &'static [SectionId]) -> Self {
        NavGroup { label: None, rows }
    }

    pub fn contains(&self, id: &SectionId) -> bool {
        self.rows.contains(id)
    }
}

/// The sidebar under the card, as the v2 mock-up has it
/// (`docs/design/settings-macos/v2`): the network, the look, sound and
/// voice, input, the machine — then, captioned, the settings of programs.
/// A section not listed is a page under another ([`Section::parent`]) or
/// one of the Помощник's own window ([`ASSISTANT_SIDEBAR`]).
pub const SIDEBAR: &[NavGroup] = &[
    NavGroup::of(&[SectionId::Wifi, SectionId::Bluetooth, SectionId::Phone]),
    NavGroup::of(&[SectionId::Appearance, SectionId::Wallpaper, SectionId::Dock, SectionId::Monitors]),
    NavGroup::of(&[SectionId::Sounds, SectionId::Speech, SectionId::Voice, SectionId::Focus]),
    NavGroup::of(&[SectionId::Keyboard, SectionId::Mouse]),
    NavGroup::of(&[SectionId::Power, SectionId::Report]),
    NavGroup { label: Some("Программы"), rows: &[SectionId::Terminal, SectionId::Screenshots, SectionId::Assistant] },
];

/// The Помощник's own window of settings («Настройки Помощника»): its
/// sections, no card over them — what it runs on and who does what, then
/// how it behaves, what its «Итог» asks, what agents may do and how it speaks («Голос», shared
/// with Settings). Settings have no page of the Помощник: all it holds is
/// here, and a key of it ([`window_of`]) opens this window.
pub const ASSISTANT_SIDEBAR: &[NavGroup] = &[
    NavGroup::of(&[SectionId::Agents, SectionId::Roles, SectionId::Dispatcher, SectionId::Context, SectionId::Limits]),
    NavGroup::of(&[SectionId::AssistantLook, SectionId::Behavior, SectionId::Summary, SectionId::Security, SectionId::Speech]),
];

/// Which window of settings shows a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    /// Settings of the system (`nova-settings`).
    System,
    /// The Помощник's own (`nova-settings --assistant`).
    Assistant,
}

/// The window `id` is shown in: the Помощник's when its row (or the page
/// it is under) is there and not in Settings' sidebar (Голос is in both),
/// and for the old key of the Помощник's page of Settings (`assistant`).
pub fn window_of(id: SectionId) -> Window {
    let row = sidebar_row(id);
    let in_assistant = ASSISTANT_SIDEBAR.iter().any(|g| g.contains(&row));
    let in_system = row == CARD || SIDEBAR.iter().any(|g| g.contains(&row));
    if id == SectionId::Assistant || (in_assistant && !in_system) {
        Window::Assistant
    } else {
        Window::System
    }
}

/// What the window of `id` opens at for it: the Помощник's page of
/// Settings is gone, its old key opens the Помощник's window at its first
/// section (subscriptions and servers).
pub fn shown_for(id: SectionId) -> SectionId {
    if id == SectionId::Assistant {
        ASSISTANT_SIDEBAR[0].rows[0]
    } else {
        id
    }
}

/// What the window keeps of its navigation, for one frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct SettingsNav<'a> {
    /// The search field over the sidebar.
    pub search: FieldView<'a>,
    /// What it found ([`search`]), shown in place of the sidebar's groups
    /// while it holds text.
    pub results: &'a [SearchHit],
    /// Back and forward through the sections seen go anywhere.
    pub back: bool,
    pub forward: bool,
    /// The title of the row a search led to: lit on its page.
    pub highlight: Option<&'a str>,
    /// The section the window went to: its row is lit from the press on,
    /// not only once the compositor's model of it comes, so the row does
    /// not go dark for the frames between.
    pub open: Option<SectionId>,
    /// The Помощник's own window: its sidebar is [`ASSISTANT_SIDEBAR`].
    pub assistant: bool,
    /// The account card's name: the user's login; none, «Аккаунты».
    pub user: &'a str,
}

impl SettingsNav<'_> {
    /// The sidebar's groups, and whether the card tops them.
    pub fn groups(&self) -> (&'static [NavGroup], bool) {
        if self.assistant {
            (ASSISTANT_SIDEBAR, false)
        } else {
            (SIDEBAR, true)
        }
    }

    /// The row lit for `section`: its own when the sidebar has one, else
    /// the page it is under ([`sidebar_row`]).
    pub fn row_of(&self, section: SectionId) -> SectionId {
        let (groups, _) = self.groups();
        if section == CARD && !self.assistant || groups.iter().any(|g| g.contains(&section)) {
            section
        } else {
            sidebar_row(section)
        }
    }
}

/// A setting or a section the search found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchHit {
    pub section: SectionId,
    /// The row's title; the section's name when the section itself matched.
    pub label: &'static str,
    /// What brings the row into sight once its section is open: its tab or
    /// its page under the section ([`Section::deep`]); none, it is on the page.
    pub go: Option<&'static SettingsAction>,
}

/// A row on a tab or a page under a section, which the search finds
/// ([`Section::deep`]): its title, and what shows it once the section is open.
#[derive(Debug, Clone, PartialEq)]
pub struct Deep {
    pub label: &'static str,
    pub go: SettingsAction,
}

/// What the window's navigation does; the window acts on it itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavAction {
    Back,
    Forward,
    /// A press in the search field: the caret at this byte.
    Search(usize),
    /// A result, by index into [`SettingsNav::results`].
    Result(usize),
}

impl NavAction {
    pub(in crate::chrome) fn access(&self) -> Option<AccessRow> {
        match self {
            NavAction::Back => fixed(Role::Button, "Назад"),
            NavAction::Forward => fixed(Role::Button, "Вперёд"),
            NavAction::Search(_) => fixed(Role::TextField, "Поиск"),
            NavAction::Result(_) => drawn(Role::ListItem, "Найдено"),
        }
    }
}

/// The section a sidebar row stands for when `section` is open: itself, or
/// the page it is under.
pub fn sidebar_row(section: SectionId) -> SectionId {
    section_of(section).parent().unwrap_or(section)
}

/// Sections and settings `query` names, in relevance then sidebar
/// order: each word of the query is in the name, the other names or the
/// row's title, whatever the case; Ё is Е; punctuation only parts words, so
/// the keyboard's «Wi-Fi» finds «Wi‑Fi», written with U+2011.
pub fn search(query: &str) -> Vec<SearchHit> {
    let fold = |s: &str| s.to_lowercase().replace('ё', "е").chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>();
    let words: Vec<String> = fold(query).split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let matches = |text: &str| {
        let text = fold(text);
        words.iter().all(|w| text.contains(w.as_str()))
    };
    // Both windows' rows, each with the pages under it; each window keeps
    // its own ([`window_of`]).
    let rows = std::iter::once(CARD).chain(SIDEBAR.iter().chain(ASSISTANT_SIDEBAR).flat_map(|g| g.rows.iter().copied()));
    let mut order: Vec<SectionId> = Vec::new();
    for s in rows.flat_map(|s| std::iter::once(s).chain(SectionId::ALL.iter().copied().filter(move |c| section_of(*c).parent() == Some(s)))) {
        if !order.contains(&s) {
            order.push(s);
        }
    }
    let mut hits: Vec<SearchHit> = order
        .iter()
        .filter(|s| {
            let sec = section_of(**s);
            matches(&format!("{} {}", sec.name(), sec.words()))
        })
        .map(|s| SearchHit { section: *s, label: section_of(*s).name(), go: None })
        .collect();
    for s in &order {
        let sec = section_of(*s);
        let shown = sec.items().iter().map(|label| (*label, None));
        let deep = sec.deep().iter().map(|d| (d.label, Some(&d.go)));
        for (label, go) in shown.chain(deep) {
            if matches(label) && !hits.iter().any(|h| h.label == label && h.section == *s) {
                hits.push(SearchHit { section: *s, label, go });
            }
        }
    }
    // A direct match on a visible label comes before an alias of a whole section.
    // Stable sorting keeps the sidebar order among equally relevant controls.
    let exact = words.join(" ");
    hits.sort_by_key(|hit| {
        let label = fold(hit.label);
        if label == exact { 0 } else if matches(hit.label) { 1 } else { 2 }
    });
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_is_in_the_sidebar_or_under_one_that_is() {
        for &id in SectionId::ALL {
            let row = sidebar_row(id);
            let system = id != SectionId::Assistant && (row == CARD || SIDEBAR.iter().any(|g| g.contains(&row)));
            let assistant = ASSISTANT_SIDEBAR.iter().any(|g| g.contains(&row));
            assert!(system || assistant || id == SectionId::Assistant, "{}", id.key());
            assert_eq!(window_of(id) == Window::System, system, "{}: in the window of its row", id.key());
        }
        assert_eq!(sidebar_row(SectionId::Shortcuts), SectionId::Keyboard);
        assert!(!SIDEBAR.iter().any(|g| g.contains(&CARD)), "the card's section has no row besides it");
        assert_eq!(window_of(SectionId::Speech), Window::System, "Голос is in both: Settings keep it");
        assert_eq!((window_of(SectionId::Assistant), shown_for(SectionId::Assistant)), (Window::Assistant, SectionId::Agents), "the old key opens the Помощник's window");
        for key in ["agents", "roles", "limits", "behavior", "security", "summary", "assistant_look"] {
            assert_eq!(window_of(SectionId::by_key(key).unwrap()), Window::Assistant, "{key}");
        }
    }

    #[test]
    fn search_finds_sections_by_name_and_settings_by_title() {
        let hits = search("клав");
        assert_eq!(hits.first().map(|h| h.section), Some(SectionId::Keyboard), "{hits:?}");
        let cursor = search("курсор");
        assert_eq!(cursor[0].label, "Курсор");
        let position = |label| cursor.iter().position(|h| h.label == label).unwrap();
        assert!(position("Курсор на снимках") < position("Терминал"));
        let hits = search("прокрутк");
        assert!(hits.iter().any(|h| h.section == SectionId::Mouse && h.label == "Естественная прокрутка"), "{hits:?}");
        let hits = search("ТАЙЛИНГ");
        assert!(hits.iter().any(|h| h.label == "Тайлинг для новых окон"), "the case does not matter: {hits:?}");
        assert!(search("   ").is_empty() && search("ыыыы").is_empty());
        assert!(search("wifi").iter().any(|h| h.section == SectionId::Wifi), "other names too");
        assert!(search("Wi-Fi").iter().any(|h| h.section == SectionId::Wifi), "the name as a keyboard types it: its hyphen is U+2011 (#685)");
        assert!(search("wi\u{2011}fi").iter().any(|h| h.section == SectionId::Wifi), "and as it is written");
        assert!(search("-").is_empty(), "punctuation alone asks for nothing");
        assert_eq!(search("аккаунт").first().map(|h| h.section), Some(CARD), "the card's section is found too");
        assert!(search("роли").iter().any(|h| h.section == SectionId::Roles), "the Помощник's window's sections too: each window keeps its own");
        let dict = search("новое слово");
        assert!(dict.iter().any(|h| h.section == SectionId::Voice && h.go.is_some()), "a page inside a section, with the way there: {dict:?}");
    }

    #[test]
    fn a_sections_settings_are_on_its_page() {
        // What the search promises to light up is there to light up: each
        // listed title is drawn by the section's sample page.
        let t = crate::chrome::testkit::theme();
        for &id in SectionId::ALL {
            let sec = section_of(id);
            if sec.items().is_empty() {
                continue;
            }
            let s = super::super::tests::scene(&t, sec.sample());
            let texts = crate::chrome::testkit::texts(&s);
            for item in sec.items() {
                assert!(texts.contains(item), "{}: «{item}» not on its sample page", id.key());
            }
        }
    }
}
