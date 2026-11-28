// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Bluetooth's pages drawn from models: what each shows and what its
//! presses do.

use super::super::super::testkit::*;
use super::super::tests::scene;
use super::*;
use nova_settings::Unnamed;
use nova_system::{BluetoothSet, DeviceKind, KindGroup, Nameless, PairStep, Pairing};

fn dev(address: &str, name: &str, kind: DeviceKind, connected: bool) -> Device {
    Device { address: address.into(), name: name.into(), kind, connected, battery: connected.then_some(80), ..Default::default() }
}

/// Unnamed, heard at `rssi`.
fn stranger(address: &str, maker: &str, kind: DeviceKind, rssi: i16) -> Device {
    Device { address: address.into(), maker: maker.into(), kind, rssi: Some(rssi), unnamed: true, ..Default::default() }
}

fn radio(pairing: Option<PairStep>) -> Bluetooth {
    let nearby = vec![dev("AA", "Magic Keyboard", DeviceKind::Keyboard, false), dev("BB", "AirPods", DeviceKind::Headset, false)];
    Bluetooth {
        on: true,
        name: "build-node".into(),
        devices: vec![dev("01", "Мышь MX", DeviceKind::Mouse, true), dev("02", "Колонка", DeviceKind::Other, false)],
        discovering: true,
        pairing: pairing.map(|step| Pairing { address: "AA".into(), name: "Magic Keyboard".into(), kind: DeviceKind::Keyboard, step, incoming: false }),
        nearby,
        visible_for: nova_system::bluetooth::VISIBLE_SECS,
        ..Default::default()
    }
}

fn model(b: Bluetooth) -> BluetoothModel {
    BluetoothModel { bluetooth: Part::Ready(b), ..Default::default() }
}

fn at(m: BluetoothModel) -> Scene {
    let m: &'static BluetoothModel = Box::leak(Box::new(m));
    scene(&theme(), BluetoothView { model: m }.into())
}

fn actions(s: &Scene) -> Vec<Action> {
    s.hits.iter().map(|h| h.action.clone()).collect()
}

fn has_text(s: &Scene, want: &str) -> bool {
    s.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.contains(want)))
}

fn sys(c: SystemChange) -> Action {
    Action::System(c)
}

fn bt(a: BluetoothAction) -> Action {
    Action::from(a)
}

/// The order the list nearby shows its rows in, by their titles.
fn near_titles(s: &Scene) -> Vec<String> {
    let near = plate(s, "set-bt-near").unwrap();
    let mut rows: Vec<(f32, String)> = s.prims.iter().filter_map(|p| match p {
        Prim::Text { text, pos, style } if style.size == row::TITLE.0 && style.weight == 500 && (near.y..near.y + near.h).contains(&pos.1) => {
            Some((pos.1, text.clone()))
        }
        _ => None,
    }).collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, t)| t).collect()
}

#[test]
fn devices_connect_open_their_page_and_strangers_pair() {
    let s = at(model(radio(None)));
    let a = actions(&s);
    for want in [
        sys(SystemChange::Bluetooth(false)),
        sys(SystemChange::Device { address: "02".into(), connect: true }),
        sys(SystemChange::Pair { address: "AA".into() }),
        sys(SystemChange::Pair { address: "BB".into() }),
        sys(SystemChange::BluetoothSet(BluetoothSet::Rescan)),
        bt(BluetoothAction::Open(BluetoothPage::Device("01".into()))),
        bt(BluetoothAction::Open(BluetoothPage::Device("02".into()))),
        bt(BluetoothAction::Open(BluetoothPage::More)),
        bt(BluetoothAction::Filter(KindGroup::Sound)),
    ] {
        assert!(a.contains(&want), "{want:?}");
    }
    let words = ["Этот компьютер виден как «build-node»", "Мои устройства", "Мышь · подключено · 80%", "Поблизости", "Идёт поиск…"];
    for want in words.into_iter().chain(["Нашли «Magic Keyboard»", "Дополнительно"]) {
        assert!(has_text(&s, want), "{want}");
    }
    assert!(plate(&s, "set-bt-pair").is_none(), "no pairing, no card");
    assert!(!has_text(&s, "Не видно устройства Apple"), "it was found");
    // «Подключить» keeps its press: the scene's topmost place comes first.
    let connect = s.hits.iter().position(|h| h.action == sys(SystemChange::Device { address: "02".into(), connect: true })).unwrap();
    let open = s.hits.iter().position(|h| h.action == bt(BluetoothAction::Open(BluetoothPage::Device("02".into())))).unwrap();
    assert!(connect < open, "the button over the row");
    assert!(!a.iter().any(|a| matches!(a, Action::System(SystemChange::Forget { .. }))), "forgetting is on the device's page");
    // The list grows while it searches: «Дополнительно» stays above it.
    assert!(plate(&s, "set-bt-more").unwrap().y < plate(&s, "set-bt-near").unwrap().y);
}

