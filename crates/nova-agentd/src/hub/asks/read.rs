// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a task's answer ends by asking the person, read off its words:
//! once per turn's end, no model, a few microseconds (#1280).
//!
//! Only the end of the answer is read — its last paragraphs — with code,
//! tables and quoted words («…», "…", `…`) left out: a report that quotes
//! «жду вашего решения» does not ask it. What asks for sure: a phrase that
//! waits for the person («жду вашего решения», «нужно ваше решение»,
//! «should I …»), a «Вопрос:» line, a question to «вы»/«you», a short
//! question that names the step it waits to take («Влить его?», «Открыть
//! PR?»: chats 377 and 374, 2026-11-14), or a request with a question in
//! it («скажите, вливать?», «let me know which…»). A request is how a step
//! of instructions is written too (#1612: «пока агент рассуждает, скажите
//! что-то новое» in a manual check): in a list or with what follows it
//! («затем…», «…должен прерваться») it asks nothing, and a bare one
//! («подтвердите, и я волью») is a doubt, as is a question with no such
//! mark or an offer («если хотите, могу…»): the service model decides
//! ([`super::judge`]). Advice for some day («сообщите, если повторится»)
//! and work put off («проверю после установки») ask nothing: the work does
//! not wait on the person. The words are in [`super::words`].
//!
//! A question that ends the answer but for a short word on what to do with
//! its answer, set off by a comma or a dash («Подтверждаешь отправку? Если
//! да, дай код согласия.», «…? If yes, …») asks too. Before s646 such an
//! end read as nothing, the question not being the last sentence, and a
//! dispatcher's question for the person's own consent was neither shown
//! nor waited on. «Если нет кеша, …» or «If not cached, …» is a condition,
//! not the answer's word: it asks nothing.

use super::words::{is_item, CHOICE, REQUESTS, STEP, WAITS, YOURS};

/// The last paragraphs read: where an answer leaves its question.
const TAIL_PARAGRAPHS: usize = 3;
/// The most of the answer's end read, in characters.
const TAIL_CHARS: usize = 1500;
/// The question is kept up to this many characters: a banner's two lines
/// and a dispatcher's line; the task's chat has it whole.
pub(crate) const QUESTION_CHARS: usize = 300;

/// What the end of an answer says to the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading {
    /// It asks: the question, as written.
    Asks(String),
    /// It may ask: the excerpt and whether the original sentence ended in a question mark.
    /// An excerpt can have been cut before that mark.
    Maybe(String, bool),
    No,
}

/// Words that ask what to do, in a sentence ending with a question mark.
const ASKING_WHAT: [&str; 12] = [
    "should i ", "shall i ", "do you want", "would you like", "which option", "how should i", "чинить ли", "делать ли", "продолжать ли",
    "нужно ли", "стоит ли", "можно ли",
];

/// The person, addressed: a question with it is to them.
const TO_YOU: [&str; 8] = [" вы ", " вам ", " вас ", " ваш", "хотите", " you ", " you?", " your "];

/// The answer's own word that opens a sentence on what to do with it:
/// «Если да, …», «If so — …». Only followed by a comma or a dash ([`if_answer`]).
const IF_ANSWER: [&str; 5] = ["если да", "если нет", "if yes", "if so", "if not"];

/// Advice for a time that may never come («сообщите, если повторится»,
/// «let me know if it happens again»): a condition with one of these asks
/// nothing now, and the work does not wait on it.
const SOMEDAY: [&str; 13] = [
    "повтор", "снова", "ещё раз", "опять", "появится", "появятся", "возникн", "понадоб", "случится", "again", "happens", "comes back", "any issue",
];
/// A condition's words.
const IF: [&str; 5] = [" если ", " когда ", " if ", " when ", " whenever "];

