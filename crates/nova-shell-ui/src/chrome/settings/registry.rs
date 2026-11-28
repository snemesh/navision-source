// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a section of Settings is to the window around it: [`Section`]
//! names it in the sidebar and over its page, [`SettingsView`] is its page
//! for one frame — the section's own view type behind one face.
//!
//! What a page is made of and what its controls do is data in
//! `nova_settings` ([`SectionModel`], [`SettingsAction`]), so the model can
//! come from the compositor in this process or over its socket. Here a
//! section is a unit type with [`Section`], its model drawn ([`Body`]),
//! and its actions as a person and the pointer meet them ([`PageAction`]).
//! The registry in `mod.rs` lists them, one row each.

use super::*;

/// One section of Settings: who it is, for the sidebar, the header over its
/// page, agents and tests. Drawing is its view's ([`Body`]).
pub trait Section: Sync {
    /// Its row in the sidebar.
    fn name(&self) -> &'static str;
    /// Other names the command bar finds it by, in both languages.
    fn words(&self) -> &'static str;
    /// The title over its page and the line under it.
    fn heading(&self) -> (&'static str, &'static str);
    /// Its icon and the colours of the squircle under it.
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]);
    /// The page it is under, opened from a row there («›»); none: a row
    /// of the sidebar.
    fn parent(&self) -> Option<SectionId> {
        None
    }
    /// The titles of its rows the search finds ([`super::nav::search`]):
    /// each is lit on its page when the search leads there.
    fn items(&self) -> &'static [&'static str] {
        &[]
    }
    /// Rows the search finds on its other tabs and on pages opened inside
    /// it (the dictionary of Диктовка): each with what brings it into sight.
    fn deep(&self) -> &'static [super::nav::Deep] {
        &[]
    }
    /// Its page with example values: what the tests draw.
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static>;
}

/// A section's view drawn as its page, inside `area` (its left, top, width
/// and the height left down to the window's bottom).
pub(in crate::chrome) trait Body {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure);
    /// A page open inside the section (its dictionary, a device): the
    /// title band says «Раздел › Страница» and the section's name goes back.
    fn subpage(&self) -> Option<Subpage<'_>> {
        None
    }
}

/// A page open inside a section ([`Body::subpage`]): its title and the
/// line after it in the title band, and what closes it — a press on the
/// section's name there, or «‹».
#[derive(Debug, Clone, PartialEq)]
pub struct Subpage<'a> {
    pub title: &'a str,
    pub lead: &'a str,
    pub up: Action,
}

/// The open section's page for one frame: which section, and its own view.
/// Made with `From` of that view (`DockModel { .. }.into()`), so the view
/// and the section cannot disagree.
pub struct SettingsView<'a> {
    section: usize,
    body: Box<dyn Body + 'a>,
}

impl<'a> SettingsView<'a> {
    pub(in crate::chrome) fn new(section: usize, body: impl Body + 'a) -> Self {
        SettingsView { section, body: Box::new(body) }
    }

    /// Where the section is in [`SECTIONS`].
    pub fn section(&self) -> usize {
        self.section
    }

    pub(in crate::chrome) fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        self.body.draw(c, area, m);
    }

    pub(in crate::chrome) fn subpage(&self) -> Option<Subpage<'_>> {
        self.body.subpage()
    }
}

/// A section's own controls: what each is to a person and to the pointer.
pub(in crate::chrome) trait PageAction {
    /// Its role and label for screen readers and agents ([`super::super::access`]);
    /// `backdrop` when the place is a whole-window layer behind a menu.
    fn access(&self, backdrop: bool) -> Option<AccessRow>;
    /// It looks different under the pointer ([`super::super::highlights`]).
    fn highlights(&self) -> bool {
        true
    }
    /// A glass button that acts when let go ([`super::super::pressable`]).
    fn pressable(&self) -> bool {
        false
    }
}

/// The window's sections in the order of the sidebar — `Id = module::Page`
/// for every [`SectionId`] of `nova_settings`' registry: [`SECTIONS`] and
/// [`section_of`]. The `match` names every section, so one missing here
/// does not build.
macro_rules! pages {
    ($($id:ident = $page:expr;)*) => {
        /// Every section, in the order of the sidebar.
        pub static SECTIONS: &[&dyn Section] = &[$(&$page),*];

        /// What the window shows of section `id`.
        pub fn section_of(id: SectionId) -> &'static dyn Section {
            match id { $(SectionId::$id => &$page),* }
        }
    };
}
pub(super) use pages;

/// A section's own actions, as [`PageAction`]: they are in `nova_settings`,
/// what they look like to a person is the window's.
macro_rules! page_actions {
    ($($id:ident($act:ty)),* $(,)?) => {
        $(
            impl From<$act> for Action {
                fn from(a: $act) -> Self {
                    Action::Settings(SettingsAction::$id(a))
                }
            }
        )*

        /// The section's own action of `a`.
        fn page(a: &SettingsAction) -> Option<&dyn PageAction> {
            match a {
                SettingsAction::Open | SettingsAction::OpenAt(_) | SettingsAction::Close | SettingsAction::Section(_) => None,
                SettingsAction::Toggle(_) | SettingsAction::Set(..) | SettingsAction::Let(_) | SettingsAction::System(_) | SettingsAction::JoinNetwork(_) | SettingsAction::JoinHidden | SettingsAction::Key(_) => None,
                SettingsAction::Zoom(..) => None,
                $(SettingsAction::$id(a) => Some(a as &dyn PageAction),)*
            }
        }
    };
}