/// The complaint: a device that tells no name could not be connected.
#[test]
fn nameless_headphones_and_keyboards_are_rows_that_pair_and_the_rest_wait_under_one() {
    let mut b = radio(None);
    b.nearby.push(stranger("02:FA:CE:00:00:02", "Apple", DeviceKind::Headset, -45));
    b.nearby.push(stranger("02:FA:CE:00:00:05", "", DeviceKind::Keyboard, -72));
    for (i, maker) in ["Apple", "Apple", "Samsung"].iter().enumerate() {
        b.nearby.push(stranger(&format!("5A:00:00:00:00:0{i}"), maker, DeviceKind::Phone, -85));
    }
    let s = at(model(b.clone()));
    assert!(has_text(&s, "Без имени · Apple · наушники") && has_text(&s, "Без имени · клавиатура"));
    assert!(has_text(&s, "Совсем рядом · 02:FA:CE:00:00:02"));
    let a = actions(&s);
    assert!(a.contains(&sys(SystemChange::Pair { address: "02:FA:CE:00:00:02".into() })), "the nameless headphones pair");
    assert!(!a.contains(&sys(SystemChange::Pair { address: "5A:00:00:00:00:00".into() })), "phones wait under one row");
    assert!(has_text(&s, "Ещё 3 устройства без имени") && has_text(&s, "Телефоны и часы: Apple × 2, Samsung × 1"));
    assert!(a.contains(&bt(BluetoothAction::More(true))), "«Показать»");
    assert!(has_text(&s, "Свой iPhone или Mac появится здесь по имени"));
    let titles = near_titles(&s);
    assert_eq!(titles[0], "Без имени · Apple · наушники", "the nearest first: {titles:?}");
    // Shown for now: every one pairs.
    let s = at(BluetoothModel { more: true, ..model(b.clone()) });
    assert_eq!(near_titles(&s).iter().filter(|t| t.as_str() == "Без имени · Apple · телефон").count(), 2, "{:?}", near_titles(&s));
    assert!(has_text(&s, "Скрыть"));
    // Hidden: all under the one row; all: every one a row.
    let hide = BluetoothModel { prefs: nova_settings::BluetoothPrefs { unnamed: Unnamed::Hide, near_first: true }, ..model(b.clone()) };
    let s = at(hide);
    assert!(has_text(&s, "Ещё 5 устройств без имени") && !has_text(&s, "Без имени · Apple · наушники"));
    let all = BluetoothModel { prefs: nova_settings::BluetoothPrefs { unnamed: Unnamed::All, near_first: false }, ..model(b) };
    let s = at(all);
    assert!(!has_text(&s, "устройств без имени") && !has_text(&s, "устройства без имени"));
    assert_eq!(near_titles(&s)[0], "Magic Keyboard", "in the order found");
}

#[test]
fn the_list_filters_by_kind_and_says_when_none_fit() {
    let mut b = radio(None);
    b.nearby.push(stranger("4C", "Apple", DeviceKind::Headset, -45));
    let sound = at(BluetoothModel { filter: KindGroup::Sound, ..model(b.clone()) });
    assert_eq!(near_titles(&sound), ["Без имени · Apple · наушники", "AirPods"], "sound only, the nearest first (AirPods not heard yet)");
    let other = at(BluetoothModel { filter: KindGroup::Other, ..model(b) });
    assert!(has_text(&other, "Устройств этого типа рядом нет"));
}

#[test]
fn the_crowds_farthest_are_counted_under_the_list() {
    let mut b = radio(None);
    b.nameless = vec![Nameless { maker: "Apple".into(), kind: DeviceKind::Phone, count: 9 }];
    let s = at(model(b));
    assert!(has_text(&s, "Ещё 9 устройств без имени") && has_text(&s, "ещё 9 далеко"));
    assert!(!actions(&s).contains(&bt(BluetoothAction::More(true))), "nothing to show of them");
}

