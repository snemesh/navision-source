// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phrases that pause the conversation's microphone and bring it back
//! («выключи микрофон» … «включи микрофон»), all in one place, and how a
//! finished phrase is matched against them. Talk waits on a pause
//! ([`super::Talk::mic_off`]): nothing heard is sent or interrupts, and
//! the microphone dozes — the engine hears it only while a voice is on it
//! (`nova-voxd`'s `doze`), to find the phrase that brings it back. These
//! are the quick way: the agent talked to also pauses it by what the user
//! means («дай поговорить по телефону»), with its tool `pause_microphone`
//! ([`nova_agent::PAUSE_MICROPHONE`]); only these phrases bring it back,
//! since the agent hears nothing while it is paused.
//!
//! A phrase obeys when one of its sentences is one of [`OFF`] or [`ON`]
//! whole, word for word in that order, with nothing but [`AROUND`] words
//! besides («Так, Нова, выключи микрофон, пожалуйста»): the whole phrase,
//! its last sentence («Окей, понял. Выключи микрофон.» — the recogniser
//! glues what was said in one breath, and puts the stops), or, to bring
//! the microphone back, its first («Я вернулся. Что с задачей?» — the rest
//! is a request). So the same words inside a sentence of something else
//! — «включи микрофон в зуме», «надо выключить микрофон», «я выключил
//! микрофон» — are a request or talk with someone else, never the command;
//! a bare «слушай», which begins many a phrase to a person in the room,
//! brings nothing back.
//!
//! To add a phrase: a line in [`OFF`] or [`ON`]; words are separated by
//! spaces, forms of one word by `|`, written as [`super::heard::words`]
//! spells them (lower case, «е» for «ё»).

use super::heard::{self, words};

/// Phrases that pause the microphone: someone to talk to in the room or
/// on the phone. «Выключу микрофон» is the user telling what they are
/// about to do (2026-11-11: it went to the dispatcher as a request); a
/// past form («я выключил микрофон») tells what was done, and is talk.
pub const OFF: &[&str] = &[
    // ru
    "выключи|выключите|выключай|выключайте|выключить|выключу|выключаю|выключим|выключаем|отключи|отключите|отключай|отключайте|отключить|\
     отключу|отключаю|отключим|отключаем|выруби|вырубай|вырубить|вырублю|заглуши микрофон|микрофончик",
    "микрофон|микрофончик выключи|выключите|выключай|выключить|выключу|выключаю|отключи|отключите|отключить|отключу|отключаю|выруби",
    "поставь|поставьте|поставлю|ставлю|ставь микрофон на паузу",
    "пауза микрофона|микрофон",
    "не слушай|слушайте",
    "перестань|перестаньте|хватит|прекрати|прекратите слушать",
    "подожди|подождите|погоди|погодите",
    "пауза",
    "мьют",
    // en
    "mute",
    "mute microphone|mic",
    "mute the microphone|mic",
    "turn|switch off the microphone|mic",
    "turn|switch the microphone|mic off",
    "stop listening",
    "wait",
    "hold on",
    "pause",
    // uk
    "вимкни|вимкніть|вимкну|вимикаю мікрофон",
    "мікрофон вимкни|вимкніть",
    "не слухай|слухайте",
    "зачекай|зачекайте|почекай|почекайте",
    // sk
    "vypni|vypnite mikrofón|mikrofon",
    "mikrofón|mikrofon vypni|vypnite",
    "nepočúvaj|nepočúvajte",
    "počkaj|počkajte",
    "pauza",
];

/// Phrases that bring the microphone back.
pub const ON: &[&str] = &[
    // ru
    "включи|включите|включай|включайте|включить|включу|включаю|включим|включаем|вруби|врубай|врубить|врублю микрофон|микрофончик",
    "микрофон|микрофончик включи|включите|включай|включить|включу|включаю|вруби",
    "слушай|слушайте снова|опять|дальше",
    "снова|опять слушай|слушайте",
    "можешь|можете слушать",
    "продолжай|продолжайте слушать",
    "вернулся|вернулась|вернулись",
    "продолжаем|продолжим",
    "сними|снимите микрофон с паузы",
    "анмьют",
    // en
    "unmute",
    "unmute microphone|mic",
    "unmute the microphone|mic",
    "turn|switch on the microphone|mic",
    "turn|switch the microphone|mic on",
    "listen again",
    "start listening",
    "back",
    "resume",
    // uk
    "увімкни|увімкніть|увімкну|вмикаю мікрофон",
    "мікрофон увімкни|увімкніть",
    "слухай|слухайте знову",
    "знову слухай|слухайте",
    "повернувся|повернулася|повернулися",
    "продовжуємо|продовжимо",
    // sk
    "zapni|zapnite mikrofón|mikrofon",
    "mikrofón|mikrofon zapni|zapnite",
    "počúvaj|počúvajte znova",
    "vrátil|vrátila|vrátili",
    "pokračujeme|pokračujme",
];

