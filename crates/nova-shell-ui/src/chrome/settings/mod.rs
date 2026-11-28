// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Settings window, laid out as macOS System Settings: sections in a
//! glass sidebar, each section's grouped lists of rows beside it.

mod accounts;
mod agent_page;
mod agents;
mod appearance;
mod assistant;
mod context;
mod dispatcher;
mod assistant_look;
mod assistant_pages;
mod bluetooth;
mod chat_summary;
mod mouse;
mod nav;
mod dictionary;
mod displays;
mod dock;
mod focus;
mod form;
mod field_menu;
mod frame;
mod headset;
mod key_access;
mod key_slider;
mod keyboard;
mod phone;
mod picker;
mod power;
mod roles;
mod screenshots;
mod shortcuts;
mod sidebar;
mod sound_library;
mod sounds;
#[cfg(test)]
mod test_window;
pub mod speech;
mod terminal;
mod testing;
pub mod turn;
mod voice;
mod wallpaper;
mod wifi;

mod registry;
mod report;

use registry::{Body, Subpage};
use super::access::{both, drawn, fixed, Row as AccessRow};
use nova_paint::access::Role;

use super::*;
use form::{one_of, row, Group, Row, Trail};
use nova_theme::Accent;

pub use assistant::{RoleView, ROLES};
pub use bluetooth::BluetoothView;
pub use dictionary::DictView;
pub use dock::{BAR_MODES, DOCK_MODES};
pub use field_menu::{build_field_menu, FIELD_MENU};
pub use keyboard::KeyboardView;
pub use shortcuts::ShortcutsView;
pub use registry::{Section, SettingsView};
pub use nav::{search, shown_for, sidebar_row, window_of, Deep, NavAction, NavGroup, SearchHit, SettingsNav, Window, ASSISTANT_SIDEBAR, CARD, SIDEBAR};
pub(in crate::chrome) use registry::PageAction;
pub use speech::SpeechView;
pub(super) use frame::body as settings_body;
#[cfg(test)]
pub(super) use test_window::test_window;
pub use terminal::{TerminalView, TERM_CURSORS, TERM_SIZES, TERM_SPACINGS, TERM_TYPING_SPEEDS};
pub use voice::{VoiceView, VOICE_HOLD_STEPS, VOICE_PAUSE_STEPS};
pub use wifi::{WifiView, WIFI_LISTS};
pub use nova_settings::{
    section, AppearanceAction, AppearanceModel, AssistantAction, AssistantModel, BluetoothModel, MouseModel, DictAction, DictModel, DisplaysModel, DockAction, DockModel, FullAccess, KeyboardAction,
    KeyboardModel, MonitorAction, MonitorsModel, RoleModel, RolePick, SectionId, SectionModel, SettingsAction, ShortcutsModel, ShotAction, ShotsModel, SpeechAction, SpeechModel, TermChoice, TerminalAction,
    TerminalModel, VoiceAction, VoiceModel, WallpaperAction, WallpaperModel, WifiAction, WifiModel,
};

// The registry: a section is its module and a row here, in the order of
// `nova_settings`' registry.
registry::pages! {
    Appearance = appearance::Page;
    Wallpaper = wallpaper::Page;
    Dock = dock::Page;
    Mouse = mouse::Page;
    Wifi = wifi::Page;
    Bluetooth = bluetooth::Page;
    Keyboard = keyboard::Page;
    Shortcuts = shortcuts::Page;
    Assistant = assistant::Page;
    Voice = voice::Page;
    Speech = speech::Page;
    Screenshots = screenshots::Page;
    Monitors = displays::Page;
    Terminal = terminal::Page;
    Sounds = sounds::Page;
    Accounts = accounts::Page;
    Agents = agents::Page;
    Roles = roles::Page;
    Limits = assistant_pages::Limits;
    Behavior = assistant_pages::Behavior;
    Security = assistant_pages::Security;
    Summary = chat_summary::Page;
    AssistantLook = assistant_look::Page;
    Report = report::Page;
    Focus = focus::Page;
    Power = power::Page;
    Context = context::Page;
    KeyAccess = key_access::Page;
    Dispatcher = dispatcher::Page;
    Phone = phone::Page;
}

/// Geometry of the Settings window.
mod set {
    /// The band of the window controls; the sidebar's rows start under it.
    pub const TITLEBAR: f32 = 52.0;
    /// The sidebar floats this far inside the window's edge.
    pub const INSET: f32 = 8.0;
    /// The sidebar is at least this wide, wider when a name needs it.
    pub const SIDEBAR: f32 = 220.0;
    /// Margin of the sidebar's rows from its edge.
    pub const SIDE_PAD: f32 = 8.0;
    /// Padding inside a row, the same before the icon and after the name.
    pub const NAV_PAD: f32 = 8.0;
    pub const NAV_H: f32 = 28.0;
    pub const NAV_GAP: f32 = 2.0;
    pub const NAV_R: f32 = 9.0;
    pub const SIC: f32 = 20.0;
    pub const SIC_GAP: f32 = 10.0;
    pub const NAV_TEXT: f32 = 14.0;
    /// The search field at the top of the sidebar, under the title band as
    /// under macOS's window buttons: inset from the panel's sides, and this
    /// far over the card.
    pub const SEARCH_H: f32 = 28.0;
    pub const SEARCH_X: f32 = 10.0;
    pub const SEARCH_GAP: f32 = 10.0;
    /// The account card at the top of the sidebar, and its round mark.
    pub const CARD_H: f32 = 52.0;
    pub const CARD_IC: f32 = 36.0;
    /// A group's caption under its hairline («Программы»): its line with
    /// the room over and under it, as the mock-up's `.glab`.
    pub const GROUP_LABEL_H: f32 = 26.0;
    pub const GROUP_LABEL: f32 = 11.0;
    /// Between groups of the sidebar, a hairline in its middle.
    pub const GROUP_SEP: f32 = 11.0;
    /// A row of the search's results: a setting over its section.
    pub const RESULT_H: f32 = 40.0;
    /// Back and forward in the title band.
    pub const NAV_BTN: f32 = 28.0;
    pub const NAV_BTN_GAP: f32 = 6.0;
    /// From the title band to the page.
    pub const CONTENT_GAP: f32 = 14.0;
    /// Content: padding at the sides and at the bottom.
    pub const PAD_X: f32 = 28.0;
    pub const PAD_BOTTOM: f32 = 20.0;
    /// The section's title and what it holds, one line in the title band:
    /// their sizes, the gap between them, and the least room left for the
    /// second before it is dropped rather than cut to a stub.
    pub const H3: f32 = 15.0;
    pub const LEAD: f32 = 13.0;
    pub const LEAD_GAP: f32 = 8.0;
    pub const LEAD_MIN: f32 = 60.0;
    /// Between cards side by side.
    pub const GAP: f32 = 12.0;
    pub const THEMES_H: f32 = 136.0;
    pub const PREVIEW: f32 = 58.0;
    pub const KEY_H: f32 = 44.0;
    /// The line of a choice's name under its preview (themes, wallpapers).
    pub const CHOICE_LABEL_H: f32 = 22.0;
}

