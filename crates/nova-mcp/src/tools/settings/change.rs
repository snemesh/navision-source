// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `change_setting`: what is left of Settings for agents after `set_look`
//! and `set_system` — its switches by name (made so, not turned over), its
//! sliders, the keyboard layout by name, and any other control of a section
//! as the Settings window sends it ([`SettingsAction`]). The compositor's
//! policy for agents (`nova-comp/src/ipc/agent.rs`) still decides: the
//! microphone, agents' own voice and notices, monitors' modes and the
//! accounts are the user's, and are refused with their reason.

use super::{read, Change};
use crate::host::{connect, nova};
use crate::tools::{Args, Tool};
use nova_ipc::{Request, SectionId, SectionModel};
use nova_settings::{KeySlider, KeyboardAction, SettingKey, SettingsAction, SliderKey};
use serde_json::Value;

/// A switch agents may set: its name, its key, and where its section's
/// model shows whether it is on (a JSON pointer into the model).
struct Switch {
    name: &'static str,
    key: SettingKey,
    section: SectionId,
    at: &'static str,
}

const fn switch(name: &'static str, key: SettingKey, section: SectionId, at: &'static str) -> Switch {
    Switch { name, key, section, at }
}

use SectionId as S;
use SettingKey as K;

const SWITCHES: &[Switch] = &[
    switch("reduce_transparency", K::Solid, S::Appearance, "/solid"),
    switch("app_look", K::AppLook, S::Appearance, "/app_look"),
    switch("wallpaper_motion", K::Motion, S::Wallpaper, "/motion"),
    switch("wallpaper_dust", K::Dust, S::Wallpaper, "/dust"),
    switch("autotile", K::Autotile, S::Dock, "/autotile"),
    switch("music_bar", K::MusicBar, S::Dock, "/music_bar"),
    switch("dock_magnify", K::DockMagnify, S::Dock, "/magnify"),
    switch("natural_scroll", K::NaturalScroll, S::Mouse, "/natural_scroll"),
    switch("pointer_acceleration", K::PointerAcceleration, S::Mouse, "/acceleration"),
    switch("tap_to_click", K::TapToClick, S::Mouse, "/tap_to_click"),
    switch("two_finger_click", K::TwoFingerClick, S::Mouse, "/two_finger_click"),
    switch("typing_rests_trackpad", K::TypingRestsTrackpad, S::Mouse, "/typing_rests_trackpad"),
    switch("mac_layout", K::MacLayout, S::Keyboard, "/mac_layout"),
    switch("iso_swap", K::IsoSwap, S::Keyboard, "/iso_swap"),
    switch("auto_layout", K::AutoLayout, S::Keyboard, "/auto_layout"),
    switch("double_shift", K::DoubleShift, S::Keyboard, "/double_shift"),
    switch("sticky_keys", K::StickyKeys, S::KeyAccess, "/sticky"),
    switch("sticky_five_shifts", K::StickyShift5, S::KeyAccess, "/sticky_shift5"),
    switch("sticky_double_locks", K::StickyLock, S::KeyAccess, "/sticky_lock"),
    switch("sticky_show", K::StickyShow, S::KeyAccess, "/sticky_show"),
    switch("sticky_sound", K::StickySound, S::KeyAccess, "/sticky_sound"),
    switch("slow_keys", K::SlowKeys, S::KeyAccess, "/slow"),
    switch("slow_keys_sound", K::SlowSound, S::KeyAccess, "/slow_sound"),
    switch("bounce_keys", K::BounceKeys, S::KeyAccess, "/bounce"),
    switch("shot_copy", K::ShotCopy, S::Screenshots, "/copy"),
    switch("shot_thumbnail", K::ShotThumbnail, S::Screenshots, "/thumbnail"),
    switch("shot_editor", K::ShotEditor, S::Screenshots, "/editor"),
    switch("shot_cursor", K::ShotCursor, S::Screenshots, "/cursor"),
    switch("record_cursor", K::RecCursor, S::Screenshots, "/record/cursor"),
    switch("record_frames", K::RecFrames, S::Screenshots, "/record/frames"),
    switch("terminal_blink", K::TermBlink, S::Terminal, "/blink"),
    switch("terminal_typing", K::TermTyping, S::Terminal, "/typing"),
    switch("sounds", K::Sounds, S::Sounds, "/on"),
    switch("sounds_hover", K::SoundsHover, S::Sounds, "/hover"),
    switch("sounds_typing", K::SoundsTyping, S::Sounds, "/typing"),
    switch("sounds_typing_out", K::SoundsTypingOut, S::Sounds, "/typing_out"),
];

