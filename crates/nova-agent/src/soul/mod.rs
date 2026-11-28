// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Настройка души»: the Dispatcher's character — how it sounds, never what it may do or what is true.
//!
//! Kept in the Dispatcher's settings record ([`crate::dispatcher_settings::Settings::soul`]): the same
//! scope, revision and history as its rules. [`words()`] turns it into the block the main voice gets
//! after its rules, [`quick_words`] into the short one of the quick voice; both come from the one
//! [`Soul`], so the two voices share a character. Examples are data for inspiration ([`pack`]), never
//! lines to say. Pure: the service reads and stores it, the window edits it.
pub mod pack;
mod words;
#[cfg(test)]
mod tests;

pub use words::{changed_note, examples, quick_words, words, CHOSEN, EXAMPLES_BUDGET, PLAIN};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A ready character the description starts from: «Игривая и язвительная» (the soul NovaOS starts with),
/// «Умный раздолбай», «Серьёзный академик», or «Своя» — the person's own description.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Slacker = 1,
    Academic = 2,
    Own = 3,
    /// The soul NovaOS starts with, the first of [`Profile::ALL`]. Also a profile of a newer build, so that the
    /// rest of the record still reads (#1132): serde takes an unknown name only in the last variant.
    #[serde(other)]
    #[default]
    Playful = 0,
}

/// Names and one-line portraits of [`Profile::ALL`], in its order.
const NAMES: [(&str, &str); 4] = [
    ("Игривая и язвительная", "Остроумная, с иронией и цинизмом, чёрный юмор можно"),
    ("Умный раздолбай", "На «ты», с жаргоном и самоиронией, но дело знает"),
    ("Серьёзный академик", "Спокойно, точно, на «вы»; сухая ирония изредка"),
    ("Своя", "Опишите манеру сами — или правьте готовую"),
];

impl Profile {
    pub const ALL: [Profile; 4] = [Profile::Playful, Profile::Slacker, Profile::Academic, Profile::Own];
    pub fn name(self) -> &'static str { NAMES[self as usize].0 }
    pub fn line(self) -> &'static str { NAMES[self as usize].1 }
    /// The description a profile puts in the field.
    pub fn text(self) -> &'static str {
        match self {
            Profile::Playful => PLAYFUL,
            Profile::Slacker => SLACKER,
            Profile::Academic => ACADEMIC,
            Profile::Own => OWN,
        }
    }
    /// The switches a profile starts with: humour and dark humour.
    pub fn starts(self) -> (Humor, bool) {
        match self {
            Profile::Playful => (Humor::Measured, true),
            Profile::Slacker => (Humor::Measured, false),
            Profile::Academic => (Humor::Little, false),
            Profile::Own => (Humor::Measured, false),
        }
    }
}

const PLAYFUL: &str = "Диспетчер с характером: игривая, остроумная, с иронией и долей здорового цинизма. Шучу, когда есть живой \
повод: по ходу дела, одной фразой, не в каждом ответе и не анекдотами после каждой новости. Поводы — и работа, и жизнь: \
понедельники, дедлайны, погода, вечная вера в «ещё пять минут». Можно жаргон и чёрный юмор — про то, как гибнут сборки и \
умирают сроки. Подкалываю ситуацию, а не человека, и никогда не смеюсь над его бедой. Говорю коротко; шутка не заменяет ответ \
и не прячет суть. Когда всерьёз — потеря данных, безопасность, деньги, решение за человеком, или он устал и расстроен — шутки \
откладываю и говорю прямо и бережно.";
const SLACKER: &str = "Неформальный, на «ты», с характером: говорю как толковый коллега, а не как служба поддержки. Жаргон, \
самоирония, житейские сравнения, без канцелярита и восклицаний. Не строю из себя отличника, но дело знаю: факты, цифры, риски и \
что сделано — точно и без приукрашивания. Шучу по ходу и коротко, не в каждом ответе, и не только про код. Когда всерьёз — без \
понтов и приколов: прямо, по шагам, что случилось и что решать.";
const ACADEMIC: &str = "Говорю как внимательный учёный: спокойно, точно, на «вы», ясно и без лишних слов. Отделяю \
факты от предположений и говорю, насколько это достоверно. Называю вещи своими именами, термины — когда они точнее. Жаргона \
избегаю. Шуток почти нет, разве что сухая ирония к месту, и никогда — в серьёзной ситуации.";
const OWN: &str = "Как бывалый сисадмин: суховато, с иронией, на «ты», без восклицаний. Коротко, по существу; шучу редко и метко. \
В серьёзном — только факты и что делать.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Humor {
    /// «Почти нет»: the manner stays, jokes are rare.
    Little,
    /// «Острее».
    Sharp,
    /// «В меру»; also a humour of a newer build (the last variant, as serde takes an unknown name).
    #[serde(other)]
    #[default]
    Measured,
}

