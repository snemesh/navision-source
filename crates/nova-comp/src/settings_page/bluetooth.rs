// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Bluetooth: what nova-sysd says, and the page's own — which
//! page is open (the list, «Дополнительно», a device's), the list's filter,
//! the devices without a name shown for now, the fields of «Дополнительно»
//! and what they last said. How devices without a name show and whether the
//! nearest go first are the user's settings. The system's buttons are
//! `Action::System`; while the section shows NovaOS searches
//! (`crate::system::bluetooth_page`).

use super::Page;
use crate::state::NovaState;
use nova_settings::{BluetoothAction, BluetoothModel, BluetoothPage, Field, FieldId, SectionModel};
use nova_shell_ui::Action;
use nova_system::{BluetoothSet, Change, KindGroup};

pub(super) struct Bluetooth;

/// What the page keeps while Settings is open; a fresh look starts at the list.
#[derive(Debug, Default)]
pub(crate) struct BluetoothState {
    page: BluetoothPage,
    filter: KindGroup,
    more: bool,
    note: String,
    /// The name field was taken to type in: until then it shows the name
    /// the computer has, whoever gave it.
    naming: bool,
}

impl Page for Bluetooth {
    fn model(&self, state: &NovaState, system: &nova_system::SystemState) -> SectionModel {
        let s = state.shell.bluetooth();
        let told = system.bluetooth.ready().map(|b| b.name.clone()).unwrap_or_default();
        BluetoothModel {
            bluetooth: system.bluetooth.clone(),
            page: s.page.clone(),
            filter: s.filter,
            prefs: *state.settings.bluetooth(),
            more: s.more,
            name: name_field(state, s, told),
            address: Field { placeholder: "AA:BB:CC:DD:EE:FF".into(), ..state.voice.field_view(FieldId::BtAddress) },
            note: s.note.clone(),
        }
        .into()
    }

    fn shown(&self, state: &mut NovaState) {
        *state.shell.bluetooth_mut() = BluetoothState::default();
    }

    fn left(&self, state: &mut NovaState, _closing: bool) {
        blur(state);
    }
}

/// The name field: the name the computer has until the user takes the
/// field to type in (an agent may have renamed it meanwhile).
fn name_field(state: &NovaState, s: &BluetoothState, told: String) -> Field {
    let typed = state.voice.field_view(FieldId::BtName);
    if s.naming {
        return Field { placeholder: told, ..typed };
    }
    Field { caret: told.len(), anchor: told.len(), text: told.clone(), placeholder: told, ..typed }
}

/// A press in a field of Settings: the name field, taken to type in, starts
/// from the name the computer has now.
pub(super) fn typing(state: &mut NovaState, a: &nova_settings::SpeechAction) {
    let nova_settings::SpeechAction::Caret(FieldId::BtName, _) = a else { return };
    if !state.shell.bluetooth().naming {
        let name = state.system.state().bluetooth.ready().map(|b| b.name.clone()).unwrap_or_default();
        state.voice.fields().set(FieldId::BtName, &name);
        state.shell.bluetooth_mut().naming = true;
    }
}

/// A field of the page lets go of the keyboard.
fn blur(state: &mut NovaState) {
    let fields = state.voice.fields();
    if matches!(fields.focus, Some(FieldId::BtName | FieldId::BtAddress)) {
        fields.blur();
    }
}

pub(super) fn act(state: &mut NovaState, a: BluetoothAction) {
    match a {
        BluetoothAction::Open(page) => {
            blur(state);
            let s = state.shell.bluetooth_mut();
            (s.page, s.note, s.naming) = (page, String::new(), false);
        }
        BluetoothAction::Filter(group) => state.shell.bluetooth_mut().filter = group,
        BluetoothAction::More(on) => state.shell.bluetooth_mut().more = on,
        BluetoothAction::Unnamed(unnamed) => {
            state.settings.bluetooth_mut().unnamed = unnamed;
            state.settings.save();
        }
        BluetoothAction::NearFirst(on) => {
            state.settings.bluetooth_mut().near_first = on;
            state.settings.save();
        }
        BluetoothAction::SaveName => {
            if !state.shell.bluetooth().naming {
                // Nothing typed: the name shown is the computer's already.
                return;
            }
            let name = state.voice.fields().text(FieldId::BtName).trim().to_owned();
            if name.is_empty() {
                state.shell.bluetooth_mut().note = "Имя не может быть пустым: так компьютер не узнать среди других".into();
                return;
            }
            let s = state.shell.bluetooth_mut();
            (s.note, s.naming) = (String::new(), false);
            blur(state);
            state.control_click(Action::System(Change::BluetoothSet(BluetoothSet::Name(name))));
        }
        BluetoothAction::PairAddress => {
            let typed = state.voice.fields().text(FieldId::BtAddress).trim().to_owned();
            match nova_system::bluetooth::address(&typed) {
                Some(address) => {
                    state.shell.bluetooth_mut().note.clear();
                    let fields = state.voice.fields();
                    fields.clear(FieldId::BtAddress);
                    blur(state);
                    // The pairing shows on the list, with its answers.
                    state.shell.bluetooth_mut().page = BluetoothPage::List;
                    state.control_click(Action::System(Change::Pair { address }));
                }
                None => {
                    let why = "шесть пар знаков 0–9 и A–F через двоеточие, как AA:BB:CC:DD:EE:FF";
                    state.shell.bluetooth_mut().note = format!("«{typed}» — не адрес Bluetooth: {why}");
                }
            }
        }
    }
}

/// Enter in a field of «Дополнительно»: the name is saved, the address paired with.
pub(crate) fn enter(state: &mut NovaState, id: FieldId) {
    match id {
        FieldId::BtName => act(state, BluetoothAction::SaveName),
        FieldId::BtAddress => act(state, BluetoothAction::PairAddress),
        _ => {}
    }
}