/// Words that may go with a command and change nothing: whom it is said
/// to, «пожалуйста», a «так», «окей», «э-э» it begins with, for how long
/// and why («на минутку, у меня звонок»). Any other word makes the
/// sentence a request, sent as one.
const AROUND: &[&str] = &[
    "нова", "помощник", "диспетчер", "пожалуйста", "минутку", "минуточку", "минуту", "секунду", "секундочку", "сек", "немного", "чуть", "на",
    "время", "пока", "ненадолго", "пару", "минут", "у", "меня", "звонок", "звонят", "мне", "сейчас", "я", "мы", "снова", "опять", "все", "ну",
    "давай", "давайте", "тут", "так", "ладно", "хорошо", "ок", "окей", "уже", "а", "ка", "можешь", "можете", "слушай", "стоп", "э", "ээ", "эм",
    "м", "мм", "ой", "эй", "алло", "понял", "поняла", "спасибо", // ru
    "nova", "a", "minute", "second", "please", "i", "im", "m", "am", "ll", "will", "we", "re", "are", "have", "call", "now", "again", "ok",
    "okay", "the", "so", "well", "hey", "um", "uh", "can", "you", "for", // en
    "хвилинку", "хвилину", "трохи", "будь", "ласка", "мене", "дзвінок", "дзвонять", "мені", "зараз", "знову", "вже", // uk
    "minútku", "chvíľu", "sekundu", "prosím", "mám", "hovor", "volajú", "teraz", "som", "sme", "znova", "už", "tu", // sk
];

/// The marks that end a sentence, as the recogniser puts them.
const STOPS: &[char] = &['.', '!', '?', '…', ';'];

/// «Выключи микрофон», «не слушай», «подожди»…: the microphone pauses.
pub fn is_off(text: &str) -> bool {
    off(text).is_some()
}

/// The microphone pauses: what the phrase asked before the command, if
/// anything («Посмотри логи. Выключи микрофон.» — sent, then the pause).
/// `None`: no command.
pub fn off(text: &str) -> Option<Option<String>> {
    if said(text, OFF) {
        return Some(None);
    }
    let (before, last) = last_sentence(text);
    said(last, OFF).then(|| request(before))
}

/// «Включи микрофон», «слушай снова», «я вернулся»…: it is back.
pub fn is_on(text: &str) -> bool {
    on(text).is_some()
}

/// The microphone is back: what the phrase asks after the command, if
/// anything («Я вернулся. Что с задачей?»). What comes before it was said
/// to someone else. `None`: no command.
pub fn on(text: &str) -> Option<Option<String>> {
    if said(text, ON) {
        return Some(None);
    }
    let (_, last) = last_sentence(text);
    if said(last, ON) {
        return Some(None);
    }
    let (first, after) = first_sentence(text);
    said(first, ON).then(|| request(after))
}

/// What is left of a phrase besides its command, worth sending: not only
/// [`AROUND`] words, a stop word or a «угу».
fn request(rest: &str) -> Option<String> {
    let rest = rest.trim();
    let words = words(rest);
    let empty = words.iter().all(|w| AROUND.contains(&w.as_str())) || heard::is_stop(rest) || heard::is_backchannel(rest);
    (!empty).then(|| rest.to_string())
}

/// `text` before its last sentence, and that sentence.
fn last_sentence(text: &str) -> (&str, &str) {
    let body = text.trim_end().trim_end_matches(STOPS);
    match body.rfind(STOPS) {
        Some(at) => body.split_at(at + body[at..].chars().next().map_or(1, char::len_utf8)),
        None => ("", body),
    }
}

