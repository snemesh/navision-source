// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Appearance model and controls through the settings store, without compositor state.

use crate::settings::Settings;
use nova_settings::assistant_look::{ChatFont, Density, WorkShown};
use nova_settings::{AssistantLookAction, AssistantLookModel};

const BRAIN: &str = "nova-brain";

pub(super) fn model(settings: &Settings, monos: Vec<String>) -> AssistantLookModel {
    let look = settings.assistant_look();
    let mono = look.mono.as_deref().and_then(|m| monos.iter().position(|f| f == m)).unwrap_or(0);
    AssistantLookModel {
        font: look.font.index(), size: look.size(), monos, mono,
        density: look.density.index(), text_appearance: look.text_appearance.sane(), work: look.work.index(),
        zoom: nova_settings::zoom::index(settings.zoom(BRAIN)),
    }
}

/// A valid control updates the store; the page commits it through its usual save.
pub(super) fn apply(settings: &mut Settings, fonts: &[String], action: AssistantLookAction) -> bool {
    match action {
        AssistantLookAction::TextEffect(_) | AssistantLookAction::TextDuration(_) => {
            settings.assistant_look_mut().apply_text_action(action);
        }
        AssistantLookAction::Font(i) => settings.assistant_look_mut().font = ChatFont::at(i),
        AssistantLookAction::Density(i) => settings.assistant_look_mut().density = Density::at(i),
        AssistantLookAction::Work(i) => settings.assistant_look_mut().work = WorkShown::at(i),
        AssistantLookAction::Mono(i) => {
            let Some(name) = fonts.get(i).cloned() else { return false };
            settings.assistant_look_mut().mono = (i != 0).then_some(name);
        }
        AssistantLookAction::Zoom(i) => {
            let Some(&zoom) = nova_settings::zoom::STEPS.get(i) else { return false };
            settings.set_zoom(BRAIN, zoom);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_settings::text_effect::TextEffect;

    #[test]
    fn socket_controls_use_the_same_actions_as_the_page() {
        for (wire, action) in [
            (r#"{"op":"settings_action","action":{"AssistantLook":{"TextEffect":2}}}"#,
                AssistantLookAction::TextEffect(2)),
            (r#"{"op":"settings_action","action":{"AssistantLook":{"TextDuration":650}}}"#,
                AssistantLookAction::TextDuration(650)),
        ] {
            let request: nova_ipc::Request = serde_json::from_str(wire).unwrap();
            assert_eq!(request, nova_ipc::Request::SettingsAction { action: action.into() });
            assert_eq!(serde_json::to_value(request).unwrap(), serde_json::from_str::<serde_json::Value>(wire).unwrap());
        }
    }

    #[test]
    fn text_actions_roundtrip_the_real_settings_document() {
        let mut settings = Settings::default();
        for effect in TextEffect::ALL {
            assert!(apply(&mut settings, &[], AssistantLookAction::TextEffect(effect.index())));
            assert!(apply(&mut settings, &[], AssistantLookAction::TextDuration(777)));
            let wire = serde_json::to_value(&settings).unwrap();
            assert_eq!(wire["assistant_look"]["text_appearance"]["duration_ms"], 777);
            let loaded: Settings = serde_json::from_value(wire).unwrap();
            assert_eq!(loaded.assistant_look().text_appearance.effect, effect);
            assert_eq!(loaded.assistant_look().text_appearance.duration_ms, 777);
            assert_eq!(model(&loaded, vec![]).text_appearance, loaded.assistant_look().text_appearance);
        }
        assert!(apply(&mut settings, &[], AssistantLookAction::Work(1)));
        let loaded: Settings = serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert_eq!((loaded.assistant_look().work, model(&loaded, vec![]).work), (WorkShown::Whole, 1));
        let future: Settings = serde_json::from_str(r#"{"wallpaper":"dusk","assistant_look":{
            "size":18,"text_appearance":{"effect":"future","duration_ms":900}}}"#).unwrap();
        assert_eq!(future.assistant_look().size(), 18.0);
        assert_eq!(future.assistant_look().text_appearance.duration_ms, 900);
    }
}
