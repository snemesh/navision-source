// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Звук: «Выход и вход» ([`io`]: the control centre's sound,
//! `nova-sysd` held while the page shows); its switches and volume, kept in
//! the settings ([`crate::chrome::sounds::SoundPrefs`]); for each event which
//! sound it plays — of a set, or a file of the library — with «Прослушать»;
//! and the «Библиотека» tab ([`crate::chrome::sound_library`]): the files to
//! go through, star, cut and give to an event. The folder is looked through
//! on a thread of its own.

mod io;

use super::Page;
use crate::chrome::sound_library::{Around, Cut, LENS};
use crate::chrome::sounds::Heard;
use crate::frame::clock::Redraw;
use crate::state::NovaState;
use crate::system::Holder;
use nova_shell_ui::Action;
use nova_system::Change;
use nova_settings::{EventGroup, LibraryMenu, SectionModel, SettingKey, SoundRow, SoundsAction, SoundsModel};
use nova_sound::{library, theme::Theme, Sound};
use smithay::reexports::calloop::channel;

/// The first of the choices: an event that plays nothing.
const SILENT: &str = "Без звука";
/// The first of the sets: the one «Набор звуков» chose.
const SHARED: &str = "Общий набор";
/// The first of the library's events: none to give a sound to.
const JUST_LISTENING: &str = "Просто слушаю";

pub(super) struct Sounds;

/// The events in the page's order, each with its group and the switch of
/// the page that stands just before it.
const PAGE: [(Sound, EventGroup, Option<SettingKey>); 15] = [
    (Sound::Hover, EventGroup::Pointer, Some(SettingKey::SoundsHover)),
    (Sound::Press, EventGroup::Pointer, None),
    (Sound::SwitchOn, EventGroup::Pointer, None),
    (Sound::SwitchOff, EventGroup::Pointer, None),
    (Sound::Scroll, EventGroup::Pointer, None),
    (Sound::Denied, EventGroup::Pointer, None),
    (Sound::Open, EventGroup::Windows, None),
    (Sound::Close, EventGroup::Windows, None),
    (Sound::Desk, EventGroup::Windows, None),
    (Sound::Panel, EventGroup::Panels, None),
    (Sound::Bar, EventGroup::Panels, None),
    (Sound::Shot, EventGroup::Panels, None),
    (Sound::Notice, EventGroup::Panels, None),
    (Sound::Key, EventGroup::Terminal, Some(SettingKey::SoundsTyping)),
    (Sound::Output, EventGroup::Terminal, Some(SettingKey::SoundsTypingOut)),
];

/// Where `event` stands on the page; an event the page forgot stands last,
/// in the pointer's group, rather than not at all.
fn placed(event: Sound) -> (usize, EventGroup, Option<SettingKey>) {
    PAGE.iter().position(|(e, ..)| *e == event).map_or((PAGE.len(), EventGroup::Pointer, None), |i| (i, PAGE[i].1, PAGE[i].2))
}

