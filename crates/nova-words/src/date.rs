// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A day of the year in words, as a person says it aloud («29 ноября», «November 29»): for text that goes to
//! speech, where «29.11» is read as a number and heard as another date (#2787). The screen may keep its digits.

use crate::lang::{current, Lang};

/// The months as they follow a day: Russian and Ukrainian in the genitive («29 ноября»), Slovak too
/// («29. novembra»), English in the nominative («November 29»).
const MONTHS: [[&str; 12]; 4] = [
    ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"],
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
    ["січня", "лютого", "березня", "квітня", "травня", "червня", "липня", "серпня", "вересня", "жовтня", "листопада", "грудня"],
    ["januára", "februára", "marca", "apríla", "mája", "júna", "júla", "augusta", "septembra", "októbra", "novembra", "decembra"],
];

/// Day `day` of month `month` (1–12) in the current language: «29 ноября», «November 29», «29 листопада»,
/// «29. novembra». A month out of range gives the digits, as nothing better can be said.
pub fn day_month(day: u8, month: u8) -> String {
    day_month_in(current(), day, month)
}

/// [`day_month`] in `lang`.
pub fn day_month_in(lang: Lang, day: u8, month: u8) -> String {
    let Some(i) = usize::from(month).checked_sub(1).filter(|&i| i < 12) else { return format!("{day}.{month:02}") };
    let row = match lang {
        Lang::Ru => 0,
        Lang::En => 1,
        Lang::Uk => 2,
        Lang::Sk => 3,
    };
    let name = MONTHS[row][i];
    match lang {
        Lang::En => format!("{name} {day}"),
        Lang::Sk => format!("{day}. {name}"),
        Lang::Ru | Lang::Uk => format!("{day} {name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_said_with_its_month_in_words_by_each_language() {
        assert_eq!(day_month_in(Lang::Ru, 29, 11), "29 ноября");
        assert_eq!(day_month_in(Lang::Ru, 1, 3), "1 марта");
        assert_eq!(day_month_in(Lang::En, 29, 11), "November 29");
        assert_eq!(day_month_in(Lang::Uk, 29, 11), "29 листопада");
        assert_eq!(day_month_in(Lang::Sk, 29, 11), "29. novembra");
        assert_eq!(crate::lang::with(Lang::En, || day_month(2, 1)), "January 2");
    }

    #[test]
    fn a_month_out_of_range_keeps_its_digits() {
        assert_eq!(day_month_in(Lang::Ru, 5, 0), "5.00");
        assert_eq!(day_month_in(Lang::Ru, 5, 13), "5.13");
    }
}
