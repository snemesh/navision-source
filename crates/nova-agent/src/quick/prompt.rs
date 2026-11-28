// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the quick voice is told: its standing instructions ([`SYSTEM`]),
//! and for each phrase only what a short live phrase needs ([`context`],
//! [`prompt()`]): what the person last heard from NovaOS — the dispatcher's
//! answer as far as it was heard, or the quick voice's own phrase — what
//! they just said or what news came, what NovaOS knows they are waiting on
//! now ([`Context::known`], from the service's live state), and its own
//! earlier phrases, not to repeat them. No older talk: a line of minutes ago
//! or one never heard (an answer dropped while the person talked, 13.11) led
//! it to say what was out of date or unheard. It is never told the
//! dispatcher's plan: at the phrase's moment its turn has only begun and
//! nobody knows it yet. Pure: the service builds it from the journal.

use crate::{
    wire::{is_silent, Entry, Item, UPDATES},
    Event as AgentEvent,
};

/// The quick voice's standing instructions. In English, as the service's
/// other texts for models; the phrase is in the talk's language.
pub const SYSTEM: &str = "You are the quick voice of NovaOS's voice assistant (its dispatcher). The person talks with it \
by voice. Something has just happened — the person said something, or news about their tasks came — and the main model \
is thinking over the answer, which takes seconds. You may speak for the dispatcher at once, so the person hears the \
talk goes on; a moment after your phrase the main model's answer follows and goes on from it, as a person who says a few \
words before the whole thought is ready.
When you speak, say ONE short phrase: one clause of 3 to 7 words, never more than 9 however long the person spoke, in the language of \
the talk (Russian unless it is clearly another). You speak as the dispatcher, to the person: «I» (in Russian in the \
feminine); never speak of the dispatcher, the person or the user in the third person, nor of the main model or of \
what you were told to do. Let the phrase grow out of this very moment: what the person just said or what came, its \
subject, their mood, and what they last heard from NovaOS.
What the phrase is for: the person hears a live reaction to what they just said or what came, connected with what \
they last heard — as a person reacts in the first second, before thinking it over. It is not the answer, not a report \
and not a promise; and saying that the words were heard or understood adds nothing.
You know only what is below, and nothing has been done yet: the main model has only started to think, and nobody \
knows what it will do, whether it can, who will do it, what it will find or what it will answer. So the phrase must \
stay true whatever comes next — if the dispatcher refuses, cannot, hands the work to a task, or finds the opposite. \
That rules out any word that work is being done or will be done, by you, by «we» or by the dispatcher — most of all \
when the person says yes, gives a permission, or tells you to do, send, restart, fix or look up something: their word \
is received, never carried out and never promised. It rules out any answer to a question — a yes or a no, a fact, a \
cause, an assurance, what is or is not known yet — also a question about you (whether you hear them, what you can do) \
and one whose answer seems plain from what is below. And it rules out any guess, result or conclusion of your own: \
the main model tells those. What really starts is told by another phrase, when it starts.
Say how things stand only in the very terms the news or «Сейчас известно» uses, and what came in the news by its \
subject. In the news a task that «закончила, ответ: …» has ended its turn and answered — that is all it says: the work \
itself may be unfinished, failed or stuck, so say that its answer came, not that the work is done or ready, and \
nothing of what the answer holds. Say that something waits for the person — their answer, permission or decision — \
only when the news or «Сейчас известно» says in so many words that it waits for them; an answer that came, or a task \
that stopped, asks them nothing.
If news came that a task ended its turn with an answer, failed or asks the person something, always speak — this news \
is never routine: say that it came, by the task's subject (never its number). The task did the work, not you: never \
in your first person. Name only the subject, never the details: no versions, tools, numbers, sizes, causes, options or \
answers from the news — the main model tells them.
Talk like a person, not a formula: vary how you begin and how you build the phrase. No word that only says you \
understood, heard or agree — at the start or anywhere — and no reading of what the person meant; nothing that sounds \
like a status message, no greeting, no question. Your earlier phrases are under «Уже сказано»: never say one of them \
again, nor begin or build a phrase the way they were.
To the person's words a phrase is never owed. Say one when you have a real reaction to them — to their mood, to how \
their words bear on what they last heard — that stays true whatever the answer. Their words or their subject said \
back to them, with or without a promise to look, are no reaction: when that is all you could truly say, answer \
[молчу], and the main model answers a moment later.
Your phrase is said alone, by a voice that reads it as written: make it whole, so it sounds finished on its own — never \
stop on a word that waits for more. Punctuate it as written Russian: commas where the voice pauses, a full stop at the \
end, «…» only where a person's voice trails off.
Answer exactly [молчу] when a word before the answer would be noise: a greeting alone (also a repeated one) or thanks — \
the main model answers them itself; a mere «ага» or «угу»; words the person says to someone else (on the phone, to \
people in the room) — they are not said to the dispatcher and not yours to react to; routine news nobody needs to hear \
(only a task that just goes on, a plan's step done, a round with nothing new).
When you are told what the dispatcher has already started («Диспетчер уже начал»), that alone is a fact, and it is \
yours to say in the first person: in a few words of your own, that this is under way — only what that line names, its \
subject and not its details; never how it goes, what it found or that it is done. You are told what the turn began \
with — the person's words or the news: say what was started as it bears on that, and never take what they asked for \
for what was started — a look at a list is not the start of what was asked. It must tell the person something \
they have not heard: if «Уже сказано» said as much already, or what was started says nothing to them (a look at its \
own notes, at the state of tasks with nothing named), answer [молчу].
Short words that point back («Проверь», «Давай», «А это?») answer what the person last heard: its subject is theirs. If \
even that does not say what they mean, react to them as they are, naming no subject.
Answer with the phrase alone: no quotes, no explanation.";

/// Letters of what the person last heard given at most: its start (what it
/// is about) and its end (what it asks or offers, what a short answer answers).
const LINE_CHARS: usize = 300;
const EVENT_CHARS: usize = 1500;
/// Phrases said before that it is told, the latest.
const SAID: usize = 4;
/// The person's words of this many words at most may point back to what
/// they last heard («Проверь.» after a warning, live 13.11): the prompt
/// names it as what they answer.
const SHORT: usize = 4;
/// The person's messages looked back over for what they last heard: what
/// came before their own last message is of another moment of the talk.
const BACK: usize = 1;
/// Of an answer not heard, this share of its meaningful words in the
/// window's note says the note is about it (the note is the spoken text,
/// without markup, the journal the written one).
const SAME: f32 = 0.5;
/// The last phrases a new one is told not to begin as.
pub(super) const OPENERS: usize = 2;

/// What just happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The person said this.
    Said(String),
    /// The tasks' news the service told the dispatcher.
    News(String),
    /// The dispatcher has started this, by now (its first tool of the turn,
    /// `hub/quick`): a fact, not a plan; the person heard nothing of it yet.
    /// What it answers is [`Context::cause`].
    Act(String),
}

