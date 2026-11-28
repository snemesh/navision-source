// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The registry of sections as data: one row per section makes its
//! [`SectionId`](crate::SectionId) and index constant, its variant of
//! [`SectionModel`](crate::SectionModel) and, when it has controls of its
//! own, its variant of [`SettingsAction`](crate::SettingsAction).

/// `CONST Id "key" (| "older key")* = ItsModel (, ItsAction);` per section,
/// in the order of its place in `--settings N`. An older key is a name the
/// section went by before (or of a section folded into it): clients that
/// use it still find it.
macro_rules! sections {
    ($($konst:ident $id:ident $key:literal $(| $alias:literal)* = $model:ty $(, $act:ty)?;)*) => {
        /// Every section of Settings, by its place in the sidebar. A
        /// `match` on it names them all: a section added to the registry
        /// and forgotten elsewhere does not build. On the wire it is its
        /// key (`"wifi"`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum SectionId { $(#[serde(rename = $key)] $id),* }

        impl SectionId {
            pub const ALL: &'static [SectionId] = &[$(SectionId::$id),*];

            /// The section at `i` of the sidebar; past the end, the last.
            pub fn at(i: usize) -> Self {
                Self::ALL[i.min(Self::ALL.len() - 1)]
            }

            pub fn index(self) -> usize {
                self as usize
            }

            /// A name that stays when the sidebar's words change:
            /// `appearance`, `wifi`… What logs and agents call it by.
            pub fn key(self) -> &'static str {
                match self { $(SectionId::$id => $key),* }
            }

            /// The section `key` names, by its key or an older one.
            pub fn by_key(key: &str) -> Option<Self> {
                match key {
                    $($key $(| $alias)* => Some(SectionId::$id),)*
                    _ => None,
                }
            }
        }

        /// Where each section is in the sidebar: what `--settings N`, the
        /// compositor and the tests name it by.
        pub mod section {
            $(pub const $konst: usize = super::SectionId::$id as usize;)*
        }

        /// The open section's page as data: what the compositor knows and
        /// the window draws.
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(tag = "section", content = "model")]
        pub enum SectionModel { $(#[serde(rename = $key)] $id($model)),* }

        impl SectionModel {
            pub fn section(&self) -> SectionId {
                match self { $(SectionModel::$id(_) => SectionId::$id),* }
            }
        }

        $(
            impl From<$model> for SectionModel {
                fn from(m: $model) -> Self {
                    SectionModel::$id(m)
                }
            }
        )*

        /// What a control of Settings does: the window's own, the shell's
        /// switches, sliders and system changes it shares, and each
        /// section's in the section's own type.
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        pub enum SettingsAction {
            Open,
            /// Open at a section, the control centre making way.
            OpenAt(usize),
            Close,
            /// A row of the sidebar.
            Section(usize),
            /// A switch, by what it sets in `settings.json`: turned over.
            Toggle(SettingKey),
            /// A slider held at a place along its track, 0 to 1: drawn at
            /// once, its value in a tip; kept when it is let go.
            Set(SliderKey, f32),
            /// The slider let go: its value is kept.
            Let(SliderKey),
            /// A change of the system (Wi‑Fi, Bluetooth), as the control centre asks it.
            System(nova_system::Change),
            /// A Wi‑Fi network to join, or a hidden one to name.
            JoinNetwork(String),
            JoinHidden,
            /// A key for the field that has the focus (the app's keyboard).
            Key(KeyPress),
            /// An app's window zoom (`app id`, the zoom, [`crate::zoom`]):
            /// ⌘+ / ⌘− / ⌘0 in the window, kept in `settings.json`.
            Zoom(String, f64),
            $($($id($act),)?)*
        }

        $($(
            impl From<$act> for SettingsAction {
                fn from(a: $act) -> Self {
                    SettingsAction::$id(a)
                }
            }
        )?)*
    };
}
pub(crate) use sections;