/// The sliders `set_look` and `set_system` do not set, by name: where the
/// model shows the place of each along its track, when it does.
const SLIDERS: &[(&str, SliderKey, SectionId, Option<&str>)] = &[
    ("pointer_speed", SliderKey::PointerSpeed, S::Mouse, Some("/pointer_speed")),
    ("scroll_speed", SliderKey::ScrollSpeed, S::Mouse, Some("/scroll_speed")),
    ("dock_magnify_size", SliderKey::DockMagnify, S::Dock, Some("/magnify_size")),
    ("sounds_volume", SliderKey::SoundsVolume, S::Sounds, Some("/volume")),
    ("speech_speed", SliderKey::SpeechSpeed, S::Speech, None),
    ("key_repeat_rate", SliderKey::Key(KeySlider::RepeatRate), S::Keyboard, None),
    ("key_repeat_delay", SliderKey::Key(KeySlider::RepeatDelay), S::Keyboard, None),
    ("slow_keys_delay", SliderKey::Key(KeySlider::SlowDelay), S::KeyAccess, None),
    ("bounce_keys_interval", SliderKey::Key(KeySlider::BounceInterval), S::KeyAccess, None),
];

const SLIDER_NAMES: &str = "pointer_speed, scroll_speed, dock_magnify_size, sounds_volume, speech_speed, key_repeat_rate, \
                            key_repeat_delay, slow_keys_delay or bounce_keys_interval";

pub(super) fn tool() -> Value {
    Tool::new(
        "change_setting",
        "Change any other control of NovaOS Settings, as its window does; give one of switch, slider, layout or action. \
         Read settings(section) first: it shows what is set and the lists the indexes go into. Microphone and voice input, \
         agents' own voice and notices, monitors' modes and scale, accounts, Wi‑Fi joining and Settings' text fields are the user's: \
         NovaOS refuses them to agents, so tell the user where to do it.",
    )
    .optional("switch", "string", SWITCH_NAMES)
    .optional("on", "boolean", "With switch: true turns it on, false off (nothing happens when it already is)")
    .optional("slider", "string", SLIDER_NAMES)
    .optional(
        "value",
        "number",
        "With slider: where along the track, 0 (left end, slowest or smallest) to 1 (right end); 0.5 is the middle and the \
         default of the speeds. «30 %» of a speed is 0.3, slower than the default: read settings first to go up or down from now. \
         The keyboard's sliders also take the value itself, above 1: key_repeat_rate in repeats a second (2–50), \
         key_repeat_delay and slow_keys_delay in ms (100–1500), bounce_keys_interval in ms (100–1000)",
    )
    .optional("layout", "string", "Switch the keyboard layout now to this one, by its name or badge in settings(keyboard)")
    .optional(
        "action",
        "object",
        "A control of a section as Settings sends it, an index into a list of settings(section): \
         {\"AssistantLook\":{\"TextEffect\":i}} (0 off, 1 fade, 2 fog), \
         {\"AssistantLook\":{\"TextDuration\":650}} (milliseconds, 100..1500), \
         {\"AssistantLook\":{\"Work\":i}} the agent's work in Помощник's chats (0 folded to a line, 1 whole), \
         {\"Keyboard\":{\"Lang\":i}} turns a language on or off, {\"Keyboard\":{\"Switch\":i}} the keys that switch layouts, \
         {\"Appearance\":{\"DeskLook\":i}} how desktops switch (i into desk_looks, shown in settings(dock)), \
         {\"Dock\":{\"Layout\":[desk,i]}} how desktop desk (from 0, on every monitor) tiles (i into layouts of settings(dock)), \
         {\"Dock\":{\"Masters\":[desk,n]}} windows in its master area, {\"Dock\":{\"Ratio\":[desk,percent]}} the master's share (10–90), \
         {\"Terminal\":{\"Choose\":[\"Font\"|\
         \"Size\"|\"Cursor\"|\"Spacing\"|\"TypingSpeed\",i]}} (i into fonts, sizes_pt, cursors, spacings, typing_speeds), \
         {\"Screenshots\":{\"Timer\":i}} (also Folder, RecSound, RecTimer, RecFps, RecCodec, \
         FramesEvery, FramesSize), {\"Sounds\":{\"Theme\":i}}, {\"Sounds\":{\"Assign\":[event,choice]}}, {\"Sounds\":{\"AssignSet\":[event,set]}}, \
         {\"Sounds\":\"ResetAll\"}, {\"Sounds\":{\"Output\":id}} and {\"Sounds\":{\"Input\":id}} (a PipeWire id of \
         settings(sounds) system.outputs/inputs), {\"Sounds\":\"StreamsFull\"} (every program back to 100 %), \
         {\"Sounds\":{\"Programs\":true}} (show «Громкость программ»), \
         {\"Monitors\":{\"Monitor\":i}} which monitor Settings → Мониторы shows (i into screens), {\"Monitors\":{\"Night\":true}}, \
         {\"Monitors\":\"Revert\"} goes back from a mode on trial",
    )
    .json()
}