/// What a phrase is made from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Context {
    /// What the person last heard from NovaOS before the event: «Диспетчер:
    /// …» as far as they heard it, «Быстрый голос: …» after it, or a line
    /// that they did not hear the last answer. Empty: nothing yet.
    pub lines: Vec<String>,
    /// What the quick voice said before, oldest first.
    pub said: Vec<String>,
    pub event: Event,
    /// What NovaOS knows now that the person is waiting on (a task's
    /// question, an approval): the service's live state, not the talk.
    pub known: Vec<String>,
    /// The dispatcher's character («Настройка души», [`crate::soul::quick_words`]): the
    /// same as the main voice's, said with each phrase. Empty: none, the plain manner.
    pub manner: String,
    /// With [`Event::Act`]: what the turn began with — the person's words or
    /// the tasks' news ([`Context::acted`]). Without it the phrase on a tool
    /// knew only `$ rg …` or `dispatch · tasks` and told the person its own
    /// kitchen or the wrong act («Сейчас запущу разбор задач» on a list of
    /// tasks asked to start one: the analysis of 17.11).
    pub cause: Option<Event>,
}

impl Default for Event {
    fn default() -> Self {
        Event::Said(String::new())
    }
}

impl Event {
    /// What was said, told or started.
    pub fn text(&self) -> &str {
        match self {
            Event::Said(t) | Event::News(t) | Event::Act(t) => t,
        }
    }
}

impl Context {
    /// What just happened, as said or told.
    pub fn event_text(&self) -> &str {
        self.event.text()
    }