/// Words that end as an infinitive does and are none: a question that
/// starts with one («Память течёт?», «Опять упало?») is a doubt.
const NO_VERBS: [&str; 22] = [
    "память", "опять", "сеть", "печать", "пять", "девять", "десять", "мать", "кровать", "хоть", "чуть", "суть", "путь", "знать", "стать", "часть",
    "есть", "власть", "область", "скорость", "очередь", "почти",
];
/// How an infinitive ends: a vowel before «ть», or «…сти», «…зти», «…чь», each maybe with «ся».
const INFINITIVE: [&str; 11] = ["ать", "ять", "ить", "еть", "уть", "оть", "ыть", "сти", "зти", "чь", "ться"];

/// The go-ahead it waits for, named with the person's «да» in quotes
/// (which [`unquoted`] keeps only when asked to): «сделаю только после вашего «да»».
const YOUR_YES: [&str; 3] = ["вашего «да»", "ваше «да»", "your «yes»"];

/// A question that only names the step it waits to take («Влить его?»,
/// «Открыть PR?», «Перезапустить службу?»): a few words, the first a verb
/// in the infinitive.
fn asks_to_act(sentence: &str) -> bool {
    let words: Vec<&str> = sentence.split_whitespace().collect();
    let first = words.first().map(|w| w.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase()).unwrap_or_default();
    let verb = first.strip_suffix("ся").unwrap_or(&first);
    let infinitive = verb.chars().count() > 3 && INFINITIVE.iter().any(|end| verb.ends_with(end)) && !verb.ends_with("дцать") && !NO_VERBS.contains(&verb);
    sentence.trim_end().ends_with('?') && words.len() <= 6 && infinitive
}

/// `sentence` begins with the answer's word set off by a comma or a dash
/// («Если да, дай код согласия.», «If not — leave it.»), not a condition
/// that goes on («Если нет кеша, …», «If not cached, …»).
fn if_answer(sentence: &str) -> bool {
    let lower = sentence.trim_start().to_lowercase();
    IF_ANSWER.iter().any(|p| lower.strip_prefix(p).is_some_and(|rest| rest.trim_start().starts_with([',', '—', '–', '-'])))
}

/// An offer the work does not wait on: a doubt, not a question.
const OFFER: [&str; 8] = ["если хотите", "если нужно", "могу также", "могу ещё", "if you want", "if you'd like", "if you like", "i can also"];

/// The end of `answer`, read.
pub fn read(answer: &str) -> Reading {
    let paragraphs = tail(answer);
    let mut doubt = None;
    // The latest paragraph first: the question is where the answer stops.
    for (i, paragraph) in paragraphs.iter().rev().enumerate() {
        let sentences = sentences(&paragraph.text);
        for (at, sentence) in sentences.iter().enumerate().rev() {
            let words = format!(" {} ", unquoted(sentence, false).to_lowercase());
            let has = |list: &[&str]| list.iter().any(|p| words.contains(p));
            let question = sentence.trim_end().ends_with('?');
            // Advice for some day asks nothing, not even a doubt; a question is one whatever its words.
            if !question && has(&IF) && has(&SOMEDAY) {
                continue;
            }
            let request = has(REQUESTS);
            // A step of instructions, the person's to take some day (#1612): no question in it. In a
            // list, a request with a choice in it («- выберите, какой оставить») still asks.
            let step = has(STEP) || (paragraph.steps && !has(CHOICE));
            if !question && request && step && !has(WAITS) && !has(YOURS) {
                continue;
            }
            let offer = has(&OFFER);
            let marked = sentence.trim_start().starts_with("Вопрос:") || sentence.trim_start().starts_with("Question:");
            let yes = unquoted(sentence, true).to_lowercase();
            let waits = has(WAITS) || has(YOURS) || YOUR_YES.iter().any(|p| yes.contains(p));
            let asks_request = request && (question || has(CHOICE));
            let asks_what = question && (has(&ASKING_WHAT) || asks_to_act(sentence));
            let to_you = question && has(&TO_YOU);
            // The answer stops with it, but for what to do with its answer: the question is where the answer stops.
            let then = &sentences[at + 1..];
            let awaited = question && i == 0 && !then.is_empty() && then.iter().all(|s| if_answer(&unquoted(s, false)));
            if marked || (!offer && (waits || asks_request || asks_what || to_you || awaited)) {
                return Reading::Asks(around(&paragraph.text, &sentences, at));
            }
            // A question in the last paragraph, a bare request or an offer there: the model decides.
            let last = at + 1 == sentences.len();
            if i == 0 && doubt.is_none() && ((question && last) || offer || request) {
                doubt = Some((around(&paragraph.text, &sentences, at), question));
            }
        }
    }
    doubt.map_or(Reading::No, |(text, question)| Reading::Maybe(text, question))
}