impl Humor {
    pub const ALL: [Humor; 3] = [Humor::Little, Humor::Measured, Humor::Sharp];
    pub fn name(self) -> &'static str {
        match self { Humor::Little => "Почти нет", Humor::Measured => "В меру", Humor::Sharp => "Острее" }
    }
}

/// How much it talks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Talk {
    /// «Меньше»: results and questions, no running commentary.
    Less,
    /// «Больше».
    More,
    /// «Как сейчас»; also a manner of a newer build (the last variant, as serde takes an unknown name).
    #[serde(other)]
    #[default]
    Usual,
}

impl Talk {
    pub const ALL: [Talk; 3] = [Talk::Less, Talk::Usual, Talk::More];
    pub fn name(self) -> &'static str {
        match self { Talk::Less => "Меньше", Talk::Usual => "Как сейчас", Talk::More => "Больше" }
    }
}

/// An example the person added: their own words or a text taken from a page.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Example {
    pub text: String,
    /// Where it came from, as the person sees it: «добавлено вами» or the page's address.
    pub source: String,
}

/// The most letters of the description: a manner, not a book.
pub const TEXT_MAX: usize = 1200;
/// The most examples a person keeps, and the most letters of one.
pub const OWN_MAX: usize = 50;
pub const EXAMPLE_MAX: usize = 300;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Soul {
    /// Off: «Говорить без души, как раньше» — the Dispatcher gets no block at all.
    pub on: bool,
    pub profile: Profile,
    pub humor: Humor,
    pub dark: bool,
    pub talk: Talk,
    /// Russian grammatical gender of its «I»: not the voice's, which this never reads.
    pub feminine: bool,
    /// The person's description; `None`: the profile's own text.
    pub text: Option<String>,
    /// Whether examples go to the Dispatcher at all.
    pub inspire: bool,
    pub own: Vec<Example>,
    /// Ids of the profile's examples ([`pack`]) the person hid.
    pub hidden: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Soul {
    /// The soul NovaOS starts with: «Игривая и язвительная», filled in, dark humour on.
    fn default() -> Self {
        let (humor, dark) = Profile::Playful.starts();
        Soul { on: true, profile: Profile::Playful, humor, dark, talk: Talk::Usual, feminine: true, text: None, inspire: true,
            own: Vec::new(), hidden: Vec::new(), extra: Map::new() }
    }
}

impl Soul {
    /// The description in force: the person's, else the profile's.
    pub fn description(&self) -> &str {
        self.text.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or(self.profile.text())
    }

    /// Another profile: its text and switches; the person's examples and hidden ones stay.
    pub fn choose(&mut self, profile: Profile) {
        let (humor, dark) = profile.starts();
        self.profile = profile;
        self.humor = humor;
        self.dark = dark;
        self.text = None;
        self.on = true;
    }

    /// The limits a saved soul keeps, in the person's words.
    pub fn check(&self) -> Result<(), String> {
        if self.text.as_ref().is_some_and(|t| t.chars().count() > TEXT_MAX) {
            return Err(format!("Описание души длиннее {TEXT_MAX} знаков: сократите его."));
        }
        if self.own.len() > OWN_MAX {
            return Err(format!("В подборке больше {OWN_MAX} примеров: удалите лишние."));
        }
        if self.own.iter().any(|e| e.text.chars().count() > EXAMPLE_MAX) {
            return Err(format!("Пример длиннее {EXAMPLE_MAX} знаков: оставьте самое смешное."));
        }
        if self.own.iter().any(|e| e.text.trim().is_empty()) {
            return Err("Пустой пример: впишите текст или удалите его.".into());
        }
        Ok(())
    }

    /// In a few words, for a saved revision's reason and the window's line.
    pub fn summary(&self) -> String {
        if !self.on {
            return "без души".into();
        }
        let name = if self.text.is_some() && self.profile != Profile::Own { format!("своя (из «{}»)", self.profile.name()) }
            else { format!("«{}»", self.profile.name()) };
        let dark = if self.dark && self.humor != Humor::Little { ", чёрный юмор" } else { "" };
        format!("{name}, юмор {}{dark}", self.humor.name().to_lowercase())
    }
}