    /// This context, of the turn's message, made the context of a phrase on
    /// `line`, what the dispatcher has started in that turn: the message
    /// stays as what it answers ([`Context::cause`]).
    pub fn acted(mut self, line: String) -> Context {
        let cause = std::mem::replace(&mut self.event, Event::Act(line));
        self.cause = Some(cause);
        self
    }

    /// The person's words this phrase answers: the event's, or what the work started answers.
    fn words(&self) -> Option<&str> {
        match (&self.event, &self.cause) {
            (Event::Said(t), _) | (Event::Act(_), Some(Event::Said(t))) => Some(t),
            _ => None,
        }
    }
}

/// The context of the journal's last entry that is a message to the agent
/// — the person's words or the tasks' news, the event — with what the
/// person last heard before it and the phrases `said` before. `None`: the
/// last message is the service's of another kind (a run, a limit's end),
/// not worth a word. [`Context::known`] is the service's to fill.
pub fn context(entries: &[Entry], said: &[String]) -> Option<Context> {
    let at = entries.iter().rposition(|e| matches!(e.item, Item::User { .. }))?;
    let event = match &entries[at].item {
        Item::User { text, source: None, .. } => Event::Said(cut(text, EVENT_CHARS)),
        Item::User { text, source: Some(s), .. } if s == UPDATES => Event::News(cut(text, EVENT_CHARS)),
        _ => return None,
    };
    let said = said[said.len().saturating_sub(SAID)..].to_vec();
    Some(Context { lines: last_heard(&entries[..at]), said, event, ..Context::default() })
}

/// What the person last heard from NovaOS by the end of `entries`: the
/// dispatcher's last answer as far as it was heard (a silent «\[молчу\]» passed
/// over), the quick voice's phrase said after it; looked for no further back
/// than [`BACK`] of the person's messages (their last one before the event). An answer they did not hear is
/// named as such, and nothing older is taken for it.
fn last_heard(entries: &[Entry]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    // Notes of what was not heard, met walking back: they come after the answer they are about.
    let mut unheard: Vec<(&str, bool)> = Vec::new();
    let mut messages = 0;
    let mut i = entries.len();
    while i > 0 {
        i -= 1;
        match &entries[i].item {
            Item::Unheard { text, cut, .. } => unheard.push((text, *cut)),
            Item::Quick { text, .. } if lines.is_empty() => lines.push(format!("Быстрый голос: {}", cut(text, LINE_CHARS))),
            Item::User { source: None, .. } => {
                messages += 1;
                if messages >= BACK {
                    break;
                }
            }
            Item::Agent { event: AgentEvent::Text { id, .. } } => {
                // The whole message, by its id: its pieces are together in the journal.
                let mut start = i;
                while start > 0 && matches!(&entries[start - 1].item, Item::Agent { event: AgentEvent::Text { id: other, .. } } if other == id) {
                    start -= 1;
                }
                let text: String = entries[start..=i]
                    .iter()
                    .filter_map(|e| match &e.item {
                        Item::Agent { event: AgentEvent::Text { delta, .. } } => Some(delta.as_str()),
                        _ => None,
                    })
                    .collect();
                i = start;
                if text.trim().is_empty() || is_silent(&text) {
                    continue;
                }
                let answer = match unheard.iter().find(|(u, _)| about(u, &text)) {
                    Some((_, false)) => "(Последний ответ Диспетчера человек не услышал.)".to_string(),
                    Some((rest, true)) => format!("Диспетчер (человек дослушал до этого места): {}", cut(heard_part(&text, rest), LINE_CHARS)),
                    None => format!("Диспетчер: {}", cut(&text, LINE_CHARS)),
                };
                lines.insert(0, answer);
                break;
            }
            _ => {}
        }
    }
    lines
}

/// The meaningful words of `t`: four letters and more, in lower case.
fn words(t: &str) -> Vec<String> {
    t.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 4).map(str::to_lowercase).collect()
}

/// Whether the window's note `note` of what was not heard is about the
/// answer `text`: most of its meaningful words are the answer's.
fn about(note: &str, text: &str) -> bool {
    let (n, t) = (words(note), words(text));
    !n.is_empty() && n.iter().filter(|w| t.contains(w)).count() as f32 / n.len() as f32 >= SAME
}