/// A paragraph of prose at the answer's end.
struct Paragraph {
    /// Its lines, joined.
    text: String,
    /// It is a list (an item among its lines): a request in it is a step of instructions.
    steps: bool,
}

/// The last paragraphs of `answer` that are prose: no code, no tables,
/// no headings' marks; up to [`TAIL_CHARS`] from its end.
fn tail(answer: &str) -> Vec<Paragraph> {
    let mut paragraphs = Vec::new();
    let mut now = String::new();
    let mut steps = false;
    let mut code = false;
    for line in answer.lines() {
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            code = !code;
            continue;
        }
        if code || t.starts_with('|') {
            continue;
        }
        if t.is_empty() {
            if !now.trim().is_empty() {
                paragraphs.push(Paragraph { text: std::mem::take(&mut now), steps: std::mem::take(&mut steps) });
            }
            continue;
        }
        steps |= is_item(t);
        let t = t.trim_start_matches(['#', '>', ' ']).replace("**", "").replace("__", "");
        if !now.is_empty() {
            now.push(' ');
        }
        now.push_str(&t);
    }
    if !now.trim().is_empty() {
        paragraphs.push(Paragraph { text: now, steps });
    }
    let mut kept = Vec::new();
    let mut chars = 0;
    for p in paragraphs.into_iter().rev().take(TAIL_PARAGRAPHS) {
        chars += p.text.chars().count();
        kept.push(p);
        if chars >= TAIL_CHARS {
            break;
        }
    }
    kept.reverse();
    kept
}

/// Which characters of `text` are quoted — quoted words or quotation
/// marks, anything but the text's own words — one flag per character.
///
/// Quotes nest («ответ: «да»», „…“ in «…»): a closing mark closes the
/// innermost quote it belongs to, a closing mark with no quote open is a
/// stray one and hides nothing after it, and `…` is code: nothing opens
/// inside it, only a backtick closes it. A mark that opens and is never
/// closed (an inch mark `5"`, a careless “Итог“, a lone backtick) was no
/// quote: the text is read again with it as a plain character, so it
/// never hides the rest of the paragraph. Before #1507 a quote ended at
/// its first «»» — the inner quote's — and the rest of the outer one was
/// read as the answer's own words; sentences were also cut inside quotes.
fn quoted(text: &str) -> Vec<bool> {
    let chars: Vec<char> = text.chars().collect();
    let mut plain = std::collections::HashSet::new();
    // Each pass either closes every quote it opened or makes one more mark plain: at most a pass a mark.
    loop {
        let (mask, unclosed) = scan(&chars, &plain);
        if unclosed.is_empty() {
            return mask;
        }
        // An open backtick swallows every mark after it, so the quotes around it look unclosed
        // too: it alone goes plain first (only one can be open, the innermost).
        match unclosed.iter().find(|at| chars[**at] == '`') {
            Some(at) => plain.insert(*at),
            None => {
                plain.extend(unclosed);
                true
            }
        };
    }
}

