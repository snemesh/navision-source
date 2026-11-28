// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's settings that agents may change, through the typed requests
//! of the control socket that the agents' policy lets through
//! (`nova-comp/src/ipc/agent.rs`): the look (theme, accent, wallpaper,
//! glass, dock, top bar), the system as the control centre sets it (sound,
//! brightness, Wi‑Fi and Bluetooth on, night mode, power profile), and what
//! each section of Settings shows, read as data.
//!
//! The rest of Settings' controls, by name, are `change_setting`'s
//! ([`change`]).
//!
//! «Не беспокоить» on and Wi‑Fi off are the user's call, so NovaOS asks
//! them in its own window and the call waits for the answer
//! (`nova-comp/src/agent/ask.rs`). What the policy keeps for the user
//! (joining a network, pairing, monitors, the microphone) the compositor
//! refuses with its reason, and the tool passes that on.

mod change;

use super::{shortcuts::ASKED, text, Args, Tool, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{Bar, Dock, Message, Request, SectionId, SectionModel, SystemChange, Theme, HeadsetSet, NoiseMode, BluetoothSet};
use serde_json::{json, Value};

pub struct Settings;

impl ToolSet for Settings {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new(
                "settings",
                "What a section of NovaOS Settings shows, as data (the model its window draws): its switches, sliders, lists and \
                 which item is chosen. Without section: the sections there are. Read it before and after a change to see what \
                 is set; change things with set_look, set_system and change_setting.",
            )
            .optional("section", "string", SECTIONS)
            .read_only()
            .json(),
            Tool::new("open_settings", "Show the NovaOS Settings window to the user, at a section when given.")
                .optional("section", "string", SECTIONS)
                .json(),
            Tool::new(
                "system_controls",
                "What the control centre shows: Wi‑Fi (on, the network), Bluetooth (on, devices), sound (volume, muted, \
                 outputs and inputs — the microphones — with their ids), brightness, batteries, the power profile, the \
                 media player of the keys, and focus: «Не беспокоить» (do_not_disturb, work, sleep, personal; null while it is off).",
            )
            .read_only()
            .json(),
            Tool::new(
                "set_system",
                format!(
                    "Change the system as the control centre and the keys do; pass only what to change, it is done in the \
                     order below. The system volume is here (media_action's volume is one player's). Joining or forgetting a \
                     network, Bluetooth off and pairing are the user's: NovaOS refuses them to agents, so tell the user where \
                     to do it (the control centre in the top bar, or Settings). Wi‑Fi off and «Не беспокоить» on are asked: \
                     {ASKED}"
                ),
            )
            .optional("volume", "integer", "System volume, percent 0–150 (unmutes)")
            .optional("volume_step", "integer", "Volume up (positive) or down (negative) by percent, as the volume keys (5)")
            .optional("mute", "boolean", "Mute or unmute the sound")
            .optional("output", "integer", "Send sound to this output: its id from system_controls")
            .optional(
                "input",
                "integer",
                "Record from this input (the default microphone; the Помощник's voice follows it): its id from system_controls. \
                 A Bluetooth headset's microphone puts the headset in its headset mode, lower sound quality, while it records",
            )
            .optional("brightness", "integer", "Brightness of the monitors that answer DDC/CI, percent 0–100")
            .optional("wifi", "boolean", "Wi‑Fi on or off (off is asked)")
            .optional("bluetooth", "boolean", "true turns Bluetooth on (off is the user's)")
            .optional("connect_device", "string", "Connect a paired Bluetooth device by its address (from system_controls)")
            .optional("bluetooth_name", "string", "The computer's Bluetooth name, as other devices see it")
            .optional(
                "bluetooth_visible",
                "boolean",
                "The computer visible to devices searching nearby, for a few minutes (BlueZ turns it off itself); a device \
                 pairing from there is asked of the user",
            )
            .optional("bluetooth_rescan", "boolean", "true: the search for devices nearby starts over (Settings → Bluetooth must show)")
            .optional(
                "auto_connect",
                "string",
                "A paired device's address: it connects by itself when on and near (turning that off is the user's)",
            )
            .optional(
                "headset",
                "string",
                "With noise_control or conversation_awareness: the address of a connected headset that tells its features (AirPods: \
                 a device's `headset` in system_controls)",
            )
            .optional("noise_control", "string", "The headset's noise control: off, anc, transparency or adaptive — only one of its `modes`")
            .optional("conversation_awareness", "boolean", "The headset lowers the music while the wearer speaks")
            .optional("night", "boolean", "Night mode: warmer colours of the screen")
            .optional("power_profile", "string", "saver, balanced or performance")
            .optional("dnd", "boolean", "«Не беспокоить»: notifications are not shown (on is asked)")
            .json(),
            Tool::new(
                "set_look",
                "Change how NovaOS looks, as Settings → Внешний вид, Обои and Стол и Док do: seen at once, kept in the user's \
                 settings, and undone the same way. Pass only what to change.",
            )
            .optional("theme", "string", "light, dark, or system (light by day, dark from 20:00 to 7:00)")
            .optional("accent", "string", "indigo, violet, rose, orange, emerald or graphite")
            .optional("wallpaper", "string", "dawn, aurora, dusk or night")
            .optional("transparency", "number", "Glass «Прозрачность», percent 0–100")
            .optional("blur", "number", "Glass «Размытие», in pixels")
            .optional("dock", "string", "always (the dock is always there), auto (hidden until the pointer is at the bottom) or off")
            .optional("top_bar", "string", "full, or min (only the clock and the power button)")
            .json(),
            change::tool(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let a = Args(args);
        let answer = match name {
            "settings" => section(&a).and_then(|s| s.map_or_else(|| Ok(sections()), model)),
            "open_settings" => section(&a).and_then(|s| {
                let section = s.map(|s| s.key().to_string());
                connect()?.act(&Request::OpenSettings { section }).map_err(nova)?;
                Ok("Settings is open.".to_string())
            }),
            "system_controls" => controls(),
            "set_system" => system_changes(&a).and_then(|c| carry_out(c, "system_controls")),
            "set_look" => look_changes(&a).and_then(|c| carry_out(c, "settings with section appearance or dock")),
            "change_setting" => change::call(&a),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

const SECTIONS: &str = "A section's key: appearance, wallpaper, dock, mouse, wifi, bluetooth, keyboard, shortcuts, \
                        voice (Диктовка), speech, screenshots, monitors, terminal, sounds, accounts, report, focus, power; \
                        assistant, agents, roles, limits, behavior, security, summary, assistant_look are the Помощник's own window";

/// The section an argument names; `None` when none is given.
fn section(a: &Args) -> Result<Option<SectionId>, String> {
    if a.0["section"].is_null() {
        return Ok(None);
    }
    let key = a.text("section")?;
    SectionId::by_key(key.trim()).map(Some).ok_or_else(|| format!("no section {key}: {SECTIONS}"))
}

fn sections() -> String {
    let keys: Vec<&str> = SectionId::ALL.iter().map(|s| s.key()).collect();
    format!("Sections of Settings: {}. Read one with settings(section).", keys.join(", "))
}

fn model(section: SectionId) -> Result<String, String> {
    let mut model = read(section)?;
    if matches!(&model, SectionModel::Terminal(t) if t.fonts.is_empty()) {
        model = with_fonts(model)?;
    }
    serde_json::to_string_pretty(&named(&model)).map_err(|e| e.to_string())
}

/// How long the terminal's fonts are waited for once asked: fc-list on a
/// busy machine answers in well under a second, and the model says when
/// they are not there yet rather than holding the agent.
const FONTS_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The terminal's model with its fonts: they are looked up when the section
/// is first shown, so it is watched for a moment to have them looked up,
/// then read again until they are there or [`FONTS_WAIT`] is over.
fn with_fonts(empty: SectionModel) -> Result<SectionModel, String> {
    let watch = Request::SettingsModel { section: SectionId::Terminal.key().into(), watch: true };
    // The watch ends with this connection; the fonts found stay.
    connect()?.request(&watch).map_err(nova)?;
    let since = std::time::Instant::now();
    while since.elapsed() < FONTS_WAIT {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let model = read(SectionId::Terminal)?;
        if matches!(&model, SectionModel::Terminal(t) if !t.fonts.is_empty()) {
            return Ok(model);
        }
    }
    Ok(empty)
}

/// What `section` of Settings shows now, open or not.
fn read(section: SectionId) -> Result<SectionModel, String> {
    let req = Request::SettingsModel { section: section.key().into(), watch: false };
    match connect()?.request(&req).map_err(nova)? {
        Message::SettingsModel { model } => Ok(*model),
        other => Err(format!("NovaOS answered {other:?}")),
    }
}

/// The model with names beside the choices it keeps as places in a list
/// (`theme: 2`): the words set_look takes, so an agent need not guess the
/// order of Settings' buttons (2 is «Тёмная», not «Системная»).
fn named(model: &SectionModel) -> Value {
    let mut value = serde_json::to_value(model).unwrap_or(Value::Null);
    let theme = || nova_theme::Theme::from_json(include_str!("../../../../../design/tokens.json")).ok();
    let name = |list: &[&str], i: usize| list.get(i).map_or(Value::Null, |n| json!(n));
    let names: Vec<(&str, Value)> = match model {
        SectionModel::Appearance(m) => vec![
            ("theme_name", name(&["system", "light", "dark"], m.theme)),
            ("accent_name", theme().and_then(|t| t.accents.get(m.accent).map(|a| json!(a.id))).unwrap_or(Value::Null)),
            ("desk_look_name", name(&nova_settings::DESK_LOOKS, m.desk_look)),
            ("desk_looks", json!(nova_settings::DESK_LOOKS)),
        ],
        SectionModel::Wallpaper(m) => vec![("wallpaper_name", theme().and_then(|t| t.wallpapers.get(m.wallpaper).map(|w| json!(w.id))).unwrap_or(Value::Null))],
        SectionModel::Dock(m) => vec![
            ("dock_name", name(&["always", "auto", "off"], m.dock)),
            ("bar_name", name(&["full", "min"], m.bar)),
            ("desk_look_name", name(&nova_settings::DESK_LOOKS, m.desk_look)),
            ("desk_looks", json!(nova_settings::DESK_LOOKS)),
            // Each desktop's layout by the id set_layout takes, beside its place in layouts.
            ("desk_layouts", json!(m.desks.iter().map(|d| m.layouts.get(d.layout).map(|l| l.id.as_str())).collect::<Vec<_>>())),
        ],
        // The lists the Choose indexes go into, beside the place chosen.
        SectionModel::Terminal(m) => vec![
            ("size_pt", nova_settings::TERM_SIZES.get(m.size).map_or(Value::Null, |pt| json!(pt))),
            ("sizes_pt", json!(nova_settings::TERM_SIZES)),
            ("cursors", json!(nova_settings::TERM_CURSORS)),
            ("spacings", json!(nova_settings::TERM_SPACINGS)),
            ("typing_speeds", json!(nova_settings::TERM_TYPING_SPEEDS)),
            ("fonts_note", if m.fonts.is_empty() { json!("still being looked up: read settings(terminal) again") } else { Value::Null }),
        ],
        _ => Vec::new(),
    };
    if let Some(fields) = value.get_mut("model").and_then(Value::as_object_mut) {
        fields.extend(names.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_string(), v)));
    }
    value
}

fn controls() -> Result<String, String> {
    let (state, focus) = connect()?.system_focus().map_err(nova)?;
    let mut value = serde_json::to_value(&state).map_err(|e| e.to_string())?;
    // «Не беспокоить» beside the service's state: null while it is off.
    value["focus"] = serde_json::to_value(focus).map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&value).map_err(|e| e.to_string())
}

/// A change to ask for and how to say it is done.
type Change = (Request, String);

/// Send `changes` one by one; the first refusal stops them, and the answer
/// says what was done before it. `check`: the tool that shows the result.
fn carry_out(changes: Vec<Change>, check: &str) -> Result<String, String> {
    if changes.is_empty() {
        return Err("nothing to change: pass at least one of the arguments".into());
    }
    let mut c = connect()?;
    let mut done = Vec::new();
    for (req, said) in changes {
        if let Err(err) = c.act(&req) {
            let before = if done.is_empty() { String::new() } else { format!(" (done before it: {})", done.join(", ")) };
            return Err(format!("{said}: {}{before}", nova(err)));
        }
        done.push(said);
    }
    Ok(format!("Done: {}. {check} shows the state.", done.join(", ")))
}

fn system_changes(a: &Args) -> Result<Vec<Change>, String> {
    let given = |k: &str| !a.0[k].is_null();
    let percent = |k: &str, max: u64| a.int(k).and_then(|v| if v <= max { Ok(v as u8) } else { Err(format!("{k} is 0 to {max}")) });
    let mut out: Vec<Change> = Vec::new();
    let mut set = |change: SystemChange, said: String| out.push((Request::SetSystem { change }, said));
    if given("volume") {
        let v = percent("volume", 150)?;
        set(SystemChange::Volume(v), format!("volume {v} %"));
    }
    if given("volume_step") {
        let step = a.0["volume_step"].as_i64().filter(|s| (-100..=100).contains(s)).ok_or("volume_step is a whole number from -100 to 100")?;
        set(SystemChange::VolumeStep(step as i8), format!("volume {step:+} %"));
    }
    if given("mute") {
        let on = a.boolean("mute")?;
        set(SystemChange::Muted(on), if on { "muted".into() } else { "unmuted".into() });
    }
    if given("output") {
        let id = a.int("output")?;
        let id = u32::try_from(id).map_err(|_| "output is an id from system_controls".to_string())?;
        set(SystemChange::Output(id), format!("sound to output {id}"));
    }
    if given("input") {
        let id = a.int("input")?;
        let id = u32::try_from(id).map_err(|_| "input is an id from system_controls".to_string())?;
        set(SystemChange::Input(id), format!("recording from input {id}"));
    }
    if given("brightness") {
        let v = percent("brightness", 100)?;
        set(SystemChange::Brightness(v), format!("brightness {v} %"));
    }
    if given("wifi") {
        let on = a.boolean("wifi")?;
        set(SystemChange::Wifi(on), format!("Wi‑Fi {}", if on { "on" } else { "off" }));
    }
    if given("bluetooth") {
        let on = a.boolean("bluetooth")?;
        set(SystemChange::Bluetooth(on), format!("Bluetooth {}", if on { "on" } else { "off" }));
    }
    if given("connect_device") {
        let address = a.text("connect_device")?.trim().to_string();
        set(SystemChange::Device { address: address.clone(), connect: true }, format!("connecting {address}"));
    }
    if given("bluetooth_name") {
        let name = a.text("bluetooth_name")?.trim().to_string();
        if name.is_empty() {
            return Err("bluetooth_name is the name to give the computer, not empty".into());
        }
        set(SystemChange::BluetoothSet(BluetoothSet::Name(name.clone())), format!("Bluetooth name «{name}»"));
    }
    if given("bluetooth_visible") {
        let on = a.boolean("bluetooth_visible")?;
        set(SystemChange::BluetoothSet(BluetoothSet::Visible(on)), format!("visible over Bluetooth {}", if on { "on" } else { "off" }));
    }
    if given("bluetooth_rescan") && a.boolean("bluetooth_rescan")? {
        set(SystemChange::BluetoothSet(BluetoothSet::Rescan), "Bluetooth search started over".into());
    }
    if given("auto_connect") {
        let address = a.text("auto_connect")?.trim().to_string();
        set(SystemChange::BluetoothSet(BluetoothSet::AutoConnect { address: address.clone(), on: true }), format!("{address} connects by itself"));
    }
    if given("noise_control") || given("conversation_awareness") {
        let address = a.text("headset").map_err(|_| "headset is the address of the headset (from system_controls)".to_string())?.trim().to_string();
        if given("noise_control") {
            let word = a.text("noise_control")?.trim().to_lowercase();
            let mode = NoiseMode::by_word(&word).ok_or_else(|| format!("noise_control is off, anc, transparency or adaptive, not {word}"))?;
            set(SystemChange::Headset { address: address.clone(), set: HeadsetSet::Noise(mode) }, format!("noise control {word}"));
        }
        if given("conversation_awareness") {
            let on = a.boolean("conversation_awareness")?;
            set(SystemChange::Headset { address, set: HeadsetSet::Conversation(on) }, format!("conversation awareness {}", if on { "on" } else { "off" }));
        }
    }
    if given("power_profile") {
        let name = a.text("power_profile")?;
        let wrong = |_| format!("power_profile is saver, balanced or performance, not {name}");
        let change = serde_json::from_value(json!({ "profile": name.trim() })).map_err(wrong)?;
        set(change, format!("power profile {}", name.trim()));
    }
    if given("night") {
        let on = a.boolean("night")?;
        out.push((Request::SetNight { on }, format!("night mode {}", if on { "on" } else { "off" })));
    }
    if given("dnd") {
        let on = a.boolean("dnd")?;
        out.push((Request::SetFocus { on, mode: None }, format!("«Не беспокоить» {}", if on { "on" } else { "off" })));
    }
    Ok(out)
}

fn look_changes(a: &Args) -> Result<Vec<Change>, String> {
    let given = |k: &str| !a.0[k].is_null();
    let word = |k: &str| a.text(k).map(|w| w.trim().to_lowercase());
    let mut out: Vec<Change> = Vec::new();
    if given("theme") {
        let theme = match word("theme")?.as_str() {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            "system" | "auto" => Theme::System,
            other => return Err(format!("theme is light, dark or system, not {other}")),
        };
        out.push((Request::SetTheme { theme }, format!("theme {theme:?}").to_lowercase()));
    }
    if given("accent") {
        let accent = word("accent")?;
        out.push((Request::SetAccent { accent: accent.clone() }, format!("accent {accent}")));
    }
    if given("wallpaper") {
        let wallpaper = word("wallpaper")?;
        out.push((Request::SetWallpaper { wallpaper: wallpaper.clone() }, format!("wallpaper {wallpaper}")));
    }
    let glass = |k: &str, max: f64| -> Result<Option<f32>, String> {
        if !given(k) {
            return Ok(None);
        }
        let v = a.number(k)?;
        if !(0.0..=max).contains(&v) {
            return Err(format!("{k} is 0 to {max}"));
        }
        Ok(Some(v as f32))
    };
    let (transparency, blur) = (glass("transparency", 100.0)?, glass("blur", 200.0)?);
    if transparency.is_some() || blur.is_some() {
        out.push((Request::SetGlass { transparency, blur }, "glass".into()));
    }
    if given("dock") {
        let dock = match word("dock")?.as_str() {
            "always" | "on" => Dock::Always,
            "auto" | "autohide" => Dock::Auto,
            "off" => Dock::Off,
            other => return Err(format!("dock is always, auto or off, not {other}")),
        };
        out.push((Request::SetDock { dock }, format!("dock {dock:?}").to_lowercase()));
    }
    if given("top_bar") {
        let bar = match word("top_bar")?.as_str() {
            "full" => Bar::Full,
            "min" | "minimal" => Bar::Min,
            other => return Err(format!("top_bar is full or min, not {other}")),
        };
        out.push((Request::SetBar { bar }, format!("top bar {bar:?}").to_lowercase()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(v: Value) -> Result<Vec<Request>, String> {
        system_changes(&Args(&v)).map(|c| c.into_iter().map(|(r, _)| r).collect())
    }

    fn look(v: Value) -> Result<Vec<Request>, String> {
        look_changes(&Args(&v)).map(|c| c.into_iter().map(|(r, _)| r).collect())
    }

    #[test]
    fn system_changes_are_read_in_order_before_anything_is_asked() {
        let set = |change| Request::SetSystem { change };
        assert_eq!(
            system(json!({ "night": true, "volume": 30, "mute": false })),
            Ok(vec![set(SystemChange::Volume(30)), set(SystemChange::Muted(false)), Request::SetNight { on: true }])
        );
        assert_eq!(system(json!({ "volume_step": -2 })), Ok(vec![set(SystemChange::VolumeStep(-2))]));
        let bt = |s| set(SystemChange::BluetoothSet(s));
        assert_eq!(
            system(json!({ "bluetooth_name": " Студия ", "bluetooth_visible": true, "bluetooth_rescan": true, "auto_connect": "AA:BB" })),
            Ok(vec![bt(BluetoothSet::Name("Студия".into())), bt(BluetoothSet::Visible(true)), bt(BluetoothSet::Rescan), bt(BluetoothSet::AutoConnect { address: "AA:BB".into(), on: true })])
        );
        assert!(system(json!({ "bluetooth_name": "  " })).is_err());
        assert_eq!(system(json!({ "input": 76, "output": 42 })), Ok(vec![set(SystemChange::Output(42)), set(SystemChange::Input(76))]));
        assert!(system(json!({ "input": -1 })).is_err());
        assert_eq!(system(json!({ "dnd": true, "wifi": false })), Ok(vec![set(SystemChange::Wifi(false)), Request::SetFocus { on: true, mode: None }]));
        let profile = system(json!({ "power_profile": "saver" })).unwrap();
        assert!(matches!(&profile[..], [Request::SetSystem { change: SystemChange::Profile(_) }]), "{profile:?}");
        assert!(system(json!({ "volume": 151 })).is_err());
        assert!(system(json!({ "brightness": 101 })).is_err());
        assert!(system(json!({ "volume_step": 300 })).is_err());
        assert!(system(json!({ "power_profile": "turbo" })).is_err());
        assert_eq!(system(json!({})), Ok(vec![]));
        let hs = |set| Request::SetSystem { change: SystemChange::Headset { address: "2C".into(), set } };
        assert_eq!(
            system(json!({ "headset": "2C", "noise_control": "Transparency", "conversation_awareness": false })),
            Ok(vec![hs(HeadsetSet::Noise(NoiseMode::Transparency)), hs(HeadsetSet::Conversation(false))])
        );
        assert!(system(json!({ "noise_control": "anc" })).is_err(), "which headset");
        assert!(system(json!({ "headset": "2C", "noise_control": "loud" })).is_err());
    }

    #[test]
    fn look_changes_take_the_words_of_settings() {
        assert_eq!(
            look(json!({ "theme": "Dark", "accent": "emerald", "dock": "auto" })),
            Ok(vec![Request::SetTheme { theme: Theme::Dark }, Request::SetAccent { accent: "emerald".into() }, Request::SetDock { dock: Dock::Auto }])
        );
        assert_eq!(look(json!({ "blur": 24 })), Ok(vec![Request::SetGlass { transparency: None, blur: Some(24.0) }]));
        assert_eq!(look(json!({ "top_bar": "min" })), Ok(vec![Request::SetBar { bar: Bar::Min }]));
        assert!(look(json!({ "theme": "pink" })).is_err());
        assert!(look(json!({ "transparency": 140 })).is_err());
        assert!(look(json!({ "dock": "left" })).is_err());
    }

    #[test]
    fn the_dock_names_how_desktops_switch_and_tile() {
        let layout = |id: &str| nova_settings::LayoutName { id: id.into(), title: id.into(), masters: true, ratio: true };
        let desks = vec![nova_settings::DeskTile { layout: 1, ..Default::default() }, nova_settings::DeskTile::default()];
        let m: SectionModel = nova_settings::DockModel { desk_look: 2, layouts: vec![layout("columns"), layout("master")], desks, ..Default::default() }.into();
        let v = named(&m);
        assert_eq!(v.pointer("/model/desk_look_name"), Some(&json!("overview")));
        assert_eq!(v.pointer("/model/desk_layouts"), Some(&json!(["master", "columns"])));
        assert!(v.pointer("/model/desk_looks").is_some_and(Value::is_array));
    }

    #[test]
    fn nothing_to_change_is_an_error_before_connecting() {
        assert!(Settings.call("set_look", &json!({})).unwrap().unwrap_err().contains("nothing to change"));
        assert!(Settings.call("set_system", &json!({ "volume": "loud" })).unwrap().is_err());
    }

    #[test]
    fn choices_kept_as_places_get_their_names() {
        let tokens = nova_theme::Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
        let emerald = tokens.accents.iter().position(|a| a.id == "emerald").expect("the tokens have emerald");
        let look: SectionModel = nova_settings::AppearanceModel { theme: 2, accent: emerald, ..Default::default() }.into();
        let v = named(&look);
        assert_eq!((v["model"]["theme_name"].as_str(), v["model"]["accent_name"].as_str()), (Some("dark"), Some("emerald")), "{v}");
        assert_eq!(v["model"]["theme"], 2, "the place stays");
        let dock: SectionModel = nova_settings::DockModel { dock: 1, bar: 1, ..Default::default() }.into();
        assert_eq!((named(&dock)["model"]["dock_name"].as_str(), named(&dock)["model"]["bar_name"].as_str()), (Some("auto"), Some("min")));
        let look: SectionModel = nova_settings::AppearanceModel { desk_look: 1, ..Default::default() }.into();
        assert_eq!(named(&look)["model"]["desk_look_name"], "depth");
        let term: SectionModel = nova_settings::TerminalModel { size: 2, ..Default::default() }.into();
        assert_eq!(named(&term)["model"]["size_pt"], 11.0);
        assert_eq!(named(&term)["model"]["sizes_pt"].as_array().map(Vec::len), Some(nova_settings::TERM_SIZES.len()));
        let mouse: SectionModel = nova_settings::MouseModel::default().into();
        assert_eq!(named(&mouse)["section"], "mouse");
    }

    #[test]
    fn sections_go_by_their_keys() {
        assert_eq!(section(&Args(&json!({ "section": "keyboard" }))), Ok(Some(SectionId::Keyboard)));
        assert_eq!(section(&Args(&json!({ "section": "desktop" }))), Ok(Some(SectionId::Dock)), "an older key");
        assert_eq!(section(&Args(&json!({}))), Ok(None));
        assert!(section(&Args(&json!({ "section": "kitchen" }))).unwrap_err().contains("appearance"));
        assert!(sections().contains("keyboard"));
        assert!(Settings.call("windows", &json!({})).is_none());
    }
}