const SWITCH_NAMES: &str = "A switch: reduce_transparency, app_look, wallpaper_motion, wallpaper_dust, autotile, music_bar, \
                            dock_magnify, natural_scroll, pointer_acceleration, tap_to_click, two_finger_click, \
                            typing_rests_trackpad, mac_layout, iso_swap, auto_layout, double_shift, sticky_keys, \
                            sticky_five_shifts, sticky_double_locks, sticky_show, sticky_sound, slow_keys, slow_keys_sound, \
                            bounce_keys, shot_copy, shot_thumbnail, \
                            shot_editor, shot_cursor, record_cursor, record_frames, terminal_blink, terminal_typing, sounds, \
                            sounds_hover, sounds_typing, sounds_typing_out";

pub(super) fn call(a: &Args) -> Result<String, String> {
    let given = |k: &str| !a.0[k].is_null();
    match ["switch", "slider", "layout", "action"].into_iter().filter(|k| given(k)).collect::<Vec<_>>()[..] {
        ["switch"] => set_switch(a),
        ["slider"] => set_slider(a),
        ["layout"] => set_layout(&a.text("layout")?),
        ["action"] => {
            let action = control(&a.0["action"])?;
            send(&[(Request::SettingsAction { action }, "done".into())])?;
            Ok("Done. settings(section) shows the state.".into())
        }
        [] => Err("give one of switch, slider, layout or action".into()),
        _ => Err("give only one of switch, slider, layout or action at a time".into()),
    }
}

/// A section's control as JSON, read as [`SettingsAction`]; only a
/// section's own (`{"Keyboard":…}`): switches and sliders go by name.
fn control(v: &Value) -> Result<SettingsAction, String> {
    let action: SettingsAction = serde_json::from_value(v.clone()).map_err(|e| format!("action is not a control of Settings ({e})"))?;
    match action {
        SettingsAction::Toggle(_) | SettingsAction::Set(..) | SettingsAction::Let(_) => Err("switches and sliders go by name: use switch or slider".into()),
        SettingsAction::Open | SettingsAction::OpenAt(_) | SettingsAction::Close | SettingsAction::Section(_) => Err("open_settings shows Settings".into()),
        action => Ok(action),
    }
}

fn switch_named(name: &str) -> Result<&'static Switch, String> {
    SWITCHES.iter().find(|s| s.name == name.trim()).ok_or_else(|| format!("no switch {name}. {SWITCH_NAMES}"))
}

fn set_switch(a: &Args) -> Result<String, String> {
    let s = switch_named(&a.text("switch")?)?;
    let on = a.boolean("on")?;
    let now = |model: &Value| model.pointer(s.at).and_then(Value::as_bool);
    let before = now(&json_of(&read(s.section)?)).ok_or_else(|| format!("settings({}) does not show {}", s.section.key(), s.name))?;
    if before == on {
        return Ok(format!("{} is already {}.", s.name, word(on)));
    }
    send(&[(Request::SettingsAction { action: SettingsAction::Toggle(s.key) }, s.name.into())])?;
    match now(&json_of(&read(s.section)?)) {
        Some(after) if after == on => Ok(format!("{} is {} now.", s.name, word(on))),
        after => Err(format!("{} was turned over but settings({}) shows {after:?}", s.name, s.section.key())),
    }
}

fn set_slider(a: &Args) -> Result<String, String> {
    let name = a.text("slider")?;
    let &(name, key, section, at) = SLIDERS.iter().find(|s| s.0 == name.trim()).ok_or_else(|| format!("no slider {name}"))?;
    let value = a.number("value")?;
    let value = match key {
        // The keyboard's: the value itself, in its units.
        SliderKey::Key(k) if value > 1.0 => f64::from(k.place(value.round() as u32)),
        _ => value,
    };
    if !(0.0..=1.0).contains(&value) {
        return Err("value is a place along the track, 0 to 1".into());
    }
    send(&slide(key, value as f32))?;
    if let SliderKey::Key(k) = key {
        return Ok(format!("{name} is {} now.", k.words(k.value_at(value as f32))));
    }
    let after = at.and_then(|at| json_of(&read(section).ok()?).pointer(at).and_then(Value::as_f64));
    Ok(match after {
        Some(v) => format!("{name} is at {v:.2} of its track now."),
        None => format!("{name} set to {value:.2} of its track; settings({}) shows it.", section.key()),
    })
}