page_actions! {
    Appearance(AppearanceAction),
    Wallpaper(WallpaperAction),
    Dock(DockAction),
    Wifi(WifiAction),
    Bluetooth(nova_settings::BluetoothAction),
    Keyboard(KeyboardAction),
    Assistant(AssistantAction),
    Voice(VoiceAction),
    Speech(SpeechAction),
    Screenshots(ShotAction),
    Monitors(MonitorAction),
    Terminal(TerminalAction),
    Sounds(nova_settings::SoundsAction),
    Accounts(nova_settings::AccountsAction),
    Agents(nova_settings::AgentsAction),
    Roles(nova_settings::RolesAction),
    AssistantLook(nova_settings::AssistantLookAction),
    Report(nova_settings::ReportAction),
    Focus(nova_settings::FocusAction),
    Context(nova_settings::ContextAction),
    Dispatcher(nova_settings::dispatcher::DispatcherAction),
    Phone(nova_settings::phone::PhoneAction),
}

impl From<DictAction> for Action {
    fn from(a: DictAction) -> Self {
        VoiceAction::Dict(a).into()
    }
}

/// A model is its section's page: its view drawn from it.
impl<'a> From<&'a SectionModel> for SettingsView<'a> {
    fn from(m: &'a SectionModel) -> Self {
        let section = m.section().index();
        match m {
            SectionModel::Appearance(v) => SettingsView::new(section, v),
            SectionModel::Wallpaper(v) => SettingsView::new(section, v),
            SectionModel::Dock(v) => SettingsView::new(section, v),
            SectionModel::Mouse(v) => SettingsView::new(section, v),
            SectionModel::Wifi(v) => SettingsView::new(section, v),
            SectionModel::Bluetooth(v) => SettingsView::new(section, v),
            SectionModel::Keyboard(v) => SettingsView::new(section, v),
            SectionModel::Shortcuts(v) => SettingsView::new(section, v),
            SectionModel::KeyAccess(v) => SettingsView::new(section, v),
            SectionModel::Assistant(v) => SettingsView::new(section, v),
            SectionModel::Voice(v) => SettingsView::new(section, v),
            SectionModel::Speech(v) => SettingsView::new(section, v),
            SectionModel::Screenshots(v) => SettingsView::new(section, v),
            SectionModel::Monitors(v) => SettingsView::new(section, v),
            SectionModel::Terminal(v) => SettingsView::new(section, v),
            SectionModel::Sounds(v) => SettingsView::new(section, v),
            SectionModel::Accounts(v) => SettingsView::new(section, v),
            SectionModel::Agents(v) => SettingsView::new(section, v),
            SectionModel::Roles(v) => SettingsView::new(section, v),
            SectionModel::Limits(v) => SettingsView::new(section, v),
            SectionModel::Behavior(v) => SettingsView::new(section, v),
            SectionModel::Security(v) => SettingsView::new(section, v),
            SectionModel::Summary(v) => SettingsView::new(section, v),
            SectionModel::AssistantLook(v) => SettingsView::new(section, v),
            SectionModel::Report(v) => SettingsView::new(section, v),
            SectionModel::Focus(v) => SettingsView::new(section, v),
            SectionModel::Power(v) => SettingsView::new(section, v),
            SectionModel::Context(v) => SettingsView::new(section, v),
            SectionModel::Dispatcher(v) => SettingsView::new(section, v),
            SectionModel::Phone(v) => SettingsView::new(section, v),
        }
    }
}

impl<T: Body + ?Sized> Body for &T {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        (**self).draw(c, area, m);
    }
    fn subpage(&self) -> Option<Subpage<'_>> {
        (**self).subpage()
    }
}

impl PageAction for SettingsAction {
    fn access(&self, backdrop: bool) -> Option<AccessRow> {
        use Role::*;
        match self {
            SettingsAction::Open | SettingsAction::OpenAt(_) => drawn(Button, "Настройки"),
            SettingsAction::Close if backdrop => None,
            SettingsAction::Close => drawn(Button, "Закрыть"),
            SettingsAction::Section(_) => drawn(Tab, "Раздел настроек"),
            _ => page(self).and_then(|a| a.access(backdrop)),
        }
    }

    fn highlights(&self) -> bool {
        match self {
            // The top bar's gear; rows of the sidebar, shaded.
            SettingsAction::Open | SettingsAction::Section(_) => true,
            SettingsAction::OpenAt(_) | SettingsAction::Close => false,
            _ => page(self).is_some_and(|a| a.highlights()),
        }
    }

    fn pressable(&self) -> bool {
        page(self).is_some_and(|a| a.pressable())
    }
}

impl From<SettingsAction> for Action {
    fn from(a: SettingsAction) -> Self {
        Action::Settings(a)
    }
}