/// `text`'s first sentence, and the rest.
fn first_sentence(text: &str) -> (&str, &str) {
    let body = text.trim_start();
    match body.find(STOPS) {
        Some(at) => {
            let (first, rest) = body.split_at(at);
            (first, rest.trim_start_matches(STOPS))
        }
        None => (body, ""),
    }
}

/// `text` is one of `phrases`, whole.
fn said(text: &str, phrases: &[&str]) -> bool {
    let heard = words(text);
    phrases.iter().any(|p| is(&heard, p))
}

/// `heard` is `phrase`'s words in its order, with only [`AROUND`] words
/// between and around them.
fn is(heard: &[String], phrase: &str) -> bool {
    let want: Vec<&str> = phrase.split_whitespace().collect();
    let mut at = 0;
    for word in heard {
        if want.get(at).is_some_and(|forms| forms.split('|').any(|f| f == word)) {
            at += 1;
        } else if !AROUND.contains(&word.as_str()) {
            return false;
        }
    }
    at == want.len()
}

#[cfg(test)]
mod tests {
    use super::super::{Do, Heard, ListenState, Phase, Talk};
    use super::*;
    use crate::words::talk::{back, mic_off_said};
    use std::time::Instant;

    #[test]
    fn the_commands_whole_with_words_around_them() {
        for off in ["Выключи микрофон.", "Нова, выключи микрофон, пожалуйста!", "Микрофон выключи", "Не слушай.", "Пауза микрофона", "Подожди, у меня звонок.", "Пауза.", "Mute the mic, please", "Не слухай", "Vypni mikrofón"] {
            assert!(is_off(off), "{off}");
            assert!(!is_on(off), "{off}");
        }
        for on in ["Включи микрофон.", "Слушай снова!", "Снова слушай", "Я вернулся.", "Всё, я вернулась", "Продолжаем.", "Можешь слушать", "Unmute", "I'm back", "Turn the microphone on", "Увімкни мікрофон"] {
            assert!(is_on(on), "{on}");
            assert!(!is_off(on), "{on}");
        }
    }

    #[test]
    fn the_same_words_inside_a_longer_phrase_are_no_command() {
        for talk in [
            "Включи микрофон в зуме",
            "Надо выключить микрофон",
            "Слушай",
            "Слушай, а ты придёшь завтра?",
            "Не слушай его",
            "Я вернулся домой поздно",
            "Подожди, отмени это",
            "Микрофон",
            "Выключи свет",
            "Продолжаем разбор задачи",
            "",
        ] {
            assert!(!is_off(talk) && !is_on(talk), "{talk:?}");
        }
    }

    /// 2026-11-11: «Окей, выключу микрофон.» went to the dispatcher as a
    /// request; the recogniser puts stops and glues sentences said in one
    /// breath, and a «так», «окей», «ну» begins many a phrase.
    #[test]
    fn every_form_the_user_says_and_the_recogniser_writes() {
        for text in [
            "Окей, выключу микрофон.",
            "Так, выключи микрофон.",
            "Ну, выключи-ка микрофон!",
            "Выключи, пожалуйста, микрофон.",
            "Отключи микрофон",
            "Выключаю микрофон.",
            "Выключить микрофон.",
            "Нова, можешь выключить микрофон?",
            "ВЫКЛЮЧИ МИКРОФОН",
            "Э-э, выключи микрофон на минутку.",
            "Слушай, выключи микрофон, мне звонят.",
            "Стоп, хватит слушать.",
            "Перестань слушать",
            "Поставь микрофон на паузу.",
            "Подожди-ка.",
            "Окей, понял. Выключи микрофон.",
            "Стоп. Подожди.",
            "Can you mute the mic for a minute?",
            "I'll mute the mic",
        ] {
            assert_eq!(off(text), Some(None), "{text}");
            assert!(!is_on(text), "{text}");
        }
        for text in [
            "Так, включи микрофон.",
            "Окей, включаю микрофон.",
            "Ну всё, я вернулся!",
            "Включи, пожалуйста, микрофон.",
            "Нова, слушай дальше.",
            "Сними микрофон с паузы.",
            "О, сейчас работает. Прикольно. Включи микрофон.",
            "Да, перезвоню вечером. Я вернулась.",
        ] {
            assert_eq!(on(text), Some(None), "{text}");
            assert!(!is_off(text), "{text}");
        }
    }