/// One reading of `chars` with the marks at `plain` taken as plain
/// characters: the quoted flags, and where the quotes left open began.
fn scan(chars: &[char], plain: &std::collections::HashSet<usize>) -> (Vec<bool>, Vec<usize>) {
    // The closing mark each open quote waits for and where it opened, the innermost last.
    let mut open: Vec<(char, usize)> = Vec::new();
    let mut mask = vec![false; chars.len()];
    for (i, &c) in chars.iter().enumerate() {
        let top = open.last().map(|(m, _)| *m);
        if top == Some('`') {
            if c == '`' {
                open.pop();
            }
            mask[i] = true;
            continue;
        }
        let closes = match c {
            // „…“ closes with “, which else opens “…”: after a word it closes, before one it opens.
            '“' => top == Some('“') && !(i == 0 || chars[i - 1].is_whitespace()),
            '»' | '”' | '"' => open.iter().any(|(m, _)| *m == c),
            _ => false,
        };
        if closes {
            let at = open.iter().rposition(|(m, _)| *m == c).unwrap_or_default();
            open.truncate(at);
            mask[i] = true;
            continue;
        }
        let opens = match c {
            '«' => Some('»'),
            '“' => Some('”'),
            '„' => Some('“'),
            '"' | '`' => Some(c),
            _ => None,
        };
        match opens.filter(|_| !plain.contains(&i)) {
            Some(closer) => {
                open.push((closer, i));
                mask[i] = true;
            }
            // A closing mark with nothing open is a stray mark, not a word.
            None => mask[i] = !open.is_empty() || (matches!(c, '»' | '”') && opens.is_none()),
        }
    }
    (mask, open.into_iter().map(|(_, at)| at).collect())
}

/// `paragraph` in sentences, each with its end mark. A sentence ends only
/// outside quotes: «Задача ответила: «Готово. Влить?»» is one sentence.
fn sentences(paragraph: &str) -> Vec<&str> {
    let mask = quoted(paragraph);
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = paragraph.char_indices().enumerate().peekable();
    while let Some((n, (i, c))) = chars.next() {
        let next_space = chars.peek().is_none_or(|(_, (_, next))| next.is_whitespace());
        if !mask[n] && matches!(c, '.' | '?' | '!' | '…') && next_space {
            let end = i + c.len_utf8();
            if !paragraph[start..end].trim().is_empty() {
                out.push(paragraph[start..end].trim());
            }
            start = end;
        }
    }
    if !paragraph[start..].trim().is_empty() {
        out.push(paragraph[start..].trim());
    }
    out
}

