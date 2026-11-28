// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the microphone heard means for the talk, decided in one place: a
//! finished phrase is the assistant's own echo, a «угу» said over its
//! speech, «стоп», «выключи микрофон» and «включи микрофон» around a
//! paused microphone ([`mic`]), or a request
//! for the agent ([`phrase`]); words heard over the speech stop it or not
//! ([`over_speech`]). Pure: [`super::Talk`] gathers the moment, and acts on
//! the verdict. The words themselves are [`heard`]'s and [`mic`]'s.
//!
//! Two rules came from the talk of 2026-11-11 (#1107, #1108): a «угу» said
//! over the speech never stops it, cut off by it or not; and of a phrase
//! that began in the speakers' echo, only what was heard while the speakers
//! could be heard may be echo — the rest is the user's.
//!
//! A third came the same evening: «Выключи микрофон.», said 0.9 s after the
//! dispatcher had explained that phrase aloud, was thrown away as echo (all
//! its words were in the speech), and nothing told the user. With the
//! speakers taken out of the microphone a command to it is the user's
//! ([`Moment::cancelled`]); and it is judged before «стоп», since «хватит
//! слушать» is one too.

use super::{heard, mic};

/// How much of a finished phrase the speakers may have come back in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoPart {
    /// None of it: it began well after the speech, and the speech is over.
    Nothing,
    /// All of it: the speakers play, or have just stopped, as it ends.
    Whole,
    /// Its first words, so many: the rest came after the echo's tail.
    Head(usize),
}

/// Where the talk is when a phrase ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub echo: EchoPart,
    /// The speech plays (or waits its turn to), or the phrase cut it off:
    /// the phrase was said over it.
    pub over_speech: bool,
    /// The microphone is paused: the phrase was said to someone else.
    pub held: bool,
    /// The agent works on a turn, or a phrase sent has no answer yet.
    pub busy: bool,
    /// The speakers are taken out of the microphone (the echo canceller):
    /// what leaks of them are bits of words, never a command whole.
    pub cancelled: bool,
}

/// What a finished phrase was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The speakers coming back through the microphone: the speech goes on.
    Echo,
    /// A «угу» over the speech: it only listened, the speech goes on.
    Listening,
    /// «Включи микрофон»: the pause is over; `then`, a request said after
    /// it («Я вернулся. Что с задачей?»).
    Back { then: Option<String> },
    /// Said to someone else while the microphone is paused: nothing.
    Aside,
    /// «Стоп»: the speech is silenced; `turn`: the agent's turn stops too.
    Stop { turn: bool },
    /// «Выключи микрофон», «подожди»: the microphone pauses; `first`, a
    /// request said before it («Посмотри логи. Выключи микрофон.»), is sent.
    Hold { first: Option<String> },
    /// The user's words for the agent.
    Request,
}

/// What a finished phrase `text` was, at `moment`; `said`: what the
/// speakers may have played into it.
pub fn phrase(text: &str, moment: &Moment, said: &[String]) -> Verdict {
    let command = if moment.held { mic::on(text) } else { mic::off(text) };
    if !(moment.cancelled && command.is_some()) && is_echo(text, moment.echo, said) {
        return Verdict::Echo;
    }
    if moment.held {
        // The rest was said to someone else.
        return command.map_or(Verdict::Aside, |then| Verdict::Back { then });
    }
    // Whether it cut the speech off or not: a word under the threshold
    // never does (#1107).
    if moment.over_speech && heard::is_backchannel(text) {
        return Verdict::Listening;
    }
    if let Some(first) = command {
        return Verdict::Hold { first };
    }
    if heard::is_stop(text) {
        // Said over the speech or its echo, it was meant for the speech;
        // in silence, for the agent's turn.
        return Verdict::Stop { turn: moment.echo == EchoPart::Nothing && moment.busy };
    }
    Verdict::Request
}

/// Whether phrase `text` is the speakers' echo: the part of it heard while
/// they could be heard is mostly the words of `said`, and the rest has no
/// word of its own (a word of the speech in it is the recogniser running
/// late). A question begun just after the speech and going on for
/// seconds is the user's however many of the speech's words it has (#1108).
pub fn is_echo(text: &str, part: EchoPart, said: &[String]) -> bool {
    match part {
        EchoPart::Nothing => false,
        EchoPart::Whole => heard::is_echo(text, said),
        EchoPart::Head(n) => {
            let (head, rest) = split(text, n);
            heard::is_echo(&head, said) && heard::own_words(&rest, said) == 0
        }
    }
}

/// `text`'s first `n` words, and the others.
pub fn split(text: &str, n: usize) -> (String, String) {
    let words = heard::words(text);
    let n = n.min(words.len());
    (words[..n].join(" "), words[n..].join(" "))
}