    #[test]
    fn a_request_said_with_the_command_is_kept() {
        assert_eq!(off("Посмотри логи сборки. Выключи микрофон."), Some(Some("Посмотри логи сборки.".into())));
        assert_eq!(on("Я вернулся. Что там с задачей?"), Some(Some("Что там с задачей?".into())));
        assert_eq!(on("Включи микрофон. Так."), Some(None), "nothing worth sending after it");
        // The command in the middle of a phrase, or not first while paused: no command.
        assert_eq!(off("Выключи микрофон. Мне надо ответить на письмо, а потом продолжим."), None);
        assert_eq!(on("Алло. Включи микрофон, тебя не слышно. Да, вот так."), None);
    }

    #[test]
    fn the_words_in_a_sentence_of_something_else_are_no_command() {
        for talk in [
            "Так, я выключил микрофон, назвал эту фразу, и мне интересно, ты меня слушаешь или нет.",
            "Слушай, ну, подожди, мы сейчас должны перепроверить вот эту функционал, который позволяет включать и выключать мне микрофон.",
            "Почему микрофон выключается сам?",
            "Выключи микрофон в зуме.",
            "Не выключай микрофон.",
            "Как включить микрофон в телеграме?",
            "Надо выключить микрофон у Пети.",
            "По логике ты сейчас у меня не должна слушать.",
            "Подожди, сейчас допишу и отправлю.",
            "Микрофон плохой.",
        ] {
            assert_eq!(off(talk), None, "{talk}");
            assert_eq!(on(talk), None, "{talk}");
        }
    }

    #[test]
    fn every_phrase_is_written_as_heard_words() {
        for phrase in OFF.iter().chain(ON) {
            for form in phrase.split(|c: char| c == '|' || c.is_whitespace()).filter(|f| !f.is_empty()) {
                assert_eq!(words(form), [form.to_string()], "«{form}» of «{phrase}»: lower case, one word, «е» for «ё»");
            }
        }
        for word in AROUND {
            assert_eq!(words(word), [word.to_string()]);
        }
    }

    fn talking() -> Talk {
        let mut t = Talk::default();
        t.toggle(0);
        t.heard(&Heard::Listening { state: ListenState::On, echo: None, reason: None }, false, Instant::now());
        t
    }

    fn phrase(t: &mut Talk, text: &str) -> Vec<Do> {
        t.heard(&Heard::Phrase(text.into()), false, Instant::now())
    }

    fn spoken(out: &[Do]) -> Vec<&str> {
        out.iter().filter_map(|d| if let Do::Speak { text, .. } = d { Some(text.as_str()) } else { None }).collect()
    }

    #[test]
    fn a_paused_microphone_sends_nothing_and_comes_back_by_voice() {
        let mut t = talking();
        let out = phrase(&mut t, "Выключи микрофон.");
        assert!(out.contains(&Do::Doze(true)), "{out:?}");
        assert_eq!(spoken(&out), [mic_off_said()]);
        assert!(!out.iter().any(|d| matches!(d, Do::Send(_))));
        assert!(t.mic_paused());
        assert_eq!(t.phase(false), Phase::Held);
        // Talk with someone else: nothing is sent, nothing interrupts.
        assert!(t.heard(&Heard::Voice(true), false, Instant::now()).is_empty());
        assert!(t.heard(&Heard::Hearing { text: "Да, я перезвоню через час".into(), tail: String::new() }, false, Instant::now()).is_empty());
        assert!(phrase(&mut t, "Да, я перезвоню через час, слушай").is_empty());
        assert!(phrase(&mut t, "Стоп").is_empty(), "not even a stop word");
        // The microphone restarting in its other mode is still the pause.
        t.heard(&Heard::Listening { state: ListenState::Starting, echo: None, reason: None }, false, Instant::now());
        assert_eq!(t.phase(false), Phase::Held);
        t.heard(&Heard::Listening { state: ListenState::On, echo: None, reason: None }, false, Instant::now());
        let out = phrase(&mut t, "Включи микрофон");
        assert!(out.contains(&Do::Doze(false)), "{out:?}");
        assert_eq!(spoken(&out), [back()]);
        assert!(!t.mic_paused());
        // The conversation goes on as before.
        assert!(phrase(&mut t, "Который час?").contains(&Do::Send("Который час?".into())));
    }

