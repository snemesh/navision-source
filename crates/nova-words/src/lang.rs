// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The language a program speaks to the person ([`Lang`]): one per
//! process, read once from `NOVA_LANG` (`ru`, `en`, `uk`, `sk`) and changed
//! by [`set`] when the setting changes; Russian when nothing says otherwise.
//! A test speaks another one on its own thread with [`with`].
//! A phrase is written once in every language with [`crate::phrases!`] and
//! asked for by name ([`Text`] in a table); a noun after a count takes its
//! form by [`Forms`].

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// A language of the interface. Russian is the default: NovaOS speaks it
/// unless told otherwise.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum Lang {
    #[default]
    Ru,
    En,
    Uk,
    Sk,
}

/// Every language, in the order a picker lists them.
pub const ALL: [Lang; 4] = [Lang::Ru, Lang::En, Lang::Uk, Lang::Sk];

impl Lang {
    /// Its code, as `NOVA_LANG` and the settings write it.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
            Lang::Uk => "uk",
            Lang::Sk => "sk",
        }
    }

    /// The language a code names: `ru`, `en`, `uk`, `sk`, or a locale that
    /// starts with one (`en_US.UTF-8`).
    pub fn from_code(code: &str) -> Option<Lang> {
        let head = code.trim().get(..2)?.to_ascii_lowercase();
        ALL.into_iter().find(|l| l.code() == head)
    }

    /// Its name in itself, as a picker shows it.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Ru => "Русский",
            Lang::En => "English",
            Lang::Uk => "Українська",
            Lang::Sk => "Slovenčina",
        }
    }

    /// Its name in English, for a model told which language to answer in.
    pub fn english_name(self) -> &'static str {
        match self {
            Lang::Ru => "Russian",
            Lang::En => "English",
            Lang::Uk => "Ukrainian",
            Lang::Sk => "Slovak",
        }
    }

    fn index(self) -> u8 {
        match self {
            Lang::Ru => 0,
            Lang::En => 1,
            Lang::Uk => 2,
            Lang::Sk => 3,
        }
    }
}

/// Not read yet: the first [`current`] reads `NOVA_LANG`.
const UNREAD: u8 = u8::MAX;

static CURRENT: AtomicU8 = AtomicU8::new(UNREAD);

thread_local! {
    /// [`with`]'s language on this thread, over the process's.
    static HERE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// The language this process speaks now.
pub fn current() -> Lang {
    if let Some(lang) = HERE.with(Cell::get) {
        return lang;
    }
    match CURRENT.load(Ordering::Relaxed) {
        UNREAD => {
            let lang = std::env::var("NOVA_LANG").ok().and_then(|c| Lang::from_code(&c)).unwrap_or_default();
            // A `set` that came first wins.
            let _ = CURRENT.compare_exchange(UNREAD, lang.index(), Ordering::Relaxed, Ordering::Relaxed);
            current()
        }
        i => ALL.get(usize::from(i)).copied().unwrap_or_default(),
    }
}

/// Speak `lang` from now on: what is already said stays as it was.
pub fn set(lang: Lang) {
    CURRENT.store(lang.index(), Ordering::Relaxed);
}

/// `f` said in `lang` on this thread, whatever the process speaks: for
/// tests, which run side by side in one process.
pub fn with<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    let before = HERE.with(|h| h.replace(Some(lang)));
    // Back as it was even if `f` panics.
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            HERE.with(|h| h.set(self.0));
        }
    }
    let _restore = Restore(before);
    f()
}

/// A text in every language, for tables built at compile time (a rule's
/// title, a pattern's name); a phrase said in code is a [`crate::phrases!`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    pub ru: &'static str,
    pub en: &'static str,
    pub uk: &'static str,
    pub sk: &'static str,
}

impl Text {
    /// It in the current language.
    pub fn get(&self) -> &'static str {
        self.in_lang(current())
    }

    /// It in every language: to read what any of them wrote.
    pub fn every(&self) -> [&'static str; 4] {
        ALL.map(|lang| self.in_lang(lang))
    }

    pub fn in_lang(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.ru,
            Lang::En => self.en,
            Lang::Uk => self.uk,
            Lang::Sk => self.sk,
        }
    }
}