/// What words heard over the speech do to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Nothing,
    /// «Стоп» from the user: the speech is silenced, and only it.
    Stop,
    /// The user talks over the answer: it stops, their phrase follows.
    BargeIn,
}

/// What the interim heard over the speech does to it: `new`, the phrase
/// since the speech began, and `tail`, its end that may still change;
/// `cancelled`: the speakers are taken out of the microphone.
pub fn over_speech(new: &str, tail: &str, said: &[String], cancelled: bool) -> Over {
    if heard::is_users_stop(new, said) {
        return Over::Stop;
    }
    if heard::is_barge_in(tail, said, cancelled) || heard::is_barge_in(new, said, cancelled) {
        return Over::BargeIn;
    }
    Over::Nothing
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The dispatcher's last six answers in the talk of 2026-11-11 (chat 195),
    /// as the speakers played them.
    pub(in crate::talk) const SIX: [&str; 6] = [
        "Три проверки прошли. Меню лимита работает, окна «пять часов» нет, потому что сервер его сейчас просто не присылает.",
        "Да, вы правы, это надо было учесть. Я попросил задачу 129 убрать из интерфейса всё, что рассчитано на пятичасовое окно.",
        "Я вернул к этому задачу 175, которая делала перенос проверок на отдельный стол.",
        "Завёл задачу на полное ревью System Brain. Она ничего не меняет, только проверяет каждую находку по коду.",
        "CI работает: поезд идёт. Это пять флаков в headless-проверках, два флакующих теста. Сейчас чинится только один флак, задача 197.",
        "Я завёл задачу на все баги CI, кроме одного флака, который уже доделывает задача 197. Она будет искать настоящие причины, а не гасить флаки повтором.",
    ];
    pub(in crate::talk) const QUESTION: &str = "А что такое флак? Расскажи, я чего не что-то не понял, флаки — это что такое?";
    const SPEECH: &str = "Я установил Docker и проверил его работу. Теперь запускаю контейнер с базой.";

    fn said(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|s| s.to_string()).collect()
    }

    fn moment(echo: EchoPart, over_speech: bool) -> Moment {
        Moment { echo, over_speech, held: false, busy: true, cancelled: false }
    }

    /// Every case at once: whether the speech plays (or the phrase cut it
    /// off), how much of the phrase is in its echo, and the phrase — short or
    /// long, the speech's words or the user's.
    #[test]
    fn every_phrase_in_every_moment() {
        use EchoPart::*;
        use Verdict::*;
        let said = said(&[SPEECH]);
        let cases: &[(&str, EchoPart, bool, Verdict)] = &[
            // Over the speech.
            ("Угу.", Whole, true, Listening),
            ("ага, понятно", Whole, true, Listening),
            ("да", Whole, true, Listening),
            ("Нет.", Whole, true, Request),
            ("установил Docker и проверил", Whole, true, Echo),
            ("запускаю контейнер", Whole, true, Echo),
            ("А что за база такая?", Whole, true, Request),
            ("Подожди, отмени это", Whole, true, Request),
            ("Стоп", Whole, true, Stop { turn: false }),
            ("Подожди", Whole, true, Hold { first: None }),
            // Just after it, all of it in the echo's tail.
            ("установил Docker", Whole, false, Echo),
            ("Да.", Whole, false, Request),
            ("Стоп", Whole, false, Stop { turn: false }),
            ("покажи все окна", Whole, false, Request),
            // Begun in the tail, gone on long after it.
            ("установил docker", Head(2), false, Echo),
            ("установил docker и проверил", Head(2), false, Echo),
            ("установил docker а теперь удали его", Head(2), false, Request),
            ("контейнер с базой удали его", Head(0), false, Request),
            // In silence: the same words are the user's.
            ("установил Docker и проверил", Nothing, false, Request),
            ("Угу.", Nothing, false, Request),
            ("Стоп", Nothing, false, Stop { turn: true }),
            ("Подожди", Nothing, false, Hold { first: None }),
        ];
        for (text, echo, over, verdict) in cases {
            assert_eq!(phrase(text, &moment(*echo, *over), &said), *verdict, "{text:?} {echo:?} over the speech: {over}");
            // The canceller changes nothing for what is no command.
            if !matches!(verdict, Hold { .. }) {
                let cancelled = Moment { cancelled: true, ..moment(*echo, *over) };
                assert_eq!(phrase(text, &cancelled, &said), *verdict, "{text:?} {echo:?} cancelled");
            }
        }
    }

    #[test]
    fn on_hold_only_the_end_of_it_is_heard() {
        let said = said(&[SPEECH]);
        let held = Moment { held: true, ..moment(EchoPart::Nothing, false) };
        assert_eq!(phrase("Я вернулся", &held, &said), Verdict::Back { then: None });
        for aside in ["Угу.", "стоп", "Алло, да, сейчас посмотрю"] {
            assert_eq!(phrase(aside, &held, &said), Verdict::Aside, "{aside}");
        }
    }

    /// 2026-11-11 13:59: a question begun 0.7 s after the speech, going on
    /// for six seconds, was thrown away as echo: half its words were in the
    /// last six answers.
    #[test]
    fn a_question_begun_in_the_echo_tail_is_the_users() {
        let six = said(&SIX);
        let last = said(&SIX[5..]);
        // However much of it came in the tail, and against all six answers.
        for head in 0..=3 {
            assert_eq!(phrase(QUESTION, &moment(EchoPart::Head(head), false), &six), Verdict::Request, "{head} words in the tail");
        }
        // Against the speech that could come back, it is the user's even whole.
        assert_eq!(phrase(QUESTION, &moment(EchoPart::Whole, false), &last), Verdict::Request);
        // The speech's own words late from the recogniser are still echo.
        assert!(is_echo("доделывает задача 197 гасить флаки", EchoPart::Head(1), &last));
    }

    /// 2026-11-11 17:50:57: the dispatcher said «…например «выключи
    /// микрофон» или «не слушай», без других слов»; 0.9 s later the user's
    /// voice began, its words came after the echo's tail (`Head(0)`), and
    /// «Выключи микрофон.» was thrown away as echo, silently.
    #[test]
    fn a_command_after_the_speech_that_named_it_is_the_users() {
        let speech = said(&["Скорее всего, потому что вы сказали «окей, выключу микрофон», а срабатывает только отдельная фраза \
            целиком, например «выключи микрофон» или «не слушай», без других слов."]);
        let cancelled = |echo| Moment { cancelled: true, ..moment(echo, false) };
        for echo in [EchoPart::Head(0), EchoPart::Head(2), EchoPart::Whole] {
            assert_eq!(phrase("Выключи микрофон.", &cancelled(echo), &speech), Verdict::Hold { first: None }, "{echo:?}");
            assert_eq!(phrase("Не слушай.", &cancelled(echo), &speech), Verdict::Hold { first: None }, "{echo:?}");
            // Words of the speech that are no command stay its echo.
            assert_eq!(phrase("срабатывает только отдельная фраза", &cancelled(echo), &speech), Verdict::Echo, "{echo:?}");
        }
        // Back from the pause, the same.
        let held = Moment { held: true, ..cancelled(EchoPart::Whole) };
        assert_eq!(phrase("Включи микрофон.", &held, &said(&["Не слушаю. Скажите «включи микрофон»."])), Verdict::Back { then: None });
        // With no canceller the speakers are in the microphone whole: their words stay echo.
        assert_eq!(phrase("Выключи микрофон.", &moment(EchoPart::Whole, false), &speech), Verdict::Echo);
    }

    #[test]
    fn a_command_goes_before_a_stop_and_keeps_the_request_said_with_it() {
        let said = said(&[SPEECH]);
        let quiet = moment(EchoPart::Nothing, false);
        assert_eq!(phrase("Хватит слушать.", &quiet, &said), Verdict::Hold { first: None });
        assert_eq!(phrase("Стоп. Подожди.", &quiet, &said), Verdict::Hold { first: None });
        assert_eq!(phrase("Стоп.", &quiet, &said), Verdict::Stop { turn: true });
        assert_eq!(phrase("Покажи окна. Подожди.", &quiet, &said), Verdict::Hold { first: Some("Покажи окна.".into()) });
        let held = Moment { held: true, ..quiet };
        assert_eq!(phrase("Я вернулась. Что с задачей?", &held, &said), Verdict::Back { then: Some("Что с задачей?".into()) });
        assert_eq!(phrase("Да, сейчас приду. Включи микрофон.", &held, &said), Verdict::Back { then: None });
    }

    #[test]
    fn a_phrase_is_split_by_words() {
        assert_eq!(split("А что такое флак?", 2), ("а что".into(), "такое флак".into()));
        assert_eq!(split("угу", 5), ("угу".into(), String::new()));
    }

    #[test]
    fn words_over_the_speech_stop_it_or_not() {
        let said = said(&[SPEECH]);
        for (new, tail, cancelled, over) in [
            ("", "угу", true, Over::Nothing),
            ("", "угу ну да", true, Over::Nothing),
            ("угу ну да", " ага понятно", false, Over::Nothing),
            ("", "да нет", false, Over::Nothing),
            ("", "установил docker и проверил", false, Over::Nothing),
            ("стоп", "", false, Over::Stop),
            ("", "погоди-ка", true, Over::BargeIn),
            ("", "погоди-ка", false, Over::Nothing),
            ("", "подожди минутку", false, Over::BargeIn),
            ("угу", " а что за файл", true, Over::BargeIn),
        ] {
            assert_eq!(over_speech(new, tail, &said, cancelled), over, "{new:?}+{tail:?} cancelled: {cancelled}");
        }
    }
}