    fn pause_call(seq: u64, id: &str, server: &str) -> crate::Entry {
        let tool = nova_agent::Tool::Other { name: format!("{server} · {}", nova_agent::PAUSE_MICROPHONE), input: serde_json::Value::Null };
        crate::Entry { seq, at: i64::MAX / 2, item: crate::Item::Agent { event: crate::Event::ToolStarted { id: id.into(), tool } } }
    }

    /// «Дай поговорить по телефону»: the agent understood and called its
    /// tool; the pause is the one the phrase makes, once per call, kept
    /// when another chat is talked to.
    #[test]
    fn the_agents_tool_pauses_it_as_the_phrase_does() {
        let mut t = talking();
        t.observe(Some(7), &[]);
        let journal = [pause_call(3, "call1", "dispatch")];
        let out = t.observe(Some(7), &journal);
        assert!(out.contains(&Do::Doze(true)), "{out:?}");
        assert_eq!(spoken(&out), [mic_off_said()]);
        assert!(t.mic_paused());
        assert!(t.observe(Some(7), &journal).is_empty(), "the same call again: nothing");
        // Only a phrase or a click brings it back, and the same call never pauses again.
        assert!(phrase(&mut t, "Включи микрофон").contains(&Do::Doze(false)));
        assert!(t.observe(Some(7), &journal).is_empty() && !t.mic_paused());
        // A chat's voice companion pauses it too; another chat talked to keeps the pause.
        let out = t.observe(Some(7), &[pause_call(3, "call1", "dispatch"), pause_call(4, "call2", "subtasks")]);
        assert!(out.contains(&Do::Doze(true)) && t.mic_paused());
        t.observe(Some(9), &[]);
        assert!(t.mic_paused(), "the pause is the microphone's, not a session's");
        assert!(t.observe(Some(7), &[pause_call(4, "call2", "subtasks")]).is_empty(), "back to the chat: its call is not obeyed twice");
        // Another tool, or talk off: nothing.
        let mut t = talking();
        let other = nova_agent::Tool::Other { name: "dispatch · tasks".into(), input: serde_json::Value::Null };
        let tasks = crate::Entry { seq: 5, at: i64::MAX / 2, item: crate::Item::Agent { event: crate::Event::ToolStarted { id: "c".into(), tool: other } } };
        t.observe(Some(7), &[]);
        assert!(t.observe(Some(7), &[tasks]).is_empty());
        t.toggle(0);
        assert!(t.observe(Some(7), &[pause_call(6, "call3", "dispatch")]).is_empty() && !t.mic_paused());
    }

    /// What is said with the command is not lost: a request before the
    /// pause is sent, a question after «я вернулся» is asked.
    #[test]
    fn a_request_with_the_command_is_sent() {
        let mut t = talking();
        let out = phrase(&mut t, "Посмотри логи сборки. Выключи микрофон.");
        assert!(out.contains(&Do::Send("Посмотри логи сборки.".into())), "{out:?}");
        assert!(out.contains(&Do::Doze(true)) && t.mic_paused());
        let out = phrase(&mut t, "Я вернулся. Что там с логами?");
        assert!(out.contains(&Do::Doze(false)), "{out:?}");
        assert!(out.contains(&Do::Send("Что там с логами?".into())), "{out:?}");
        assert!(spoken(&out).is_empty(), "the answer follows, no «Слушаю» first");
        assert!(!t.mic_paused());
    }

    #[test]
    fn a_click_brings_it_back_and_only_a_paused_one() {
        let mut t = talking();
        assert!(t.mic_on().is_empty(), "not paused");
        assert!(t.mic_off(Instant::now()).contains(&Do::Doze(true)));
        assert!(t.mic_off(Instant::now()).is_empty(), "paused already");
        let out = t.mic_on();
        assert_eq!(out[0], Do::Doze(false));
        assert_eq!(spoken(&out), [back()]);
        // Off, talk has no microphone to pause.
        t.toggle(0);
        assert!(t.mic_off(Instant::now()).is_empty() && !t.mic_paused());
    }
}