impl Page for Sounds {
    fn model(&self, state: &NovaState, system: &nova_system::SystemState) -> SectionModel {
        let p = state.settings.sounds();
        let list = choices(state);
        let row = |&event: &Sound| {
            let heard = p.heard(event);
            let (sound, set) = (choice_of(&list, heard.as_ref()), set_of(heard.as_ref().and_then(Heard::set)));
            let file = matches!(heard, Some(Heard::File(_)));
            let (_, group, lead) = placed(event);
            let (name, about, changed) = (event.name().into(), event.about().into(), p.changed(event));
            SoundRow { name, about, heard: sound, set, file, group, changed, lead }
        };
        let sounds = Sound::ALL.iter().map(row).collect();
        let mut order: Vec<usize> = (0..Sound::ALL.len()).collect();
        order.sort_by_key(|&i| placed(Sound::ALL[i]).0);
        let choices = list.iter().map(|c| label(state, c)).collect();
        let sets = std::iter::once(SHARED).chain(Theme::ALL.iter().map(|t| t.name())).map(String::from).collect();
        let theme = Theme::ALL.iter().position(|&t| t == p.theme).unwrap_or(0);
        let (menu, tab) = (state.sounds.menu(), state.sounds.library.tab);
        let library = if tab == 1 { library_model(state) } else { Default::default() };
        let reassigned = p.reassigned();
        let (on, volume, hover, typing, typing_out) = (p.on, p.volume, p.hover, p.typing, p.typing_out);
        let (system, programs, io_menu) = (system.sound.clone(), state.sounds.programs, state.sounds.io_menu);
        let model = SoundsModel {
            reassigned,
            on,
            volume,
            hover,
            typing,
            typing_out,
            theme,
            sounds,
            choices,
            sets,
            menu,
            tab,
            library,
            system,
            programs,
            io_menu,
            order,
        };
        model.into()
    }
    /// The library is looked through again: files may have come; the
    /// sound of the system is followed while the page shows.
    fn shown(&self, state: &mut NovaState) {
        // While the page shows, `nova-sysd` is held (as for Bluetooth) and
        // its news redraw the page.
        state.system_hold(Holder::Sounds, true);
        if state.sounds.library.tab == 1 {
            scan(state);
        }
    }
    /// A menu left open is not there on the way back; nor is
    /// «Громкость программ», and `nova-sysd` may go.
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.sounds.set_menu(None);
        state.sounds.library.menu = None;
        state.sounds.io_menu = None;
        state.sounds.programs = false;
        state.system_hold(Holder::Sounds, false);
    }
}

/// What an event can play.
#[derive(Debug, Clone, PartialEq)]
enum Choice {
    Silent,
    /// A library file: the starred ones, and any an event plays.
    File(String),
    Set(Sound),
}

/// The choices of the events' menus: «Без звука», the library's starred
/// files and those events play, then every sound of the sets.
fn choices(state: &NovaState) -> Vec<Choice> {
    let p = state.settings.sounds();
    let mut files: Vec<String> = state.sounds.library.entries().iter().filter(|e| p.library.stars.contains(&e.file)).map(|e| e.file.clone()).collect();
    for event in Sound::ALL {
        if let Some(Heard::File(f)) = p.heard(*event) {
            if !files.contains(&f) {
                files.push(f);
            }
        }
    }
    std::iter::once(Choice::Silent).chain(files.into_iter().map(Choice::File)).chain(Sound::ALL.iter().map(|&s| Choice::Set(s))).collect()
}

/// A choice as its menu reads it: a starred file with a star.
fn label(state: &NovaState, c: &Choice) -> String {
    match c {
        Choice::Silent => SILENT.into(),
        Choice::Set(s) => s.name().into(),
        Choice::File(f) => {
            let name = file_name(f);
            if state.settings.sounds().library.stars.contains(f) { format!("★ {name}") } else { name }
        }
    }
}

/// A library file's name without its extension.
fn file_name(file: &str) -> String {
    std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or(file).to_string()
}

/// The index of what an event plays among the choices.
fn choice_of(list: &[Choice], heard: Option<&Heard>) -> usize {
    let c = match heard {
        None => Choice::Silent,
        Some(Heard::File(f)) => Choice::File(f.clone()),
        Some(Heard::Set { sound, .. }) => Choice::Set(*sound),
    };
    list.iter().position(|x| *x == c).unwrap_or(0)
}

/// The index of `set` among the sets: 0 for the shared one, then [`Theme::ALL`].
fn set_of(set: Option<Theme>) -> usize {
    set.and_then(|t| Theme::ALL.iter().position(|&a| a == t)).map_or(0, |i| i + 1)
}

/// The set at `i`: `Some(None)` for the shared one, `None` past the end.
fn set_at(i: usize) -> Option<Option<Theme>> {
    match i {
        0 => Some(None),
        i => Theme::ALL.get(i - 1).map(|&t| Some(t)),
    }
}