impl Ctx<'_, '_> {
    /// A choice's name centred under its preview, its line from `top`:
    /// bright when chosen or pointed at, secondary otherwise.
    fn choice_label(&mut self, b: RectF, top: f32, label: &str, bright: bool, m: &mut dyn Measure) {
        let st = self.ts(13.0, 500, if bright { self.text_color() } else { self.text2() });
        let label = m.ellipsize(label, b.w - 8.0, &st);
        let lw = m.text_width(&label, &st);
        self.text((b.x + (b.w - lw) / 2.0, top + (set::CHOICE_LABEL_H - 13.0 * 1.3) / 2.0), label, st);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    /// Settings open at `section`, its page as [`Section::sample`] fills it.
    pub(super) fn view(section: usize) -> SettingsView<'static> {
        SECTIONS[section].sample()
    }

    pub(super) fn scene(t: &Theme, v: SettingsView<'static>) -> Scene {
        let mut inp = input(t, &[]);
        inp.settings = Some(&v);
        build(&inp, &mut Mono)
    }

    /// The scene of `v` on a screen of `output`.
    pub(super) fn scene_on(t: &Theme, output: (f32, f32), v: SettingsView<'static>) -> Scene {
        let mut inp = input(t, &[]);
        inp.output = output;
        inp.zone = RectF::new(0.0, 0.0, output.0, output.1);
        inp.settings = Some(&v);
        build(&inp, &mut Mono)
    }

    /// The window's bottom less its padding: where content must end.
    pub(super) fn floor(s: &Scene) -> f32 {
        let win = plate(s, "settings").unwrap();
        win.y + win.h - set::PAD_BOTTOM
    }

    #[test]
    fn every_section_names_itself_with_its_own_icon() {
        let t = theme();
        for (i, sec) in SECTIONS.iter().enumerate() {
            let id = SectionId::at(i);
            // Each in its own window: the Помощник's sections in its.
            let nav = SettingsNav { assistant: window_of(id) == Window::Assistant, ..Default::default() };
            let v = view(i);
            let mut inp = input(&t, &[]);
            inp.settings = Some(&v);
            inp.settings_nav = nav.assistant.then_some(&nav);
            let s = build(&inp, &mut Mono);
            let (title, lead) = sec.heading();
            let texts = texts(&s);
            assert!(texts.contains(&title) && texts.contains(&lead), "{title}");
            if id == SectionId::Assistant {
                continue; // no row in either window: its key opens the Помощник's
            }
            let row = nav.row_of(id);
            let icon = if row == CARD { "settings-card-ic".to_string() } else { format!("settings-nav-ic-{}", row.index()) };
            assert!(plate(&s, &icon).is_some(), "{title}: its icon in the sidebar");
        }
    }

    #[test]
    fn every_section_of_the_registry_has_a_name_an_icon_and_a_page() {
        let t = theme();
        let mut keys = Vec::new();
        for (i, sec) in SECTIONS.iter().enumerate() {
            assert_eq!(SectionId::at(i).index(), i);
            assert_eq!(view(i).section(), i, "{}: its sample page is its own", sec.name());
            let (title, lead) = sec.heading();
            let key = SectionId::at(i).key();
            assert!(std::ptr::addr_eq(*sec, section_of(SectionId::at(i))), "{key}: in the order of nova_settings' registry");
            assert!(!sec.name().is_empty() && !title.is_empty() && !lead.is_empty(), "{key}");
            assert!(sec.words().split_whitespace().count() >= 2, "{key}: the command bar finds it by other names");
            keys.push(key);
            let (_, colors) = sec.icon(&t.accent);
            assert_ne!(colors, t.accent.slate, "{}: grey reads as switched off", sec.name());
            // The page draws something of its own under the header.
            let s = scene(&t, view(i));
            let side = plate(&s, "settings-side").unwrap();
            let band = plate(&s, "settings").unwrap().y + set::TITLEBAR;
            let below = s.prims.iter().filter(|p| match p {
                Prim::Text { pos, .. } => pos.1 > band && pos.0 > side.x + side.w,
                Prim::Plate { rect, .. } => rect.y > band && rect.x > side.x + side.w,
                _ => false,
            });
            assert!(below.count() > 0, "{}: an empty page", sec.name());
        }
        assert_eq!(keys.len(), SectionId::ALL.len(), "every section of the registry has its page");
    }
}