/// `sentence` without what it quotes: «…» (nested too), „…“, “…”, "…"
/// and `…`. With `keep_yes`, a quote of a bare «да»/«yes» stays: «после
/// вашего «да»» names the go-ahead it waits for ([`YOUR_YES`]).
fn unquoted(sentence: &str, keep_yes: bool) -> String {
    let mask = quoted(sentence);
    let chars: Vec<char> = sentence.chars().collect();
    let mut out = String::with_capacity(sentence.len());
    let mut i = 0;
    while i < chars.len() {
        if !mask[i] {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let end = (i..chars.len()).find(|k| !mask[*k]).unwrap_or(chars.len());
        let span: String = chars[i..end].iter().collect();
        let words = span.trim_matches(|c: char| "«»“”„\"`".contains(c)).trim().to_lowercase();
        if keep_yes && matches!(words.as_str(), "да" | "yes") {
            out.push_str(&format!("«{words}»"));
        }
        i = end;
    }
    out
}

/// The question to show: its whole paragraph when short, else from the
/// sentence before the asking one, cut to [`QUESTION_CHARS`].
fn around(paragraph: &str, sentences: &[&str], at: usize) -> String {
    let text = if paragraph.chars().count() <= QUESTION_CHARS { paragraph.to_string() } else { sentences[at.saturating_sub(1)..].join(" ") };
    let text = match text.chars().count() > QUESTION_CHARS && at > 0 {
        true => sentences[at..].join(" "),
        false => text,
    };
    nova_agent::cut(text.trim(), QUESTION_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(answer: &str) -> String {
        match read(answer) {
            Reading::Asks(q) => q,
            other => panic!("not read as asking: {other:?} in {answer:?}"),
        }
    }

    #[test]
    fn the_tasks_that_waited_unseen_ask() {
        // 219, 230 and 216, as they ended their turns (#1280).
        let report = "Починил #1201 и #1205, PR 1266 в поезде.\n\n| Баг | Итог |\n|---|---|\n| #1201 | починен |\n\n";
        assert_eq!(asks(&format!("{report}По #1209 жду вашего решения: чинить ли тест nova-remote-link здесь.")), "По #1209 жду вашего решения: чинить ли тест nova-remote-link здесь.");
        assert!(asks("Всё готово к установке.\n\nНужно ваше решение: перезапуск NovaOS сейчас прервёт две сессии.").starts_with("Нужно ваше решение"));
        assert!(asks("Поведение такое по замыслу.\n\nСкажите, нужно ли менять это поведение").contains("Скажите"));
        assert!(asks("Tests are green.\n\nShould I merge it now or wait for the train?").starts_with("Should I"));
        assert!(asks("Done with the first half.\n\nLet me know which of the two layouts you prefer.").contains("Let me know"));
        assert!(asks("Готово.\n\nВопрос: Чинить здесь? (варианты: здесь / отдельным PR)").starts_with("Вопрос:"));
        assert!(asks("Сделал оба варианта. Какой вариант оставить?").contains("Какой вариант"));
        assert!(asks("Проверил. Вы хотите, чтобы я влил его сам?").contains("влил"));
    }

    #[test]
    fn a_report_that_asks_nothing_is_done() {
        assert_eq!(read("Готово: PR 1266 влит, установлен и проверен вживую."), Reading::No);
        assert_eq!(read("Тесты зелёные. Отчёт: /tmp/report.html"), Reading::No);
        assert_eq!(read(""), Reading::No);
        assert_eq!(read("Done. All 140 tests pass."), Reading::No);
    }

    #[test]
    fn quoted_words_code_and_tables_ask_nothing() {
        let quoted = "Починил #1280: задача, которая пишет «По #N жду вашего решения», теперь ждёт ответа.";
        assert_eq!(read(quoted), Reading::No, "it quotes the phrase, it does not ask");
        assert_eq!(read("Готово.\n\n```\necho 'скажите, жду вашего решения?'\n```"), Reading::No);
        assert_eq!(read("Готово.\n\n| фраза | итог |\n|---|---|\n| жду вашего решения | ждёт |"), Reading::No);
        assert_eq!(read("Добавил разбор `let me know` и `should I`."), Reading::No);
    }

    #[test]
    fn a_bare_question_or_an_offer_is_a_doubt_for_the_model() {
        assert!(matches!(read("Сборка прошла. Почему она шла так долго? Из-за sccache."), Reading::No), "a question it answers itself, mid-paragraph");
        assert!(matches!(read("Сборка прошла.\n\nПочему же она шла так долго?"), Reading::Maybe(..)));
        assert!(matches!(read("Готово. Если хотите, могу также добавить тесты."), Reading::Maybe(..)));
        assert!(matches!(read("Done. If you want, I can also add a benchmark."), Reading::Maybe(..)));
    }

    #[test]
    fn the_chats_that_slept_on_a_question_ask() {
        // 377, 374 and 355, as they ended their turns on 2026-11-14.
        let merge = "**Что не сделано.** Новое имя видно только в списке «Агенты».\n\nЧтобы дошло до сеанса, нужен PR с меткой `train`. Влить его?";
        assert!(asks(merge).ends_with("Влить его?"));
        let open = "После сведения упал тест шторма, я поправил тест.\n\nДальше нужен PR с меткой `train`. Открыть PR? В описании будет «Как проверено». \
                    Правки живут только в `nova-agentd`, так что после установки службу нужно перезапустить, и это я сделаю только после вашего «да».";
        assert!(asks(open).contains("после вашего «да»"));
        let left = "Что остаётся:\n- **Отправка не проверена вживую.** Первая реальная отправка покажет.\n- **PR #1 в demo-knowledge** открыт. \
                    Вливать его или нет, решаете вы.\n- В кабинете осталась запись. Она не мешает.";
        assert!(asks(left).contains("решаете вы"));
        assert!(asks("Готово.\n\nПерезапустить службу сейчас?").starts_with("Перезапустить"));
    }

    #[test]
    fn advice_for_some_day_and_work_put_off_ask_nothing() {
        assert_eq!(read("Починил, PR 1500 влит.\n\nСообщите, если разрыв повторится."), Reading::No);
        assert_eq!(read("Починил.\n\nЕсли снова появится — дайте знать, посмотрю журнал."), Reading::No);
        assert_eq!(read("Fixed and merged.\n\nLet me know if it happens again."), Reading::No);
        assert_eq!(read("Влито и установлено.\n\nЖивую проверку сделаю после следующего перезапуска службы."), Reading::No);
        assert_eq!(read("Готово.\n\nОтправка не проверена вживую: первая реальная отправка покажет, как она работает."), Reading::No);
        assert!(matches!(read("Готово.\n\nПочему так вышло?"), Reading::Maybe(..)), "no verb to act on: a doubt, as before");
    }

    #[test]
    fn a_question_is_one_whatever_its_words_and_a_report_is_none() {
        // The review of #1484: advice's words in a question, nouns that end as verbs do, «после вашего» in a report.
        assert!(asks("Тесты зелёные.\n\nСкажите, когда снова можно перезапустить?").contains("перезапустить"));
        assert!(asks("Тест красный.\n\nShould I run it again if it fails?").starts_with("Should I"));
        assert!(matches!(read("Тест красный.\n\nЕсли тест красный, повторить запуск?"), Reading::Maybe(..)), "a doubt at least, never nothing");
        for doubt in ["Память течёт?", "Опять упало?", "Часть тестов красная — почему?", "Сеть доступна?", "Почти готово, верно?", "Есть ещё ошибки?"] {
            assert!(matches!(read(&format!("Проверил.\n\n{doubt}")), Reading::Maybe(..)), "{doubt}: no step to take, the model decides");
        }
        assert_eq!(read("После вашего замечания переписал модуль, тесты зелёные."), Reading::No);
        assert_eq!(read("Готово: после вашей правки всё собирается."), Reading::No);
        assert!(asks("Готово.\n\nУстановлю после вашего подтверждения.").contains("подтверждения"));
        assert!(asks("Готово.\n\nЗаняться этим сейчас?").starts_with("Заняться"));
    }

    #[test]
    fn a_quote_inside_a_quote_is_quoted_to_its_end() {
        // #1507: a report quoting the dispatcher, who quoted the chat's question, read as asking.
        let report = "Диспетчер ответил без инструментов: «Чат — это чат пользователя, не моя задача. Он ждёт вашего ответа на вопрос \
                      «Влить её?», то есть влить ли правку. Решать вам.» За человека он не решал.";
        assert_eq!(read(&format!("Проверил вживую.\n\n{report}")), Reading::No);
        assert_eq!(read("Итог: «он спросил „нужно ваше решение“ и ждал». Всё готово."), Reading::No);
        assert_eq!(read("Лог: \"ответ: `скажите, как поступить?`\" — это из теста."), Reading::No);
        assert_eq!(sentences("Он сказал: «Готово. Влить?» Потом ушёл."), ["Он сказал: «Готово. Влить?» Потом ушёл."]);
        assert_eq!(unquoted("а «б «в» г» д", false), "а  д");
        // A stray closing mark hides nothing after it, and a real question after a quote still asks.
        assert_eq!(unquoted("это» скажите", false), "это скажите");
        assert!(asks("Задача ответила: «Готово, PR 1500 в поезде».\n\nСкажите, вливать сейчас?").contains("Скажите"));
    }

    #[test]
    fn a_mark_that_never_closes_hides_nothing_and_code_quotes_nothing() {
        // The review of #1507: an unclosed opener hid the rest of the paragraph.
        assert!(asks("Готово.\n\nПоставил 5\" монитор. Жду вашего решения.").contains("Жду вашего решения"));
        assert!(asks("Готово.\n\nЗаголовок “Итог“ поправил. Решать вам.").contains("Решать вам"));
        assert!(asks("Поправил `echo \"a` в скрипте. Влить его?\n\nОтчёт: /tmp/r.html").contains("Влить его?"));
        assert!(asks("Готово.\n\nПоправил разбор `„` и `\"` в read.rs. Нужно ваше решение: вливать сейчас.").contains("Нужно ваше решение"));
        assert!(asks("Готово.\n\nНазвал его \"a «b\" c. Влить его?").contains("Влить его?"));
        assert!(asks("Готово.\n\nОн писал „a “b” c“ тут. Влить его?").contains("Влить его?"));
        assert_eq!(read("Готово.\n\nОн писал „a “нужно ваше решение” c“. Всё."), Reading::No, "an English quote in a German one");
        // A lone backtick inside a closed quote leaves the quote a quote.
        assert_eq!(read("Готово.\n\nЗадача написала: «жду вашего решения по `foo». Всё влито."), Reading::No);
        assert_eq!(read("Готово.\n\nОн писал: «Скажите, вливать? Шаг `a». Всё."), Reading::No);
        // A quote with «да» in it is a quote; the go-ahead named in the answer's own words asks.
        assert_eq!(read("Готово.\n\nДиспетчер ответил: «Сделаю только после вашего «да».» Всё."), Reading::No);
        assert!(asks("Готово.\n\nПерезапущу службу только после вашего «да».").contains("«да»"));
        assert_eq!(quoted("а `«` б"), [false, false, true, true, true, false, false]);
    }

    #[test]
    fn a_step_of_instructions_asks_nothing() {
        // #1612: chat 441 ended its turn with a manual check, steps in the imperative.
        let check = include_str!("answers/1612.md");
        assert_eq!(read(check), Reading::No, "«пока агент рассуждает, скажите что-то новое» is a step for later");
        let steps = [
            "Готово.\n\nВыберите в меню «Звук» пункт «Программы», затем нажмите «Вернуть 100%».",
            "Как проверить:\n\n1. Включите «Разговор».\n2. Скажите «стоп» — ответ должен прерваться.",
            "Готово.\n\nСкажите «стоп» — ответ должен прерваться.",
            "Чтобы проверить:\n- Подтвердите вход в Telegram кодом.\n- Сообщение уходит в «Избранное».",
        ];
        for answer in steps {
            assert_eq!(read(answer), Reading::No, "{answer}");
        }
        // A bare request that is no step: the model decides, it is not sure.
        assert!(matches!(read("Готово.\n\nПодтвердите, и я волью PR."), Reading::Maybe(..)));
        // The questions stay questions.
        assert!(asks("Тесты зелёные.\n\nСкажите, вливать?").starts_with("Скажите"));
        assert!(asks("Тесты зелёные.\n\nВлить его?").starts_with("Влить"));
        assert!(asks("Тесты зелёные.\n\nЖду вашего решения.").starts_with("Жду"));
        assert!(asks("Тесты зелёные.\n\nВыберите, какой из двух вариантов оставить.").starts_with("Выберите"));
        assert!(asks("Как проверить:\n\n1. Скажите, удобно ли вам так?").contains("удобно ли"), "a question is one in a list too");
        assert!(asks("Осталось за вами:\n- Выберите, какой из двух голосов оставить.").contains("Выберите"), "a choice in a list too");
    }

    #[test]
    fn a_last_question_with_a_word_on_its_answer_asks() {
        // s646: a dispatcher on autopilot asked the person's consent to send in their name; read as nothing.
        let turn = include_str!("answers/s646-consent.md");
        let q = asks(turn);
        assert!(q.starts_with("Подтверждаешь отправку Марине") && q.ends_with("дай код согласия."), "{q}");
        let polite = "Черновик выше.\n\nПодтверждаете отправку Марине этого текста и трёх снимков? Если да, дайте код согласия.";
        assert!(asks(polite).ends_with("дайте код согласия."));
        assert!(asks("Готово.\n\nПубликуем сборку? Если да — дай код. Если нет, отложу до пятницы.").contains("Если нет"));
        assert!(asks("Draft above.\n\nSend it to Marina now? If yes, give the consent code.").contains("If yes"));
        assert!(asks("Draft above.\n\nMerge it now? If not — I wait for the train.").contains("If not"));
        // The bare question was a doubt before and stays one: the dispatcher's path takes it as a question.
        assert_eq!(read("Черновик выше.\n\nПодтверждаешь отправку Марине этого текста и трёх снимков?"),
                   Reading::Maybe("Подтверждаешь отправку Марине этого текста и трёх снимков?".into(), true));
    }

    #[test]
    fn a_condition_a_quote_or_a_report_after_a_question_asks_nothing_new() {
        // A condition that goes on is no word on the answer: the question answered itself.
        assert_eq!(read("Сборка прошла.\n\nПочему так долго? Если нет кеша, он собирает всё с нуля."), Reading::No);
        assert_eq!(read("Build passed.\n\nWhy so slow? If not cached, it builds everything from scratch."), Reading::No);
        assert_eq!(read("Готово.\n\nЕсли даже тест упадёт, отчёт останется."), Reading::No);
        assert_eq!(read("Готово.\n\nЕсли да, дай код согласия."), Reading::No, "no question before it");
        // Quoted or retold, the dispatcher's words ask nothing.
        let quoted = "Готово.\n\nДиспетчер спросил: «Подтверждаешь отправку Марине? Если да, дай код согласия.» Человек дал код, письмо ушло.";
        assert_eq!(read(quoted), Reading::No);
        assert_eq!(read("Готово.\n\nВ журнале: `Подтверждаешь отправку? Если да, дай код.` Это из теста."), Reading::No);
        let retold = "Подтверждаешь отправку Марине? Если да, дай код.\n\nТы дал код OK-1.\n\nОтправил, письмо ушло.";
        assert_eq!(read(retold), Reading::No, "asked and answered before the end");
        // «Ты»-words in a report ask nothing.
        assert_eq!(read("Готово.\n\nУчёл твой выбор: оставил второй вариант, PR 12 в поезде."), Reading::No);
        assert_eq!(read("Готово.\n\nЭто твоё решение, я его выполнил: служба перезапущена."), Reading::No);
        assert_eq!(read("Ты спрашивал, почему CI падает? Причина — sccache.\n\nПочинил в PR 12."), Reading::No);
    }

    #[test]
    fn only_the_end_is_read() {
        let early = format!("Скажите, где лежит конфиг? Нашёл сам.\n\n{}\n\nГотово.", "Шаг сделан.\n\n".repeat(5));
        assert_eq!(read(&early), Reading::No, "a question answered long before the end");
    }

    #[test]
    fn a_long_paragraph_gives_the_asking_sentence_and_the_one_before() {
        let long = format!("{} Тест nova-remote-link падает на раннере. По #1209 жду вашего решения.", "Длинный отчёт о работе. ".repeat(20));
        let q = asks(&long);
        assert_eq!(q, "Тест nova-remote-link падает на раннере. По #1209 жду вашего решения.");
        let huge = format!("{}. Жду вашего решения.", "слово ".repeat(200));
        assert_eq!(asks(&huge), "Жду вашего решения.");
        assert!(asks(&format!("Жду вашего решения: {}", "слово ".repeat(200))).chars().count() <= QUESTION_CHARS + 1);
    }
}