/// The library tab's model.
fn library_model(state: &NovaState) -> nova_settings::LibraryModel {
    let p = state.settings.sounds();
    let lib = &state.sounds.library;
    let users = |file: &str| p.users_of(file).into_iter().map(Sound::name).collect();
    let events = std::iter::once(JUST_LISTENING).chain(Sound::ALL.iter().map(|s| s.name())).map(String::from).collect();
    let now = match lib.event.checked_sub(1).and_then(|i| Sound::ALL.get(i)) {
        None => String::new(),
        Some(&e) => match p.heard(e) {
            None => SILENT.into(),
            Some(Heard::File(f)) => file_name(&f),
            Some(Heard::Set { sound, set }) => format!("{} · {}", set.unwrap_or(p.theme).name(), sound.name()),
        },
    };
    let mut model = lib.model(Around { prefs: &p.library, users: &users, events, now });
    // As the user reads a path: from their home.
    model.dir = nova_paths::xdg::tilde(library::dir());
    model
}

/// Look the library's folder through on a thread (made if missing, for
/// «Открыть папку»); the tab shows what it found.
fn scan(state: &mut NovaState) {
    if !state.sounds.library.want_scan() {
        return;
    }
    let (tx, rx) = channel::channel::<Vec<library::Entry>>();
    let watched = state.loop_handle.insert_source(rx, |event, _, state| {
        if let channel::Event::Msg(entries) = event {
            if state.sounds.library.scanned(entries) {
                scan(state);
            }
            state.frame.redraw(Redraw::Settings);
        }
    });
    if let Err(err) = watched {
        tracing::warn!(error = %err.error, "sounds: cannot wait for the library");
        state.sounds.library.scanned(Vec::new());
        return;
    }
    let spawned = nova_panic::spawn("nova-sound-library", move || {
        let dir = library::dir();
        if let Err(err) = std::fs::create_dir_all(&dir) {
            tracing::warn!(%err, dir = %dir.display(), "sounds: no library folder");
        }
        let _ = tx.send(library::scan(&dir));
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "sounds: no thread to look the library through");
        state.sounds.library.scanned(Vec::new());
    }
}

pub(super) fn act(state: &mut NovaState, action: SoundsAction) {
    match action {
        SoundsAction::Play(i) => {
            if let Some(&event) = Sound::ALL.get(i) {
                if let Some(heard) = state.settings.sounds().heard(event) {
                    state.preview_sound(heard, event);
                }
            }
        }
        SoundsAction::Theme(i) => {
            let Some(&theme) = Theme::ALL.get(i) else { return };
            state.settings.sounds_mut().theme = theme;
            state.settings.save();
            // Heard as it is chosen.
            state.preview_sound(Heard::of(Sound::Press), Sound::Press);
        }
        SoundsAction::Menu(i, which) => {
            let open = state.sounds.menu() != Some((i, which)) && i < Sound::ALL.len();
            state.sounds.set_menu(open.then_some((i, which)));
        }
        SoundsAction::Assign(i, at) => {
            state.sounds.set_menu(None);
            let Some(&event) = Sound::ALL.get(i) else { return };
            let heard = match choices(state).get(at) {
                None => return,
                Some(Choice::Silent) => None,
                Some(Choice::File(f)) => Some(Heard::File(f.clone())),
                // A new sound keeps the set it was played from.
                Some(&Choice::Set(sound)) => Some(Heard::Set { sound, set: state.settings.sounds().heard(event).and_then(|h| h.set()) }),
            };
            assign(state, event, heard);
        }
        SoundsAction::AssignSet(i, at) => {
            state.sounds.set_menu(None);
            let (Some(&event), Some(set)) = (Sound::ALL.get(i), set_at(at)) else { return };
            // «Без звука» and a file have no set to be from.
            let Some(Heard::Set { sound, .. }) = state.settings.sounds().heard(event) else { return };
            assign(state, event, Some(Heard::Set { sound, set }));
        }
        SoundsAction::ResetAll => {
            state.sounds.set_menu(None);
            state.settings.sounds_mut().reset_events();
            state.settings.save();
        }
        SoundsAction::CloseMenu => {
            state.sounds.set_menu(None);
            state.sounds.library.menu = None;
            state.sounds.io_menu = None;
        }
        SoundsAction::Tab(t) => {
            state.sounds.set_menu(None);
            state.sounds.library.menu = None;
            state.sounds.io_menu = None;
            state.sounds.library.tab = t.min(1);
            if t == 1 {
                scan(state);
            }
        }
        SoundsAction::IoMenu(_) | SoundsAction::Output(_) | SoundsAction::Input(_) | SoundsAction::Programs(_) | SoundsAction::StreamsFull => {
            io_act(state, action)
        }
        a => library_act(state, a),
    }
}