/// A slider held at `value`, then let go: as the window drags it, so the
/// value is kept.
fn slide(key: SliderKey, value: f32) -> [Change; 2] {
    let said = format!("{key:?}");
    [(Request::SettingsAction { action: SettingsAction::Set(key, value) }, said.clone()), (Request::SettingsAction { action: SettingsAction::Let(key) }, said)]
}

fn set_layout(name: &str) -> Result<String, String> {
    let SectionModel::Keyboard(m) = read(S::Keyboard)? else { return Err("settings(keyboard) is not the keyboard's".into()) };
    let i = layout_index(&m.layouts, name).ok_or_else(|| {
        let there: Vec<&str> = m.layouts.iter().map(|(n, _)| n.as_str()).collect();
        format!("no layout {name}; there are: {}", there.join(", "))
    })?;
    send(&[(Request::SettingsAction { action: KeyboardAction::Layout(i).into() }, "layout".into())])?;
    Ok(format!("The layout is {} now.", m.layouts[i].0))
}

/// Where `name` is among the (name, badge) layouts, either matched without case.
fn layout_index(layouts: &[(String, String)], name: &str) -> Option<usize> {
    let name = name.trim().to_lowercase();
    layouts.iter().position(|(n, badge)| n.to_lowercase() == name || badge.to_lowercase() == name)
}

fn json_of(model: &SectionModel) -> Value {
    serde_json::to_value(model).map(|mut v| v["model"].take()).unwrap_or(Value::Null)
}

fn send(changes: &[Change]) -> Result<(), String> {
    let mut c = connect()?;
    changes.iter().try_for_each(|(req, said)| c.act(req).map_err(|e| format!("{said}: {}", nova(e))))
}

