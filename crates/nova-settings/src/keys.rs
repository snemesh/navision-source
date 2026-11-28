// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What controls of Settings name: switches and sliders by what they set,
//! text fields, and how a status line reads.

use serde::{Deserialize, Serialize};

/// On/off settings shown as switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SettingKey {
    VoiceEnabled,
    Solid,
    Motion,
    Dust,
    Autotile,
    /// Mac variants of the layouts (Russian: «/» and «?» on their own key).
    MacLayout,
    /// Swap the «§» and «`» keys of Apple ISO keyboards.
    IsoSwap,
    /// Inverted ("natural") scrolling, as on macOS.
    NaturalScroll,
    /// Claude Desktop on every desktop shows the same Code sessions.
    ClaudeSharedSessions,
    /// A word typed in the wrong layout is typed again in the right one.
    AutoLayout,
    /// A double tap of the left Shift switches the word at the cursor.
    DoubleShift,
    /// A double press of the dictation key pins recording.
    VoiceHandsFree,
    /// Screenshots go to the clipboard too.
    ShotCopy,
    /// A thumbnail waits in the corner after a screenshot.
    ShotThumbnail,
    /// A screenshot opens in «Разметка» at once.
    ShotEditor,
    /// Screenshots show the pointer.
    ShotCursor,
    /// Screen recordings show the pointer.
    RecCursor,
    /// Frames for agents are kept beside a screen recording's video.
    RecFrames,
    /// Other apps (GTK) take NovaOS's look.
    AppLook,
    /// The monitor in Settings → Мониторы varies its refresh (while a
    /// fullscreen window shows).
    Vrr,
    /// …and on the desktop too, not only for fullscreen windows.
    VrrAlways,
    /// The terminal's cursor blinks (Settings → Терминал).
    TermBlink,
    /// The programs' output shows a letter at a time (Settings → Терминал
    /// → «Печать по буквам»).
    TermTyping,
    /// Agents may report aloud (Settings → Голос).
    AgentsSpeak,
    /// The music capsule in the top bar (Settings → Стол и Док).
    MusicBar,
    /// The dock's icons grow under the pointer (Settings → Стол и Док → «Увеличение»).
    DockMagnify,
    /// Settings → Мышь и трекпад: the pointer speeds up with the hand.
    PointerAcceleration,
    /// A tap on the trackpad clicks.
    TapToClick,
    /// Two fingers click right, three the middle.
    TwoFingerClick,
    /// The trackpad rests while the keyboard types.
    TypingRestsTrackpad,
    /// Settings → Помощник: a banner when a session finishes, fails or
    /// waits for an approval while the user looks elsewhere.
    AgentNotices,
    /// Settings → Звуки: the interface sounds, the pointer's ticks, and
    /// the keys typed into a terminal.
    Sounds,
    SoundsHover,
    SoundsTyping,
    /// …and the system's typing while a terminal types out output.
    SoundsTypingOut,
    /// Settings → Клавиатура → «Залипание и повторы»: modifiers one after
    /// another; five Shifts switch it; a second tap locks; the stuck ones
    /// on screen; a sound for each.
    StickyKeys,
    StickyShift5,
    StickyLock,
    StickyShow,
    StickySound,
    /// A key counts only once held for the delay; a sound as it is pressed
    /// and as it counts.
    SlowKeys,
    SlowSound,
    /// A quick second press of the same key does not count.
    BounceKeys,
}

/// The sliders: the glass of Settings → Внешний вид, and the control centre's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SliderKey {
    /// «Прозрачность», 0 to 100 %.
    Transparency,
    /// «Размытие», 0 to the tokens' most px.
    Blur,
    /// The control centre's volume and brightness, 0 to 100 %.
    Volume,
    Brightness,
    /// The music popover's: where the track is, and the player's volume.
    MusicPosition,
    MusicVolume,
    /// Settings → Голос: the speed, along the provider's range.
    SpeechSpeed,
    /// Settings → Мышь и трекпад: the pointer's and the scrolling's speed.
    PointerSpeed,
    ScrollSpeed,
    /// Settings → Стол и Док: how much the dock's icons grow, 0 to 1 along
    /// its range.
    DockMagnify,
    /// Settings → Звуки: how loud the interface sounds are, 0 to 1.
    SoundsVolume,
    /// The Помощник's «Внешний вид»: the conversation's text size, 0 to 1
    /// along `assistant_look::SIZE_MIN..=SIZE_MAX`.
    ChatTextSize,
    /// The control centre's Звук: a program's own stream (its PipeWire id), 0 to 100 %.
    Stream(u32),
    /// Settings → Клавиатура and its «Залипание и повторы»: key repeat,
    /// slow and bounce keys, along [`crate::KeySlider::range`].
    Key(crate::KeySlider),
}

/// The text fields of Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FieldId {
    /// Settings → Голос: a provider's key.
    SpeechKey,
    /// Settings → Голос: the phrase «Прослушать» reads.
    SpeechPhrase,
    /// Settings → Голос: how to speak («Манера речи»).
    SpeechManner,
    /// Settings → Голос: the name of a voice being made.
    CloneName,
    /// Settings → Голосовой ввод → «Словарь»: a new word, and how it is heard.
    DictWord,
    DictHeard,
    /// Settings → Bluetooth → «Дополнительно»: the computer's name, and an
    /// address to pair with.
    BtName,
    BtAddress,
    /// «Добавить агента» → «Своя команда ACP»: its name and its command line.
    AcpName,
    AcpCommand,
    /// «Агенты» → a subscription's page: the name the user gives it.
    SubName,
    /// Помощник → «Итог чата»: the text a chat's summary is asked with.
    SummaryPrompt,
}

/// A text field as it is: its text, the caret and the other end of the
/// selection (bytes into `text`), whether it has the keyboard.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
    pub focused: bool,
    /// Dots instead of the text (a key).
    #[serde(default)]
    pub masked: bool,
    #[serde(default)]
    pub placeholder: String,
}

impl Field {
    /// A masked field's text as stars of the same length, so the caret and
    /// the dots stay where they were: what leaves the compositor of a key.
    pub fn redact(&mut self) {
        if self.masked {
            self.text = "*".repeat(self.text.len());
        }
    }
}

/// A key pressed in the Settings app, for the field of the page that has
/// the focus: the compositor keeps the fields, so the key goes to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeyPress {
    pub key: PressKey,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub logo: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
}

/// A key by what it means to a text field; letters as typed in the layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PressKey {
    Escape,
    Backspace,
    Delete,
    Enter,
    Home,
    End,
    Up,
    Down,
    Left,
    Right,
    Char(char),
    /// One a field does nothing with.
    #[default]
    #[serde(other)]
    Other,
}

/// How a status reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Tone {
    #[default]
    Muted,
    Good,
    Warn,
    Bad,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redacted_key_keeps_its_length_and_caret() {
        let mut f = Field { text: "sk-ключ".into(), caret: 3, anchor: 3, masked: true, ..Default::default() };
        let len = f.text.len();
        f.redact();
        assert_eq!((f.text.len(), f.caret), (len, 3));
        assert!(!f.text.contains("sk"));
        let mut open = Field { text: "фраза".into(), ..Default::default() };
        open.redact();
        assert_eq!(open.text, "фраза", "only a masked field hides");
    }
}