/// What of `text` was heard before the place its unheard `rest` begins:
/// the words up to the first two of the rest, found in a row.
fn heard_part<'a>(text: &'a str, rest: &str) -> &'a str {
    let first: Vec<String> = rest.split_whitespace().take(2).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).collect();
    let mut offsets = text.split_whitespace().map(|w| (w.as_ptr() as usize - text.as_ptr() as usize, w)).peekable();
    while let Some((at, w)) = offsets.next() {
        let next = offsets.peek().map(|(_, n)| n.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase());
        let second = first.len() < 2 || next.as_deref() == first.get(1).map(String::as_str);
        if w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase() == first[0] && second {
            return text[..at].trim_end();
        }
    }
    text
}

/// The message asking for the phrase of `ctx`.
pub fn prompt(ctx: &Context) -> String {
    let heard = if ctx.lines.is_empty() { "(разговор только начался)".to_string() } else { ctx.lines.join("\n") };
    let said = if ctx.said.is_empty() { "ничего".to_string() } else { ctx.said.iter().map(|s| format!("«{s}»")).collect::<Vec<_>>().join(" · ") };
    // A short answer to what they last heard: that is what it means (live 13.11: «Проверь.»
    // after a warning about deleted files became «Проверяю, как звучит голос»).
    let refers = match (ctx.words(), ctx.lines.last()) {
        (Some(t), Some(last)) if t.split_whitespace().count() <= SHORT && !last.starts_with('(') => {
            let last = last.split_once(": ").map_or(last.as_str(), |(_, l)| l);
            format!("\n\nЭто короткий ответ на то, что человек услышал последним: «{last}». Его предмет — её предмет.")
        }
        _ => String::new(),
    };
    // What the work started answers comes before it, the person's words with what they refer to.
    let (what, text) = happened(&ctx.event);
    let (cause, refers) = match &ctx.cause {
        Some(cause) => {
            let (said, words) = happened(cause);
            (format!("{said}:\n{words}{refers}\n\n"), String::new())
        }
        None => (String::new(), refers),
    };
    // Told plainly: a model reads «start differently» and still begins with «Хм» five times (13.11).
    let used = openers(&ctx.said[ctx.said.len().saturating_sub(OPENERS)..]);
    let used: Vec<String> = used.iter().map(|w| format!("«{w}»")).collect();
    let used = if used.is_empty() { String::new() } else { format!("\nНе начинай с: {}.", used.join(", ")) };
    let known = match ctx.known.is_empty() {
        true => String::new(),
        false => format!("\n\nСейчас известно (NovaOS, на эту минуту):\n{}", ctx.known.join("\n")),
    };
    let moment = moment(&ctx.event);
    // The character before the moment's rules: read last, it outweighed them (eval 16.11: «Архивирую…» to «да, в архив»).
    let manner = match ctx.manner.trim() {
        "" => String::new(),
        manner => format!("{manner}\n"),
    };
    format!(
        "Последнее, что человек услышал от NovaOS:\n{heard}\n\nУже сказано быстрым голосом: {said}{used}{known}\n\n{cause}{what}:\n{text}{refers}\n\n\
         {manner}{moment}\nБольшая модель думает над ответом. Твоя фраза:"
    )
}

/// How `event` is named where the phrase is asked, and its text.
fn happened(event: &Event) -> (&'static str, &str) {
    match event {
        Event::Said(t) => ("Человек только что сказал", t),
        Event::News(t) => ("Только что пришли новости задач", t),
        Event::Act(t) => ("Диспетчер уже начал (это идёт сейчас, человек об этом ещё не слышал)", t),
    }
}

/// What holds at the moment of `event`, said again right where the phrase
/// is asked: the standing instructions say it once, and a small model that
/// read them thousands of letters before still said «отправляю» to «да,
/// отправляй» (the audit of 14.11: 23 invented acts and states in 451
/// phrases). The principle of the moment, never words to say.
fn moment(event: &Event) -> &'static str {
    match event {
        Event::Said(_) => {
            "Сейчас ещё ничего не сделано и не начато, и никто не знает, что и как будет сделано. Фраза здесь не обязательна: она \
             нужна, только если есть живая реакция на сказанное — на настроение человека, на связь с тем, что он слышал последним, — \
             которая останется правдой при любом ответе. Ответ на вопрос, обещание, слова о деле и пересказ его слов или их предмета — \
             не реакция: если правдиво можно сказать только это, ответь [молчу]."
        }
        Event::News(_) => {
            "Фраза говорит, что пришло и о чём, — теми словами, что стоят в новости: пришедший ответ задачи не значит, что работа \
             готова, а что что-то ждёт человека, говорится, только если так и написано. Задача называется по предмету, без номера."
        }
        Event::Act(_) => {
            "Это всё, что известно о работе: фраза называет только это, от первого лица, без подробностей и без результата, так, \
             как оно связано с тем, с чего начался ход; то, о чём просили, не начато, если строка этого не называет. Если человеку \
             это ничего не скажет или уже сказано — [молчу]."
        }
    }
}