/// What the controls of «Выход и вход» do: the control centre's changes
/// ([`NovaState::control_click`]).
fn io_act(state: &mut NovaState, action: SoundsAction) {
    let system = |change| Action::System(change);
    match action {
        SoundsAction::IoMenu(m) => {
            state.sounds.set_menu(None);
            state.sounds.io_menu = if state.sounds.io_menu == Some(m) { None } else { Some(m) };
        }
        SoundsAction::Output(id) => {
            state.sounds.io_menu = None;
            state.control_click(system(Change::Output(id)));
        }
        SoundsAction::Input(id) => {
            state.sounds.io_menu = None;
            state.control_click(system(Change::Input(id)));
        }
        SoundsAction::Programs(open) => {
            (state.sounds.io_menu, state.sounds.programs) = (None, open);
            state.sounds.set_menu(None);
        }
        SoundsAction::StreamsFull => {
            for change in io::full(state.system.state().sound.ready()) {
                state.control_click(system(change));
            }
        }
        _ => {}
    }
}

/// The library tab's actions.
fn library_act(state: &mut NovaState, action: SoundsAction) {
    let file = |state: &NovaState, i| state.sounds.library.file_at(&state.settings.sounds().library, i);
    match action {
        SoundsAction::LibPlay(i) => {
            if let Some(f) = file(state, i) {
                listen(state, f);
            }
        }
        SoundsAction::LibStar(i) => {
            let Some(f) = file(state, i) else { return };
            state.settings.sounds_mut().library.toggle_star(&f);
            state.settings.save();
        }
        SoundsAction::LibGive(i) => {
            let (Some(f), Some(&event)) = (file(state, i), state.sounds.library.event.checked_sub(1).and_then(|e| Sound::ALL.get(e))) else { return };
            state.sounds.library.choose(Some(f.clone()));
            assign(state, event, Some(Heard::File(f)));
        }
        SoundsAction::LibFilter(f) => state.sounds.library.set_filter(f),
        SoundsAction::LibMenu(m) => {
            let lib = &mut state.sounds.library;
            lib.menu = if lib.menu == Some(m) { None } else { Some(m) };
        }
        SoundsAction::LibPick(m, k) => {
            let lib = &mut state.sounds.library;
            lib.menu = None;
            match m {
                LibraryMenu::Event => lib.event = k.min(Sound::ALL.len()),
                LibraryMenu::Kind => lib.set_kind(k),
            }
        }
        SoundsAction::LibLen(k) => recut(state, |c| Cut { len: LENS.get(k).copied().unwrap_or(c.len), ..c }),
        SoundsAction::LibFade => recut(state, |c| Cut { fade: !c.fade, ..c }),
        SoundsAction::LibFolder => {
            let dir = library::dir();
            state.open_folder_in_files(&dir);
        }
        _ => {}
    }
}

/// The library's `file`: chosen, heard as the chosen event would play it,
/// and marked heard.
pub(crate) fn listen(state: &mut NovaState, file: String) {
    let lib = &mut state.sounds.library;
    lib.choose(Some(file.clone()));
    let event = lib.event.checked_sub(1).and_then(|e| Sound::ALL.get(e)).copied().unwrap_or(Sound::Desk);
    if state.settings.sounds_mut().library.heard.insert(file.clone()) {
        state.settings.save();
    }
    state.preview_sound(Heard::File(file), event);
}

