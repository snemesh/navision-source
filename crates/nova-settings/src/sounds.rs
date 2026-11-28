// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Звук: where sound goes and comes from and how loud each
//! program plays (the control centre's, from `nova-sysd`); the interface
//! sounds on or off, which set, how loud, whether the pointer ticks and
//! terminals type aloud, and which sound each event plays, to choose and
//! listen to; and the library of the user's own sound files, to go through,
//! star and give to events.

use crate::SettingKey;
use nova_system::{Part, Sound};
use serde::{Deserialize, Serialize};

/// What Звуки shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundsModel {
    /// «Звуки интерфейса».
    pub on: bool,
    /// «Громкость», 0 to 1.
    pub volume: f32,
    /// «Щелчки при наведении».
    pub hover: bool,
    /// «Печать в терминале».
    pub typing: bool,
    /// «Звук печати системы».
    pub typing_out: bool,
    /// «Набор звуков»: index into the sets, «Мягкий» first.
    pub theme: usize,
    /// «События и их звуки», in order: the event, when it happens, and
    /// what it plays.
    pub sounds: Vec<SoundRow>,
    /// What an event can play: «Без звука» first, then every sound.
    pub choices: Vec<String>,
    /// Which set an event's sound is from: «Общий набор» (the one chosen
    /// above) first, then each set.
    pub sets: Vec<String>,
    /// The event whose menu is open, and which of its two.
    pub menu: Option<(usize, SoundMenu)>,
    /// Some event plays other than it does by default.
    pub reassigned: bool,
    /// Which tab shows: 0 «События», 1 «Библиотека».
    pub tab: usize,
    /// The library, when its tab shows.
    pub library: LibraryModel,
    /// «Выход и вход»: the volume, the outputs and inputs and the programs'
    /// streams, as the control centre has them.
    pub system: Part<Sound>,
    /// «Громкость программ» shows in place of the page.
    pub programs: bool,
    /// The menu of «Выход и вход» open, if one is.
    pub io_menu: Option<IoMenu>,
    /// The events in the page's order: indices into `sounds`, which keep
    /// the order the actions name them by. Empty: as `sounds` lists them.
    pub order: Vec<usize>,
}

/// The menus of «Выход и вход».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IoMenu {
    /// Where sound goes.
    Output,
    /// What records: the default microphone.
    Input,
}

/// The groups the events stand in, in the page's order; each is named by
/// its title ([`EventGroup::title`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EventGroup {
    #[default]
    Pointer,
    Windows,
    Panels,
    Terminal,
}

impl EventGroup {
    /// Its title over the group.
    pub fn title(self) -> &'static str {
        match self {
            EventGroup::Pointer => "Указатель и кнопки",
            EventGroup::Windows => "Окна и столы",
            EventGroup::Panels => "Панели и Помощник",
            EventGroup::Terminal => "Терминал",
        }
    }

    pub const ALL: [EventGroup; 4] = [EventGroup::Pointer, EventGroup::Windows, EventGroup::Panels, EventGroup::Terminal];
}

/// The library tab: the sound files, what of them was heard and starred,
/// and the event a «Назначить» gives a sound to.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryModel {
    /// The folder the files are in, as the user reads it.
    pub dir: String,
    /// Still looking through the folder.
    pub scanning: bool,
    /// The files the filters let through.
    pub rows: Vec<LibraryRow>,
    /// All the files, how many of them were heard and starred.
    pub total: usize,
    pub heard: usize,
    pub stars: usize,
    /// «Все», «Не прослушаны», «Избранные».
    pub filter: usize,
    /// «Все разделы» first, then each kind with its count; which is chosen.
    pub kinds: Vec<String>,
    pub kind: usize,
    /// «Просто слушаю» first, then every event; which «Назначить» gives to.
    pub events: Vec<String>,
    pub event: usize,
    /// What the chosen event plays now, as the user reads it.
    pub now: String,
    /// The menu open, if one is.
    pub menu: Option<LibraryMenu>,
    /// The row chosen (an index into `rows`), and its length and fade.
    pub cur: Option<usize>,
    pub cut: CutModel,
}

/// A file of the library.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryRow {
    pub name: String,
    /// Its kind and the events that play it.
    pub about: String,
    /// How long it is: «2,5 с».
    pub secs: String,
    pub heard: bool,
    pub star: bool,
    /// The event chosen above plays it.
    pub given: bool,
}

/// The chosen row's length and fade.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CutModel {
    /// The lengths to choose from, as read: «0,3 с»; which is chosen.
    pub lens: Vec<String>,
    pub len: usize,
    pub fade: bool,
}

/// The library tab's menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LibraryMenu {
    /// Which event «Назначить» gives to.
    Event,
    /// Which kind of sound shows.
    Kind,
}

impl Default for SoundsModel {
    fn default() -> Self {
        let (sounds, choices, sets) = (Vec::new(), Vec::new(), Vec::new());
        let (tab, library) = (0, LibraryModel::default());
        let (typing, typing_out, reassigned) = (false, false, false);
        let (system, programs, io_menu, order) = (Part::Unknown, false, None, Vec::new());
        SoundsModel {
            reassigned,
            on: true,
            volume: 0.6,
            hover: true,
            typing,
            typing_out,
            theme: 0,
            sounds,
            choices,
            sets,
            menu: None,
            tab,
            library,
            system,
            programs,
            io_menu,
            order,
        }
    }
}