#[test]
fn a_devices_page_tells_its_address_and_connects_by_itself_or_not() {
    let mut b = radio(None);
    b.devices[1].trusted = true;
    let s = at(BluetoothModel { page: BluetoothPage::Device("02".into()), ..model(b.clone()) });
    for want in ["Адрес", "02", "Подключаться автоматически", "Когда устройство включено и рядом", "После «Забыть» устройство подключают заново"] {
        assert!(has_text(&s, want), "{want}");
    }
    let a = actions(&s);
    for want in [
        sys(SystemChange::Device { address: "02".into(), connect: true }),
        sys(SystemChange::Forget { address: "02".into() }),
        sys(SystemChange::BluetoothSet(BluetoothSet::AutoConnect { address: "02".into(), on: false })),
    ] {
        assert!(a.contains(&want), "{want:?}");
    }
    assert!(!has_text(&s, "Поблизости"), "the page, not the list");
    let v = BluetoothModel { page: BluetoothPage::Device("02".into()), ..model(b.clone()) };
    let sub = v.subpage().unwrap();
    assert_eq!((sub.title, sub.up), ("Колонка", bt(BluetoothAction::Open(BluetoothPage::List))));
    // Forgotten: the list again.
    let gone = BluetoothModel { page: BluetoothPage::Device("ZZ".into()), ..model(b) };
    assert!(gone.subpage().is_none() && has_text(&at(gone), "Поблизости"));
}

#[test]
fn more_names_the_computer_makes_it_visible_and_pairs_by_address() {
    let mut b = radio(None);
    b.plugin_missing = true;
    let m = BluetoothModel { page: BluetoothPage::More, note: "«zz» — не адрес Bluetooth".into(), ..model(b.clone()) };
    assert_eq!(m.subpage().map(|s| s.title), Some("Дополнительно"));
    let s = at(m);
    let words = ["Этот компьютер", "Имя", "Виден другим устройствам", "Выключится сам через 3 минуты", "Устройства без имени", "Звук и ввод"];
    let more = ["Сначала ближние", "Подключить по адресу", "Сбросить адаптер Bluetooth", "Звук по Bluetooth", "Не работает", "«zz» — не адрес Bluetooth"];
    for want in words.into_iter().chain(more) {
        assert!(has_text(&s, want), "{want}");
    }
    let a = actions(&s);
    for want in [
        bt(BluetoothAction::SaveName),
        bt(BluetoothAction::PairAddress),
        bt(BluetoothAction::Unnamed(Unnamed::All)),
        bt(BluetoothAction::NearFirst(false)),
        bt(BluetoothAction::Open(BluetoothPage::List)),
        sys(SystemChange::BluetoothSet(BluetoothSet::Visible(true))),
        sys(SystemChange::BluetoothSet(BluetoothSet::Reset)),
        Action::from(SpeechAction::Caret(FieldId::BtName, 0)),
    ] {
        assert!(a.contains(&want), "{want:?}");
    }
    b.plugin_missing = false;
    b.discoverable = true;
    let s = at(BluetoothModel { page: BluetoothPage::More, ..model(b) });
    assert!(has_text(&s, "Работает") && actions(&s).contains(&sys(SystemChange::BluetoothSet(BluetoothSet::Visible(false)))));
}

#[test]
fn headphones_without_the_pipewire_plugin_say_they_are_silent() {
    let mut b = radio(None);
    b.devices.push(dev("PP", "AirPods Pro", DeviceKind::Headset, true));
    let s = at(model(b.clone()));
    assert!(!has_text(&s, "без звука") && !has_text(&s, "нет модуля PipeWire"), "with the plugin nothing is said");
    b.no_sound = true;
    let s = at(model(b.clone()));
    assert!(has_text(&s, "без звука"), "the headphones' row says it");
    assert!(has_text(&s, "Звук в Bluetooth не идёт: нет модуля PipeWire"));
    assert!(has_text(&s, &format!("Поставьте пакет {}", nova_system::bluetooth::SOUND_PACKAGE)), "and what brings the sound");
    assert!(has_text(&at(BluetoothModel { page: BluetoothPage::Device("PP".into()), ..model(b.clone()) }), "нет модуля PipeWire"), "and its page");
    b.devices.retain(|d| !d.kind.plays_sound());
    assert_eq!(list::no_sound(&b), None, "only a mouse and a keyboard: nothing lost");
}

