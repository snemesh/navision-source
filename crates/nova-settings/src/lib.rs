// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings of NovaOS as data: which sections there are ([`SectionId`]),
//! what each one's page is made of ([`SectionModel`]) and what its controls
//! do ([`SettingsAction`]). The compositor makes the models and acts on the
//! actions; the Settings window — the panel inside the compositor or the
//! app over the control socket — draws the models and sends the actions.
//! Every type here is plain owned data with serde: a model crosses the
//! socket as it is.

pub mod accounts;
pub mod agents;
pub mod assistant_look;
pub mod text_effect;
pub mod assistant_pages;
pub mod testing;
pub mod roles;
pub mod context;
pub mod dispatcher;
pub mod phone;
mod appearance;
mod assistant;
mod keys;
mod monitors;
mod network;
mod registry;
mod screenshots;
mod sounds;
pub mod speech;
mod terminal;
mod voice;
mod keyboard;
mod dock;
mod focus;
mod mouse;
mod power;
pub mod zoom;
pub mod report;

pub use accounts::{AccountsAction, AccountsModel};
pub use appearance::{AppearanceAction, AppearanceModel, WallpaperAction, WallpaperModel, DESK_LOOKS};
pub use assistant::{AssistantAction, AssistantModel, FullAccess, RoleModel, RolePick, ServerRow};
pub use dock::{DeskTile, DockAction, DockModel, LayoutName, TileMenu, TILE_MASTERS, TILE_RATIOS};
pub use focus::{FocusAction, FocusModel};
pub use mouse::MouseModel;
pub use power::{Known, PowerModel};
pub use keyboard::{KeyAccessModel, KeySlider, KeyboardAction, KeyboardModel, Shortcut, ShortcutsModel};
pub use keys::{Field, FieldId, KeyPress, PressKey, SettingKey, SliderKey, Tone};
pub use monitors::{DisplaysModel, MonitorAction, MonitorMenu, MonitorsModel, Screen};
pub use network::{BluetoothAction, BluetoothModel, BluetoothPage, BluetoothPrefs, Unnamed, WifiAction, WifiModel};
pub use screenshots::{RecordModel, ShotAction, ShotsModel, FRAMES_EVERY, FRAMES_SIZES, REC_CODECS, REC_FPS, REC_SOUNDS, SHOT_TIMERS};
pub use sounds::{CutModel, EventGroup, IoMenu, LibraryMenu, LibraryModel, LibraryRow, SoundMenu, SoundRow, SoundsAction, SoundsModel};
pub use speech::{SpeechAction, SpeechModel};
pub use agents::{AgentsAction, AgentsModel};
pub use assistant_look::{AssistantLookAction, AssistantLookModel};
pub use assistant_pages::{BehaviorModel, LimitsModel, SecurityModel, SummaryModel};
pub use roles::{RolesAction, RolesModel};
pub use context::{ContextAction, ContextMenu, ContextModel};
pub use report::{ReportAction, ReportModel};
pub use terminal::{TermChoice, TerminalAction, TerminalModel, TERM_CURSORS, TERM_SIZES, TERM_SPACINGS, TERM_TYPING_SPEEDS};
pub use voice::{DictAction, DictModel, VoiceAction, VoiceModel};

use serde::{Deserialize, Serialize};

// The registry: a section is its model, its actions and a row here.
registry::sections! {
    APPEARANCE Appearance "appearance" = AppearanceModel, AppearanceAction;
    WALLPAPER Wallpaper "wallpaper" = WallpaperModel, WallpaperAction;
    DOCK Dock "dock" | "desktop" = DockModel, DockAction;
    MOUSE Mouse "mouse" | "trackpad" = MouseModel;
    WIFI Wifi "wifi" = WifiModel, WifiAction;
    BLUETOOTH Bluetooth "bluetooth" = BluetoothModel, BluetoothAction;
    KEYBOARD Keyboard "keyboard" = KeyboardModel, KeyboardAction;
    SHORTCUTS Shortcuts "shortcuts" = ShortcutsModel;
    ASSISTANT Assistant "assistant" = AssistantModel, AssistantAction;
    VOICE Voice "voice" = VoiceModel, VoiceAction;
    SPEECH Speech "speech" = SpeechModel, SpeechAction;
    SCREENSHOTS Screenshots "screenshots" = ShotsModel, ShotAction;
    MONITORS Monitors "monitors" = MonitorsModel, MonitorAction;
    TERMINAL Terminal "terminal" = TerminalModel, TerminalAction;
    SOUNDS Sounds "sounds" = SoundsModel, SoundsAction;
    ACCOUNTS Accounts "accounts" = AccountsModel, AccountsAction;
    AGENTS Agents "agents" | "subscriptions" = AgentsModel, AgentsAction;
    ROLES Roles "roles" = RolesModel, RolesAction;
    LIMITS Limits "limits" = LimitsModel;
    BEHAVIOR Behavior "behavior" = BehaviorModel;
    SECURITY Security "security" = SecurityModel;
    SUMMARY Summary "summary" = SummaryModel;
    ASSISTANT_LOOK AssistantLook "assistant_look" = AssistantLookModel, AssistantLookAction;
    REPORT Report "report" = ReportModel, ReportAction;
    FOCUS Focus "focus" = FocusModel, FocusAction;
    POWER Power "power" = PowerModel;
    CONTEXT Context "context" = ContextModel, ContextAction;
    KEY_ACCESS KeyAccess "key_access" = KeyAccessModel;
    DISPATCHER Dispatcher "dispatcher" = dispatcher::DispatcherModel, dispatcher::DispatcherAction;
    PHONE Phone "phone" | "iphone" = phone::PhoneModel, phone::PhoneAction;
}