/// A key pressed on the library tab, no field having it: ↑ ↓ go to the
/// row before or after and play it, Space plays the chosen one again, S
/// stars it, Enter gives it to the chosen event, Esc closes a menu.
/// Whether the key was the library's.
pub(crate) fn library_key(state: &mut NovaState, key: LibraryKey) -> bool {
    let lib = &state.sounds.library;
    if lib.tab != 1 {
        return false;
    }
    let prefs = &state.settings.sounds().library;
    let cur = lib.cur().and_then(|f| lib.shown(prefs).iter().position(|e| e.file == f));
    match key {
        LibraryKey::Close if lib.menu.is_some() => state.sounds.library.menu = None,
        // While a menu is open the keys are its, and it has none of these.
        _ if lib.menu.is_some() => return false,
        LibraryKey::Step(by) => match lib.step(prefs, by) {
            Some(f) => listen(state, f),
            None => return false,
        },
        LibraryKey::Again => match lib.cur().map(str::to_string) {
            Some(f) => listen(state, f),
            None => return false,
        },
        LibraryKey::Star => match cur {
            Some(i) => library_act(state, SoundsAction::LibStar(i)),
            None => return false,
        },
        LibraryKey::Give => match cur {
            Some(i) => library_act(state, SoundsAction::LibGive(i)),
            None => return false,
        },
        LibraryKey::Close => return false,
    }
    true
}

/// What a key does on the library tab ([`library_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibraryKey {
    Step(isize),
    Again,
    Star,
    Give,
    Close,
}

/// The chosen file's cut changed by `change`, kept and heard.
fn recut(state: &mut NovaState, change: impl FnOnce(Cut) -> Cut) {
    let Some(f) = state.sounds.library.cur().map(str::to_string) else { return };
    let lib = &mut state.settings.sounds_mut().library;
    let cut = change(lib.cut(&f));
    lib.set_cut(&f, cut);
    state.settings.save();
    listen(state, f);
}

/// `event` plays `heard` from now on, saved, and heard as it is chosen
/// («Без звука» as nothing).
fn assign(state: &mut NovaState, event: Sound, heard: Option<Heard>) {
    state.settings.sounds_mut().assign(event, heard.clone());
    state.settings.save();
    if let Some(heard) = heard {
        state.preview_sound(heard, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_and_its_index_go_both_ways() {
        let list = vec![Choice::Silent, Choice::File("a.mp3".into()), Choice::Set(Sound::Hover), Choice::Set(Sound::Press)];
        assert_eq!(choice_of(&list, None), 0);
        assert_eq!(choice_of(&list, Some(&Heard::File("a.mp3".into()))), 1);
        assert_eq!(choice_of(&list, Some(&Heard::of(Sound::Press))), 3);
        let glass = Heard::Set { sound: Sound::Hover, set: Some(Theme::Glass) };
        assert_eq!(choice_of(&list, Some(&glass)), 2, "the sound, whichever set");
        assert_eq!(choice_of(&list, Some(&Heard::File("gone.mp3".into()))), 0, "a file not offered reads as the first");
    }

    #[test]
    fn a_set_and_its_index_go_both_ways() {
        assert_eq!((set_of(None), set_at(0)), (0, Some(None)));
        for (i, &t) in Theme::ALL.iter().enumerate() {
            assert_eq!(set_of(Some(t)), i + 1);
            assert_eq!(set_at(i + 1), Some(Some(t)));
        }
        assert_eq!(set_at(Theme::ALL.len() + 1), None);
    }

    #[test]
    fn every_event_has_its_place_on_the_page_once() {
        for &event in Sound::ALL {
            assert_eq!(PAGE.iter().filter(|(e, ..)| *e == event).count(), 1, "{event:?}");
        }
        assert_eq!(placed(Sound::Key).2, Some(SettingKey::SoundsTyping));
        assert_eq!(placed(Sound::Output).2, Some(SettingKey::SoundsTypingOut));
        assert_eq!(placed(Sound::Hover).2, Some(SettingKey::SoundsHover));
        assert_eq!(placed(Sound::Desk).1, EventGroup::Windows);
    }

    #[test]
    fn a_file_reads_without_its_extension() {
        assert_eq!(file_name("universfield-swoosh-07.mp3"), "universfield-swoosh-07");
        assert_eq!(file_name("noext"), "noext");
    }
}