/// A noun's forms after a count, in every language: Russian, Ukrainian and
/// Slovak have three («1 строка», «3 строки», «5 строк»), English two.
#[derive(Debug, Clone, Copy)]
pub struct Forms {
    pub ru: [&'static str; 3],
    pub en: [&'static str; 2],
    pub uk: [&'static str; 3],
    pub sk: [&'static str; 3],
}

impl Forms {
    /// The form that follows `n` in the current language.
    pub fn of(&self, n: usize) -> &'static str {
        self.in_lang(current(), n)
    }

    /// The form that follows `n` in `lang`.
    pub fn in_lang(&self, lang: Lang, n: usize) -> &'static str {
        match lang {
            Lang::Ru => crate::plural(n, self.ru),
            Lang::Uk => crate::plural(n, self.uk),
            Lang::En if n == 1 => self.en[0],
            Lang::En => self.en[1],
            // Slovak counts by the whole number: «2 súbory», «22 súborov».
            Lang::Sk => match n {
                1 => self.sk[0],
                2..=4 => self.sk[1],
                _ => self.sk[2],
            },
        }
    }

    /// `n` with its noun: «3 строки», «3 lines».
    pub fn count(&self, n: usize) -> String {
        format!("{n} {}", self.of(n))
    }
}

/// Phrases in every language, each a function named for what it says:
///
/// ```
/// nova_words::phrases! {
///     /// The empty list.
///     pub fn nothing() { ru: "Пусто", en: "Nothing here", uk: "Порожньо", sk: "Nič tu nie je" }
///     /// How far a plan got.
///     pub fn plan(done: usize, total: usize) { ru: "план {done}/{total}", en: "plan {done}/{total}", uk: "план {done}/{total}", sk: "plán {done}/{total}" }
/// }
/// use nova_words::lang::{with, Lang};
/// with(Lang::Ru, || {
///     assert_eq!(nothing(), "Пусто");
///     assert_eq!(plan(2, 5), "план 2/5");
/// });
/// ```
///
/// A phrase without arguments is a `&'static str`; with them, a `String`
/// formatted from them by name. Every language is there, or it does not build.
#[macro_export]
macro_rules! phrases {
    () => {};
    (
        $(#[$meta:meta])* $vis:vis fn $name:ident() { ru: $ru:literal, en: $en:literal, uk: $uk:literal, sk: $sk:literal $(,)? }
        $($rest:tt)*
    ) => {
        $(#[$meta])* $vis fn $name() -> &'static str {
            match $crate::lang::current() {
                $crate::lang::Lang::Ru => $ru,
                $crate::lang::Lang::En => $en,
                $crate::lang::Lang::Uk => $uk,
                $crate::lang::Lang::Sk => $sk,
            }
        }
        $crate::phrases!($($rest)*);
    };
    (
        $(#[$meta:meta])* $vis:vis fn $name:ident($($arg:ident: $ty:ty),+ $(,)?) { ru: $ru:literal, en: $en:literal, uk: $uk:literal, sk: $sk:literal $(,)? }
        $($rest:tt)*
    ) => {
        $(#[$meta])* $vis fn $name($($arg: $ty),+) -> String {
            match $crate::lang::current() {
                $crate::lang::Lang::Ru => format!($ru),
                $crate::lang::Lang::En => format!($en),
                $crate::lang::Lang::Uk => format!($uk),
                $crate::lang::Lang::Sk => format!($sk),
            }
        }
        $crate::phrases!($($rest)*);
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    crate::phrases! {
        fn empty() { ru: "Пусто", en: "Empty", uk: "Порожньо", sk: "Prázdne" }
        fn plan(done: usize, total: usize) { ru: "план {done}/{total}", en: "plan {done} of {total}", uk: "план {done}/{total}", sk: "plán {done}/{total}" }
    }

    const LINES: Forms = Forms { ru: ["строка", "строки", "строк"], en: ["line", "lines"], uk: ["рядок", "рядки", "рядків"], sk: ["riadok", "riadky", "riadkov"] };
    const TITLE: Text = Text { ru: "Охрана", en: "Guard", uk: "Охорона", sk: "Stráž" };

    #[test]
    fn every_language_says_its_own() {
        // `set`, process-wide, is tested in its own process: `tests/lang_set.rs`.
        with(Lang::Ru, || assert_eq!((empty(), plan(2, 5), LINES.count(3), TITLE.get()), ("Пусто", "план 2/5".into(), "3 строки".into(), "Охрана")));
        with(Lang::En, || {
            assert_eq!((empty(), plan(2, 5), LINES.count(1), LINES.count(21), TITLE.get()), ("Empty", "plan 2 of 5".into(), "1 line".into(), "21 lines".into(), "Guard"));
        });
        with(Lang::Uk, || assert_eq!((empty(), LINES.count(3), LINES.count(11)), ("Порожньо", "3 рядки".into(), "11 рядків".into())));
        with(Lang::Sk, || {
            assert_eq!((empty(), plan(2, 5), LINES.count(3), LINES.count(22)), ("Prázdne", "plán 2/5".into(), "3 riadky".into(), "22 riadkov".into()));
        });
        with(Lang::Ru, || {
            with(Lang::Sk, || {});
            assert_eq!(current(), Lang::Ru, "back as it was");
        });
    }

    #[test]
    fn codes_and_locales_name_a_language() {
        assert_eq!(Lang::from_code("en_US.UTF-8"), Some(Lang::En));
        assert_eq!(Lang::from_code(" SK "), Some(Lang::Sk));
        assert_eq!(Lang::from_code("de"), None);
        assert_eq!(Lang::from_code("u"), None);
        for lang in ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
    }
}