impl SectionModel {
    /// What may leave the compositor: a key being typed shows as stars.
    pub fn redact(&mut self) {
        if let SectionModel::Speech(s) = self {
            s.redact();
        }
    }
}

impl From<DictAction> for SettingsAction {
    fn from(a: DictAction) -> Self {
        VoiceAction::Dict(a).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_go_by_their_keys_on_the_wire() {
        for &id in SectionId::ALL {
            assert_eq!(SectionId::by_key(id.key()), Some(id));
            assert_eq!(serde_json::to_string(&id).unwrap(), format!("\"{}\"", id.key()));
        }
        assert_eq!(SectionId::at(99), *SectionId::ALL.last().unwrap());
        assert_eq!(SectionId::Speech.index(), section::SPEECH);
        assert_eq!(SectionId::by_key("desktop"), Some(SectionId::Dock), "Рабочий стол went into Стол и Док");
    }

    #[test]
    fn models_and_actions_cross_the_wire_unchanged() {
        let models: Vec<SectionModel> = vec![
            DockModel { dock: 1, bar: 0, music_bar: true, ..Default::default() }.into(),
            WifiModel { list: 1, ..Default::default() }.into(),
            AssistantModel { assistants: vec![("claude".into(), "Подписка".into(), true)], roles: vec![RoleModel { models: vec!["Opus".into()], model: 0, efforts: vec![], effort: 0 }], ..Default::default() }.into(),
            SpeechModel { tabs: vec!["Голоса".into()], note: "нота".into(), ..Default::default() }.into(),
            SoundsModel { on: false, sounds: vec![SoundRow { name: "Наведение".into(), about: "Док".into(), heard: 1, set: 2, file: false, ..Default::default() }], ..Default::default() }.into(),
            AccountsModel { welcome: true, claude: accounts::Claude::SignedIn("max".into()), network: accounts::Network::Connected("Дом".into()), ..Default::default() }.into(),
        ];
        for m in models {
            let wire = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<SectionModel>(&wire).unwrap(), m, "{wire}");
        }
        let actions = [
            SettingsAction::Section(3),
            SettingsAction::Toggle(SettingKey::Dust),
            SettingsAction::Set(SliderKey::Blur, 0.5),
            SettingsAction::System(nova_system::Change::Wifi(true)),
            SpeechAction::Caret(FieldId::SpeechPhrase, 4).into(),
            DictAction::Remove(2).into(),
            SoundsAction::Play(3).into(),
            SettingsAction::Toggle(SettingKey::Sounds),
            SettingsAction::Set(SliderKey::SoundsVolume, 0.4),
            TerminalAction::Choose(TermChoice::Size, 1).into(),
            AccountsAction::Done.into(),
        ];
        for a in actions {
            let wire = serde_json::to_string(&a).unwrap();
            assert_eq!(serde_json::from_str::<SettingsAction>(&wire).unwrap(), a, "{wire}");
        }
        assert_eq!(serde_json::to_string(&SettingsAction::from(DockAction::Bar(1))).unwrap(), r#"{"Dock":{"Bar":1}}"#);
    }

    #[test]
    fn a_typed_key_leaves_as_stars() {
        let mut m: SectionModel = SpeechModel { panel: speech::SpeechPanel::Key(speech::KeyPanel { field: Field { text: "secret".into(), masked: true, ..Default::default() }, ..Default::default() }), ..Default::default() }.into();
        m.redact();
        let SectionModel::Speech(s) = m else { unreachable!() };
        let speech::SpeechPanel::Key(k) = s.panel else { unreachable!() };
        assert_eq!(k.field.text, "******");
    }
}
