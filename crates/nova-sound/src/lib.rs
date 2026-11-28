// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's interface sounds: which ones there are ([`Sound`]), what they
//! are made of ([`theme`]), and how they reach the speakers.

pub mod library;
mod mixer;
pub mod pw;
mod speaker;
pub mod synth;
pub mod theme;

pub use speaker::{Device, Output, Speaker, CLOSE_AFTER};
pub use synth::RATE;

use serde::{Deserialize, Serialize};

/// A sound of the interface, by what happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    /// The pointer came onto a Dock icon or a button of the top bar.
    Hover,
    /// A press on the shell's chrome.
    Press,
    /// A switch turned on, and off.
    SwitchOn,
    SwitchOff,
    /// Another desktop.
    Desk,
    /// A window opened, and closed.
    Open,
    Close,
    /// A panel, popover or menu opened.
    Panel,
    /// The command bar opened.
    Bar,
    /// A screenshot was taken.
    Shot,
    /// Помощник tells something: a session finished or waits.
    Notice,
    /// Something cannot be done.
    Denied,
    /// A key typed into a terminal.
    Key,
    /// A terminal types out what a program wrote (Settings → Терминал →
    /// «Печать по буквам»): a key of another tone, so it is the system
    /// that types, not the user.
    Output,
    /// A wheel's notch or a way of the fingers (off until chosen: Settings →
    /// Звуки has it «Без звука» at first).
    Scroll,
}

impl Sound {
    pub const ALL: &'static [Sound] = &[
        Sound::Hover,
        Sound::Press,
        Sound::SwitchOn,
        Sound::SwitchOff,
        Sound::Desk,
        Sound::Open,
        Sound::Close,
        Sound::Panel,
        Sound::Bar,
        Sound::Shot,
        Sound::Notice,
        Sound::Denied,
        Sound::Key,
        Sound::Output,
        Sound::Scroll,
    ];

    /// Its name, as Settings shows it.
    pub fn name(self) -> &'static str {
        match self {
            Sound::Hover => "Наведение",
            Sound::Press => "Нажатие",
            Sound::SwitchOn => "Переключатель включён",
            Sound::SwitchOff => "Переключатель выключен",
            Sound::Desk => "Смена рабочего стола",
            Sound::Open => "Окно открылось",
            Sound::Close => "Окно закрылось",
            Sound::Panel => "Панель или меню",
            Sound::Bar => "Командная строка",
            Sound::Shot => "Снимок экрана",
            Sound::Notice => "Уведомление",
            Sound::Denied => "Нельзя",
            Sound::Key => "Клавиша",
            Sound::Output => "Печать системы",
            Sound::Scroll => "Прокрутка",
        }
    }

    /// When it plays, as Settings says under its name.
    pub fn about(self) -> &'static str {
        match self {
            Sound::Hover => "Значок Дока или кнопка панели под указателем",
            Sound::Press => "Нажатие на Док, панель, кнопки окна",
            Sound::SwitchOn => "Переключатель повернули во «вкл.»",
            Sound::SwitchOff => "Переключатель повернули в «выкл.»",
            Sound::Desk => "Взмах в сторону, куда едет стол",
            Sound::Open => "Окно появилось на экране",
            Sound::Close => "Окно закрыли",
            Sound::Panel => "Пункт управления, поповеры, меню",
            Sound::Bar => "Открылась командная строка",
            Sound::Shot => "Снимок экрана сохранён",
            Sound::Notice => "Помощник закончил или ждёт",
            Sound::Denied => "Действие недоступно",
            Sound::Key => "Печать в терминале",
            Sound::Output => "Терминал печатает вывод по буквам",
            Sound::Scroll => "Шаг колеса мыши, путь пальцев на тачпаде",
        }
    }

    /// The sound whose [`Sound::key`] is `key`.
    pub fn from_key(key: &str) -> Option<Sound> {
        Sound::ALL.iter().copied().find(|s| s.key() == key)
    }

    /// A file name for it: its key on the wire.
    pub fn key(self) -> &'static str {
        match self {
            Sound::Hover => "hover",
            Sound::Press => "press",
            Sound::SwitchOn => "switch_on",
            Sound::SwitchOff => "switch_off",
            Sound::Desk => "desk",
            Sound::Open => "open",
            Sound::Close => "close",
            Sound::Panel => "panel",
            Sound::Bar => "bar",
            Sound::Shot => "shot",
            Sound::Notice => "notice",
            Sound::Denied => "denied",
            Sound::Key => "key",
            Sound::Output => "output",
            Sound::Scroll => "scroll",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_goes_by_its_key_on_the_wire() {
        for &s in Sound::ALL {
            assert_eq!(serde_json::to_string(&s).unwrap(), format!("\"{}\"", s.key()));
            assert!(!s.name().is_empty() && !s.about().is_empty());
            assert_eq!(Sound::from_key(s.key()), Some(s));
        }
        assert_eq!(Sound::from_key("boom"), None);
    }
}