fn word(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A section's model as NovaOS starts it.
    fn model(section: SectionId) -> SectionModel {
        use nova_settings::*;
        match section {
            S::Appearance => AppearanceModel::default().into(),
            S::Wallpaper => WallpaperModel::default().into(),
            S::Dock => DockModel::default().into(),
            S::Mouse => MouseModel::default().into(),
            S::Keyboard => KeyboardModel::default().into(),
            S::Screenshots => ShotsModel::default().into(),
            S::Terminal => TerminalModel::default().into(),
            S::Sounds => SoundsModel::default().into(),
            S::KeyAccess => KeyAccessModel::default().into(),
            other => panic!("no switch or slider is read from {other:?}"),
        }
    }

    #[test]
    fn every_switch_is_shown_by_its_sections_model() {
        for s in SWITCHES {
            assert!(json_of(&model(s.section)).pointer(s.at).is_some_and(Value::is_boolean), "{} at {}", s.name, s.at);
            assert!(SWITCH_NAMES.contains(s.name), "{} is told", s.name);
        }
        for &(name, _, section, at) in SLIDERS {
            if let Some(at) = at {
                assert!(json_of(&model(section)).pointer(at).is_some_and(Value::is_number), "{name} at {at}");
            }
        }
    }

    /// Every switch of Settings is named here: offered to agents, or kept
    /// for the user (the compositor refuses those). A new one does not build
    /// until it is decided.
    #[test]
    fn every_switch_of_settings_is_decided() {
        let offered = |k: SettingKey| SWITCHES.iter().any(|s| s.key == k);
        for k in [
            K::VoiceEnabled, K::Solid, K::Motion, K::Dust, K::Autotile, K::MacLayout, K::IsoSwap, K::NaturalScroll,
            K::ClaudeSharedSessions, K::AutoLayout, K::DoubleShift, K::VoiceHandsFree, K::ShotCopy, K::ShotThumbnail,
            K::ShotEditor, K::ShotCursor, K::RecCursor, K::RecFrames, K::AppLook, K::Vrr, K::VrrAlways, K::TermBlink,
            K::TermTyping, K::AgentsSpeak, K::MusicBar, K::DockMagnify, K::PointerAcceleration, K::TapToClick,
            K::TwoFingerClick, K::TypingRestsTrackpad, K::AgentNotices, K::Sounds, K::SoundsHover, K::SoundsTyping,
            K::SoundsTypingOut, K::StickyKeys, K::StickyShift5, K::StickyLock, K::StickyShow, K::StickySound, K::SlowKeys,
            K::SlowSound, K::BounceKeys,
        ] {
            let users = match k {
                K::VoiceEnabled | K::VoiceHandsFree | K::AgentsSpeak | K::AgentNotices | K::Vrr | K::VrrAlways | K::ClaudeSharedSessions => true,
                K::Solid | K::Motion | K::Dust | K::Autotile | K::MacLayout | K::IsoSwap | K::NaturalScroll | K::AutoLayout
                | K::DoubleShift | K::ShotCopy | K::ShotThumbnail | K::ShotEditor | K::ShotCursor | K::RecCursor
                | K::RecFrames | K::AppLook | K::TermBlink | K::TermTyping | K::MusicBar | K::DockMagnify
                | K::PointerAcceleration | K::TapToClick | K::TwoFingerClick | K::TypingRestsTrackpad | K::Sounds
                | K::SoundsHover | K::SoundsTyping | K::SoundsTypingOut | K::StickyKeys | K::StickyShift5 | K::StickyLock
                | K::StickyShow | K::StickySound | K::SlowKeys | K::SlowSound | K::BounceKeys => false,
            };
            assert_eq!(offered(k), !users, "{k:?}");
        }
    }

    #[test]
    fn a_sections_control_is_read_as_settings_sends_it() {
        assert_eq!(control(&json!({ "Keyboard": { "Lang": 3 } })), Ok(KeyboardAction::Lang(3).into()));
        assert_eq!(control(&json!({ "AssistantLook": { "TextEffect": 1 } })),
            Ok(nova_settings::AssistantLookAction::TextEffect(1).into()));
        assert_eq!(control(&json!({ "AssistantLook": { "TextDuration": 777 } })),
            Ok(nova_settings::AssistantLookAction::TextDuration(777).into()));
        let size = control(&json!({ "Terminal": { "Choose": ["Size", 2] } })).unwrap();
        assert!(matches!(size, SettingsAction::Terminal(_)), "{size:?}");
        assert!(matches!(control(&json!({ "Sounds": "ResetAll" })), Ok(SettingsAction::Sounds(_))));
        assert!(matches!(control(&json!({ "Sounds": { "Output": 41 } })), Ok(SettingsAction::Sounds(nova_settings::SoundsAction::Output(41)))));
        assert!(matches!(control(&json!({ "Sounds": "StreamsFull" })), Ok(SettingsAction::Sounds(nova_settings::SoundsAction::StreamsFull))));
        assert!(control(&json!({ "Toggle": "Dust" })).unwrap_err().contains("by name"));
        assert!(control(&json!({ "Open": null })).is_err());
        assert!(control(&json!({ "Kitchen": 1 })).unwrap_err().contains("not a control"));
    }

    #[test]
    fn a_slider_is_held_then_let_go() {
        let [(held, _), (let_go, _)] = slide(SliderKey::PointerSpeed, 0.25);
        assert_eq!(held, Request::SettingsAction { action: SettingsAction::Set(SliderKey::PointerSpeed, 0.25) });
        assert_eq!(let_go, Request::SettingsAction { action: SettingsAction::Let(SliderKey::PointerSpeed) });
    }

    #[test]
    fn a_layout_goes_by_its_name_or_badge() {
        let layouts = vec![("English (US)".to_string(), "EN".to_string()), ("Русская".to_string(), "RU".to_string())];
        assert_eq!(layout_index(&layouts, "ru"), Some(1));
        assert_eq!(layout_index(&layouts, " english (us) "), Some(0));
        assert_eq!(layout_index(&layouts, "de"), None);
    }

    #[test]
    fn one_thing_at_a_time_and_names_checked_before_connecting() {
        assert!(call(&Args(&json!({}))).unwrap_err().contains("one of"));
        assert!(call(&Args(&json!({ "switch": "dust", "slider": "pointer_speed" }))).unwrap_err().contains("only one"));
        assert!(call(&Args(&json!({ "switch": "kettle", "on": true }))).unwrap_err().contains("no switch"));
        assert!(call(&Args(&json!({ "slider": "pointer_speed", "value": 3 }))).unwrap_err().contains("0 to 1"));
        assert!(call(&Args(&json!({ "action": { "Toggle": "Dust" } }))).is_err());
    }

    #[test]
    fn a_desktops_tiling_is_a_control_agents_can_give() {
        use nova_settings::{AppearanceAction, DockAction};
        assert_eq!(control(&json!({ "Dock": { "Layout": [1, 2] } })), Ok(DockAction::Layout(1, 2).into()));
        assert_eq!(control(&json!({ "Dock": { "Ratio": [0, 60] } })), Ok(DockAction::Ratio(0, 60).into()));
        assert_eq!(control(&json!({ "Appearance": { "DeskLook": 3 } })), Ok(AppearanceAction::DeskLook(3).into()), "as before the move");
    }
}