/// An event of the list.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundRow {
    pub name: String,
    pub about: String,
    /// What it plays: an index into [`SoundsModel::choices`], 0 for none.
    pub heard: usize,
    /// From which set: an index into [`SoundsModel::sets`], 0 for the
    /// chosen one.
    pub set: usize,
    /// It plays a file of the library: from no set.
    pub file: bool,
    /// The group it stands in.
    pub group: EventGroup,
    /// It plays other than it does by default: a dot by its name.
    pub changed: bool,
    /// A switch of the page that stands just before it, in its group
    /// («Щелчки при наведении» before «Наведение»).
    pub lead: Option<SettingKey>,
}

impl SoundsModel {
    /// How many events play other than by default.
    pub fn changed(&self) -> usize {
        self.sounds.iter().filter(|s| s.changed).count()
    }

    /// The events of `group` in the page's order: each with its index into
    /// `sounds`, which the actions name it by.
    pub fn in_group(&self, group: EventGroup) -> Vec<(usize, &SoundRow)> {
        let all: Vec<usize> = if self.order.is_empty() { (0..self.sounds.len()).collect() } else { self.order.clone() };
        all.into_iter().filter_map(|i| self.sounds.get(i).map(|s| (i, s))).filter(|(_, s)| s.group == group).collect()
    }
}

/// The two menus of an event's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundMenu {
    /// Which sound: [`SoundsModel::choices`].
    Sound,
    /// From which set: [`SoundsModel::sets`].
    Set,
}

/// What its controls do besides the switches and the slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundsAction {
    /// «Прослушать» what the event at this index of [`SoundsModel::sounds`] plays.
    Play(usize),
    /// «Набор звуков»: the set at this index.
    Theme(usize),
    /// Open, or close, a menu of the event at this index.
    Menu(usize, SoundMenu),
    /// The event at the first index plays the choice at the second.
    Assign(usize, usize),
    /// The event at the first index plays its sound from the set at the second.
    AssignSet(usize, usize),
    /// A click beside the open menu.
    CloseMenu,
    /// Every event back to what it plays by default.
    ResetAll,
    /// The tab at this index: «События», «Библиотека».
    Tab(usize),
    /// The library's row at this index: heard, and chosen.
    LibPlay(usize),
    /// Star it, or take its star away.
    LibStar(usize),
    /// The chosen event plays it.
    LibGive(usize),
    /// «Все», «Не прослушаны», «Избранные».
    LibFilter(usize),
    /// Open, or close, a menu of the library.
    LibMenu(LibraryMenu),
    /// The item at this index of the open menu.
    LibPick(LibraryMenu, usize),
    /// The chosen row's length, at this index of [`CutModel::lens`].
    LibLen(usize),
    /// The chosen row fades out, or ends as cut.
    LibFade,
    /// «Открыть папку» in Files.
    LibFolder,
    /// Open, or close, a menu of «Выход и вход».
    IoMenu(IoMenu),
    /// Sound goes to the output with this PipeWire id.
    Output(u32),
    /// The input with this PipeWire id records: the default microphone.
    Input(u32),
    /// «Громкость программ» opens (`true`) or goes back to the page.
    Programs(bool),
    /// «Вернуть 100 %»: every program's stream back to full and unmuted.
    StreamsFull,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_of_an_older_compositor_reads_with_the_new_parts_empty() {
        let old = r#"{"on":true,"volume":0.5,"sounds":[{"name":"Наведение","about":"","heard":1,"set":0,"file":false}],"tab":0}"#;
        let m: SoundsModel = serde_json::from_str(old).unwrap();
        assert_eq!(m.system, Part::Unknown);
        assert!(!m.programs && m.io_menu.is_none() && m.order.is_empty());
        assert_eq!((m.sounds[0].group, m.sounds[0].changed, m.sounds[0].lead), (EventGroup::Pointer, false, None));
        let old_action: SoundsAction = serde_json::from_str(r#"{"Assign":[1,2]}"#).unwrap();
        assert_eq!(old_action, SoundsAction::Assign(1, 2));
    }

    #[test]
    fn the_groups_list_their_events_in_the_page_s_order_by_their_own_index() {
        let row = |name: &str, group, changed| SoundRow { name: name.into(), group, changed, ..Default::default() };
        let sounds = vec![row("a", EventGroup::Windows, false), row("b", EventGroup::Pointer, true), row("c", EventGroup::Windows, true)];
        let mut m = SoundsModel { sounds, ..Default::default() };
        let names = |m: &SoundsModel, g| m.in_group(g).into_iter().map(|(i, s)| (i, s.name.clone())).collect::<Vec<_>>();
        assert_eq!(names(&m, EventGroup::Windows), [(0, "a".to_string()), (2, "c".to_string())]);
        m.order = vec![2, 1, 0];
        assert_eq!(names(&m, EventGroup::Windows), [(2, "c".to_string()), (0, "a".to_string())]);
        assert!(names(&m, EventGroup::Terminal).is_empty());
        assert_eq!(m.changed(), 2);
    }
}