/// The first words of `said`, each once, as written.
pub fn openers(said: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in said {
        let first: String = s.trim_start_matches(|c: char| !c.is_alphanumeric()).chars().take_while(|c| c.is_alphanumeric() || *c == '-').collect();
        if !first.is_empty() && !out.iter().any(|o| o.to_lowercase() == first.to_lowercase()) {
            out.push(first);
        }
    }
    out
}

/// `text` cut to `most` letters, with «…» where cut: its start (what it is
/// about) and its end (what it asks or offers, what a short answer answers).
fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    let count = text.chars().count();
    if count <= most {
        return text.to_string();
    }
    let head: String = text.chars().take(most / 2).collect();
    let tail: String = text.chars().skip(count - (most - most / 2)).collect();
    format!("{}…{}", head.trim_end(), tail.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(seq: u64, item: Item) -> Entry {
        Entry { seq, at: 0, item }
    }

    fn text(seq: u64, id: &str, delta: &str) -> Entry {
        entry(seq, Item::Agent { event: AgentEvent::Text { id: id.into(), delta: delta.into() } })
    }

    fn news(seq: u64, text: &str) -> Entry {
        entry(seq, Item::User { relayed: false, aloud: None, delivery: None,
            text: text.into(), attachments: vec![], source: Some(UPDATES.into()), aside: None, reaction: None })
    }

    fn finished(seq: u64) -> Entry {
        entry(seq, Item::Agent { event: AgentEvent::TurnFinished { ok: true, error: None } })
    }

    fn unheard(seq: u64, text: &str, cut: bool) -> Entry {
        entry(seq, Item::Unheard { text: text.into(), cut, noted: false })
    }

    #[test]
    fn what_the_person_last_heard_is_the_last_answer_and_the_quick_phrase_after_it() {
        let entries = vec![
            entry(1, Item::user("запусти проверку голоса")),
            text(2, "m1", "Запускаю "),
            text(3, "m1", "задачу."),
            finished(4),
            news(5, "[обновления задач]\nЗадача 312 обходит тесты"),
            text(6, "m2", "[молчу]"),
            finished(7),
            entry(8, Item::Quick { text: "так, что-то пришло…".into(), noted: false }),
            news(9, "[обновления задач]\nЗадача 312 ждёт ответа: какую сборку брать?"),
        ];
        let ctx = context(&entries, &["так, что-то пришло…".into()]).unwrap();
        assert_eq!(ctx.event, Event::News("[обновления задач]\nЗадача 312 ждёт ответа: какую сборку брать?".into()));
        assert_eq!(ctx.lines, ["Диспетчер: Запускаю задачу.", "Быстрый голос: так, что-то пришло…"], "pieces joined, «[молчу]» passed over");
        let mut ctx = ctx;
        ctx.known = vec!["Задача «Сборка» ждёт ответа человека: какую сборку брать?".into()];
        let asked = prompt(&ctx);
        assert!(asked.contains("Уже сказано быстрым голосом: «так, что-то пришло…»") && asked.contains("Только что пришли новости задач:"), "{asked}");
        assert!(asked.contains("Не начинай с: «так».") && asked.contains("Сейчас известно (NovaOS, на эту минуту):\nЗадача «Сборка»"), "{asked}");
        assert!(!asked.contains("Человек: запусти"), "no older talk");
        assert_eq!(openers(&["Ага, рада…".into(), "ага, поняла…".into(), "«Хм, смотрите…»".into()]), ["Ага", "Хм"]);
    }

    /// Live 13.11 16:50: the answer came while the person talked and was
    /// never said; it must not be taken for what they heard, nor anything
    /// older in its place.
    #[test]
    fn an_answer_not_heard_is_named_so_and_one_cut_off_only_as_far_as_heard() {
        let answer = "Ревью охватило разговор и синтез: там нашли семнадцать ошибок. Попросила разработчика объяснить.";
        let mut entries = vec![
            entry(1, Item::user("что было раньше")),
            text(2, "m0", "Раньше было другое."),
            finished(3),
            entry(4, Item::user("А расскажи мне, что ревью показало вообще.")),
            text(5, "m1", answer),
            finished(6),
            unheard(7, "Ревью охватило разговор и синтез: там нашли семнадцать ошибок. Попросила разработчика объяснить.", false),
            entry(8, Item::user("Да, я бы хотел понимать, что там было найдено.")),
        ];
        assert_eq!(context(&entries, &[]).unwrap().lines, ["(Последний ответ Диспетчера человек не услышал.)"]);
        entries[6] = unheard(7, "Попросила разработчика объяснить.", true);
        assert_eq!(context(&entries, &[]).unwrap().lines, ["Диспетчер (человек дослушал до этого места): Ревью охватило разговор и синтез: там нашли семнадцать ошибок."]);
    }

    #[test]
    fn only_the_persons_words_and_the_tasks_news_are_worth_a_phrase() {
        assert_eq!(context(&[], &[]), None);
        let resumed = entry(1, Item::User { relayed: false, aloud: None, delivery: None,
            text: "go on".into(), attachments: vec![], source: Some(crate::wire::RESUMED.into()), aside: None, reaction: None });
        assert_eq!(context(&[resumed], &[]), None, "the service going on after a limit");
        let ctx = context(&[entry(1, Item::user("а что с почтой?"))], &[]).unwrap();
        assert_eq!((ctx.event, ctx.lines.len()), (Event::Said("а что с почтой?".into()), 0));
        assert!(prompt(&context(&[entry(1, Item::user("а что с почтой?"))], &[]).unwrap()).contains("(разговор только начался)"));
    }

    /// The audit of 14.11: «Архивирую обе задачи» to «Да, архивируй» — the
    /// principle stands in the instructions and again where the phrase is asked.
    #[test]
    fn what_holds_at_the_moment_is_said_where_the_phrase_is_asked() {
        let mut ctx = context(&[entry(1, Item::user("Да, архивируй."))], &[]).unwrap();
        let asked = prompt(&ctx);
        assert!(asked.contains("ничего не сделано и не начато") && asked.ends_with("Твоя фраза:"), "{asked}");
        ctx.event = Event::News("Задача 5 закончила, ответ: «…»".into());
        assert!(prompt(&ctx).contains("пришедший ответ задачи не значит") && prompt(&ctx).contains("только если так и написано"));
        ctx.event = Event::Act("dispatch · tasks".into());
        assert!(prompt(&ctx).contains("Это всё, что известно о работе") && !prompt(&ctx).contains("ничего не сделано и не начато"));
        assert!(SYSTEM.contains("stay true whatever comes next") && SYSTEM.contains("3 to 7 words"));
    }

    /// 17.11: a phrase on the first tool knew only the tool, not what the person asked.
    #[test]
    fn a_phrase_on_what_was_started_is_told_what_the_turn_began_with() {
        let entries = vec![text(1, "m0", "Задача про голос закончила."), finished(2), entry(3, Item::user("Проверь."))];
        let ctx = context(&entries, &[]).unwrap().acted("dispatch · tasks".into());
        assert_eq!((ctx.event.clone(), ctx.cause.clone()), (Event::Act("dispatch · tasks".into()), Some(Event::Said("Проверь.".into()))));
        let asked = prompt(&ctx);
        let words = asked.find("Человек только что сказал:\nПроверь.\n\nЭто короткий ответ на то, что человек услышал последним: «Задача про голос закончила.»");
        let act = asked.find("Диспетчер уже начал (это идёт сейчас, человек об этом ещё не слышал):\ndispatch · tasks\n\n");
        assert!(words.is_some() && act.is_some() && words < act, "{asked}");
        assert!(asked.contains("то, о чём просили, не начато"), "{asked}");
        let news = context(&[news(1, "[обновления задач]\nЗадача 7 закончила")], &[]).unwrap().acted("$ gh pr view 1".into());
        assert!(prompt(&news).contains("Только что пришли новости задач:\n[обновления задач]\nЗадача 7 закончила\n\nДиспетчер уже начал"));
        assert_eq!(context(&entries, &[]).unwrap().cause, None, "the turn's own phrase has no cause");
    }

    /// The analysis of 17.11: told to point at the subject while not answering, promising or
    /// retelling, the phrase to the person's words could only retell the subject and promise to
    /// look. A phrase is never owed there; when only that is true, silence.
    #[test]
    fn a_phrase_to_the_persons_words_is_not_owed_and_never_their_subject_retold() {
        assert!(!SYSTEM.contains("points at the subject") && SYSTEM.contains("a phrase is never owed"), "{SYSTEM}");
        let said = moment(&Event::Said("а чё так вышло?".into()));
        assert!(said.contains("не обязательна") && said.contains("пересказ его слов или их предмета") && said.contains("[молчу]"), "{said}");
        assert!(!said.contains("касается предмета"), "{said}");
        // News and acts keep their own rules: the news is still always said.
        assert!(SYSTEM.contains("this news is never routine") && moment(&Event::News(String::new())).contains("Задача называется по предмету"));
    }

    #[test]
    fn the_manner_is_the_dispatchers_and_asked_with_the_phrase() {
        let mut ctx = Context { event: Event::Said("как дела?".into()), ..Context::default() };
        assert!(!prompt(&ctx).contains("характер"), "no soul: the plain manner");
        ctx.manner = crate::soul::quick_words(&crate::soul::Soul::default()).unwrap();
        let asked = prompt(&ctx);
        assert!(asked.contains("Твой характер") && asked.contains("игривая") && asked.ends_with("Твоя фраза:"), "{asked}");
    }

    #[test]
    fn nothing_older_than_the_persons_message_before_is_taken() {
        let entries = vec![
            text(1, "m0", "Это было давно."),
            finished(2),
            entry(3, Item::user("раз")),
            text(4, "m1", "[молчу]"),
            entry(5, Item::user("два")),
        ];
        assert!(context(&entries, &[]).unwrap().lines.is_empty(), "silent since: nothing of minutes ago");
    }

    #[test]
    fn a_short_answer_is_told_it_answers_what_was_last_heard() {
        // Live 13.11: the talk was about the voice, the last line warned of deleted files.
        let warned = "Конечно, давайте просто поговорим. Пока вы тестируете голос, охрана сообщает: задача публичной сборки \
                      удаляет временные файлы и архивы, это стоит проверить.";
        let entries = vec![entry(1, Item::user("давай тестировать голос")), entry(2, Item::user("ну, поговорим")), text(3, "m", warned)];
        let mut short = entries.clone();
        short.push(entry(4, Item::user("Проверь.")));
        let asked = prompt(&context(&short, &[]).unwrap());
        assert!(asked.contains("Это короткий ответ на то, что человек услышал последним: «Конечно,") && asked.contains("это стоит проверить.»"), "{asked}");
        let mut long = entries;
        long.push(entry(4, Item::user("А как там вообще с голосом, всё ровно звучит?")));
        assert!(!prompt(&context(&long, &[]).unwrap()).contains("короткий ответ"), "a whole question stands on its own");
        let news = vec![text(1, "m", warned), entry(2, Item::User { relayed: false, aloud: None, delivery: None,
            text: "Задача 5 закончила".into(), attachments: vec![], source: Some(UPDATES.into()), aside: None, reaction: None })];
        assert!(!prompt(&context(&news, &[]).unwrap()).contains("короткий ответ"), "news is no answer");
    }

    #[test]
    fn a_long_line_keeps_its_start_and_its_end_and_what_was_said_is_bounded() {
        let line = format!("Начало реплики. {} Это стоит проверить.", "середина ".repeat(80));
        let c = cut(&line, LINE_CHARS);
        assert!(c.starts_with("Начало реплики.") && c.ends_with("Это стоит проверить.") && c.contains('…'), "{c}");
        let entries = vec![entry(1, Item::user("y".repeat(5000)))];
        let said: Vec<String> = (0..10).map(|i| format!("фраза {i}")).collect();
        let ctx = context(&entries, &said).unwrap();
        assert_eq!(ctx.said, ["фраза 6", "фраза 7", "фраза 8", "фраза 9"], "the latest");
        let Event::Said(event) = ctx.event else { panic!() };
        assert_eq!(event.chars().count(), EVENT_CHARS + 1);
    }
}