#[test]
fn a_keyboard_on_a_cable_is_to_be_unplugged() {
    let mut b = radio(None);
    b.nearby.retain(|d| d.kind != DeviceKind::Keyboard);
    b.cabled = vec!["Magic Keyboard with Touch ID".into()];
    let s = at(model(b.clone()));
    assert!(has_text(&s, "«Magic Keyboard with Touch ID» на кабеле — отсоедините его, чтобы найти её"));
    assert!(has_text(&s, "Если она связана с Mac, выключите там Bluetooth"));
    b.cabled = vec!["Magic Trackpad".into()];
    assert_eq!(nearby::apple_hint(&b)[1], "Если он связан с Mac, выключите там Bluetooth, затем выключите и включите его");
    b.nearby.insert(0, dev("AA", "Magic Keyboard", DeviceKind::Keyboard, false));
    assert!(nearby::apple_hint(&b)[0].starts_with("Нашли «Magic Keyboard»"), "found beats the cable");
}

#[test]
fn a_code_to_type_shows_large_with_the_typed_digits_lit() {
    let s = at(model(radio(Some(PairStep::Type { code: "482915".into(), typed: 2 }))));
    assert!(plate(&s, "set-bt-pair").is_some() && s.prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id == "set-bt-pair-sh1")), "ringed");
    assert!(has_text(&s, "Набрано 2 из 6"));
    let digits: Vec<(&str, f32, Color)> = s.prims.iter().filter_map(|p| match p {
        Prim::Text { text, style, pos } if style.size == 32.0 => Some((text.as_str(), pos.0, style.color)),
        _ => None,
    }).collect();
    assert_eq!(digits.iter().map(|d| d.0).collect::<String>(), "482915");
    assert!(digits.windows(2).all(|w| w[0].1 < w[1].1), "left to right");
    assert_eq!(digits[0].2, digits[1].2);
    assert_ne!(digits[1].2, digits[2].2, "typed ones in the accent");
    let a = actions(&s);
    assert!(a.contains(&sys(SystemChange::Confirm(false))), "it can be cancelled");
    assert!(!a.contains(&sys(SystemChange::Pair { address: "BB".into() })), "one pairing at a time");
    assert!(has_text(&s, "Подключение…"), "the device being paired says so");
}

#[test]
fn a_code_to_confirm_a_failure_and_a_device_asking_want_an_answer() {
    let a = actions(&at(model(radio(Some(PairStep::Confirm { code: "731904".into() })))));
    assert!(a.contains(&sys(SystemChange::Confirm(true))) && a.contains(&sys(SystemChange::Confirm(false))));
    let s = at(model(radio(Some(PairStep::Failed { reason: "Код не подошёл".into() }))));
    assert!(has_text(&s, "Не удалось подключить «Magic Keyboard»") && has_text(&s, "Код не подошёл"));
    assert!(actions(&s).contains(&sys(SystemChange::Pair { address: "AA".into() })), "«Повторить»");
    let mut b = radio(None);
    let step = PairStep::Confirm { code: String::new() };
    b.pairing = Some(Pairing { address: "PH".into(), name: "iPhone".into(), kind: DeviceKind::Phone, step, incoming: true });
    let s = at(model(b.clone()));
    assert!(has_text(&s, "«iPhone» хочет подключиться") && has_text(&s, "Разрешить этому устройству") && has_text(&s, "Отклонить"));
    assert!(!s.prims.iter().any(|p| matches!(p, Prim::Text { style, .. } if style.size == 32.0)), "no code, no digits");
    b.pairing = Some(Pairing { address: "AA:BB:CC:DD:EE:FF".into(), name: "AA:BB:CC:DD:EE:FF".into(), ..Default::default() });
    assert!(has_text(&at(model(b)), "Ищем «AA:BB:CC:DD:EE:FF»…"), "one typed by its address is looked for");
}

#[test]
fn off_missing_and_unknown_say_so() {
    let mut off = radio(None);
    off.on = false;
    let s = at(model(off));
    assert!(has_text(&s, "Включите Bluetooth") && !has_text(&s, "Поблизости") && has_text(&s, "Дополнительно"));
    assert!(!actions(&s).iter().any(|a| matches!(a, Action::System(SystemChange::Device { .. }))), "nothing to connect while off");
    assert!(has_text(&at(BluetoothModel { bluetooth: Part::Missing, ..Default::default() }), "нет Bluetooth"));
    assert!(has_text(&at(BluetoothModel::default()), "Читаем Bluetooth…"));
}

#[test]
fn many_nearby_run_on_below_and_scroll() {
    let mut crowd = radio(None);
    crowd.nearby = (0..40).map(|i| dev(&format!("{i:02}"), &format!("Устройство {i}"), DeviceKind::Other, false)).collect();
    let s = at(model(crowd));
    assert!(has_text(&s, "Устройство 39"), "every row: the page runs on below and scrolls");
}
