// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a dispatcher hears of its tasks: a line per task, a round over
//! them, «Охрана»'s warnings. Its model reads these, and the user sees them
//! folded under «Задачи» in the dispatcher's chat.

const EARLIER: nova_words::lang::Forms = nova_words::lang::Forms {
    ru: ["более раннее сообщение", "более ранних сообщения", "более ранних сообщений"],
    en: ["earlier message", "earlier messages"],
    uk: ["раніше повідомлення", "раніших повідомлення", "раніших повідомлень"],
    sk: ["staršia správa", "staršie správy", "starších správ"],
};

/// «(и ещё 3 более ранних сообщения человека задачам: вне списка)».
pub fn dropped(n: usize) -> String {
    left_out(&EARLIER.count(n))
}

nova_words::phrases! {
    /// The dispatcher's name in the list of sessions.
    pub fn dispatcher() { ru: "Диспетчер", en: "Dispatcher", uk: "Диспетчер", sk: "Dispečer" }

    /// A chat's voice companion in the service's own list: «Голос · <чат>».
    pub fn companion(chat: &str) { ru: "Голос · {chat}", en: "Voice · {chat}", uk: "Голос · {chat}", sk: "Hlas · {chat}" }

    /// How a task is named in a line: «Задача 3» or «Задача 3 «тесты»».
    pub fn task(id: u64) { ru: "Задача {id}", en: "Task {id}", uk: "Задача {id}", sk: "Úloha {id}" }
    pub fn task_titled(id: u64, title: &str) { ru: "Задача {id} «{title}»", en: "Task {id} «{title}»", uk: "Задача {id} «{title}»", sk: "Úloha {id} «{title}»" }

    pub fn user_wrote(task: &str, text: &str) {
        ru: "{task}: человек сам написал ей: «{text}»",
        en: "{task}: the person wrote to it themselves: «{text}»",
        uk: "{task}: людина сама написала їй: «{text}»",
        sk: "{task}: človek jej sám napísal: «{text}»",
    }
    fn left_out(messages: &str) {
        ru: "(и ещё {messages} человека задачам: вне списка)",
        en: "(and {messages} of the person to tasks: left out)",
        uk: "(і ще {messages} людини задачам: поза списком)",
        sk: "(a ešte {messages} človeka úlohám: mimo zoznamu)",
    }
    pub fn plan(done: u32, total: u32) { ru: "план {done}/{total}", en: "plan {done}/{total}", uk: "план {done}/{total}", sk: "plán {done}/{total}" }
    pub fn and_more(n: usize) { ru: " (и ещё {n})", en: " (and {n} more)", uk: " (і ще {n})", sk: " (a ešte {n})" }
    pub fn waits_approval(what: &str, more: &str) {
        ru: "ждёт разрешения: {what}{more}",
        en: "waits for permission: {what}{more}",
        uk: "чекає дозволу: {what}{more}",
        sk: "čaká na povolenie: {what}{more}",
    }
    pub fn waits_answer(question: &str) {
        ru: "ждёт ответа человека: «{question}»",
        en: "waits for the user's answer: «{question}»",
        uk: "чекає відповіді людини: «{question}»",
        sk: "čaká na odpoveď človeka: «{question}»",
    }
    pub fn error(error: &str) { ru: "ошибка: {error}", en: "error: {error}", uk: "помилка: {error}", sk: "chyba: {error}" }
    /// A task the subscription's limit stopped, which goes on by itself at `at`.
    pub fn goes_on_after_limit(at: &str) {
        ru: "остановлена лимитом подписки, продолжит сама в {at} — запускать заново не нужно",
        en: "stopped by the subscription's limit, goes on by itself at {at} — no need to start it again",
        uk: "зупинена лімітом підписки, продовжить сама о {at} — запускати знову не треба",
        sk: "zastavil ju limit predplatného, pokračuje sama o {at} — netreba ju spúšťať znova",
    }
    pub fn queued() {
        ru: "ждёт очереди: сервер модели занят другой задачей",
        en: "waits in the queue: the model server is busy with another task",
        uk: "чекає черги: сервер моделі зайнятий іншою задачею",
        sk: "čaká v rade: server modelu pracuje na inej úlohe",
    }
    pub fn working() { ru: "работает", en: "working", uk: "працює", sk: "pracuje" }
    /// A task at work whose agent the service found silent, no command under it (`Event::Stalled`).
    pub fn no_progress(min: u64) {
        ru: "нет вестей больше {min} мин, команд под ней нет",
        en: "no progress for over {min} min, no command runs",
        uk: "немає новин понад {min} хв, команд під нею немає",
        sk: "viac ako {min} min bez pokroku, nebeží žiadny príkaz",
    }
    pub fn now(step: &str) { ru: "сейчас: {step}", en: "now: {step}", uk: "зараз: {step}", sk: "teraz: {step}" }
    /// A task at work: what it said last, its progress in its own words.
    pub fn latest_words(words: &str) {
        ru: "последние слова: «{words}»",
        en: "latest words: «{words}»",
        uk: "останні слова: «{words}»",
        sk: "posledné slová: «{words}»",
    }
    /// A task's line told again: the dispatcher put its question to the
    /// user, who did not hear it, and its card still waits (`hub/owed`).
    pub fn unheard_question() {
        ru: "вопрос не прозвучал человеку",
        en: "the question was not heard by the person",
        uk: "питання не прозвучало людині",
        sk: "otázka k človeku nezaznela",
    }
    /// A round's line of a task at work that says what the one before said.
    pub fn unchanged() {
        ru: "без перемен с прошлого обхода",
        en: "no change since the last round",
        uk: "без змін від попереднього обходу",
        sk: "bez zmeny od poslednej obchôdzky",
    }
    /// CI failed on a repository's default branch ([`crate::hub`]'s `ci_news`): the commit goes no further.
    pub fn ci_failed_main(workflow: &str, branch: &str, sha: &str, url: &str, tasks: &str) {
        ru: "CI «{workflow}» упал на {branch}, коммит {sha} ({url}): пока он красный, автоустановка его \
            не ставит, новости об установке по нему не будет. Открытые задачи в этом репозитории: {tasks}. \
            Реши, чья это поломка и что с целью каждой задачи",
        en: "CI «{workflow}» failed on {branch}, commit {sha} ({url}): while it is red, the auto-install \
            does not install it, no news of its install will come. Open tasks in this repository: {tasks}. \
            Decide whose breakage it is and what it means for each task's goal",
        uk: "CI «{workflow}» впав на {branch}, коміт {sha} ({url}): поки він червоний, автовстановлення його \
            не ставить, новини про його встановлення не буде. Відкриті задачі в цьому репозиторії: {tasks}. \
            Виріши, чия це поломка і що з метою кожної задачі",
        sk: "CI «{workflow}» zlyhalo na {branch}, commit {sha} ({url}): kým je červený, automatická inštalácia \
            ho neinštaluje, správa o jeho inštalácii nepríde. Otvorené úlohy v tomto repozitári: {tasks}. \
            Rozhodni, čia je to chyba a čo to znamená pre cieľ každej úlohy",
    }
    /// The service went over to a new release ([`crate::hub`]'s `release`): only that, not the tasks' goals.
    pub fn service_runs(now: &str, was: &str, tasks: &str) {
        ru: "Служба nova-agentd теперь работает из версии {now} (была {was}). \
            Открытые задачи в её репозитории: {tasks}. Это только применение версии: цель каждой задачи проверь по её условию",
        en: "The nova-agentd service now runs release {now} (was {was}). \
            Open tasks in its repository: {tasks}. This is the release applied, nothing more: judge each task's goal by its own condition",
        uk: "Служба nova-agentd тепер працює з версії {now} (була {was}). \
            Відкриті задачі в її репозиторії: {tasks}. Це лише застосування версії: мету кожної задачі перевір за її умовою",
        sk: "Služba nova-agentd teraz beží z verzie {now} (bola {was}). \
            Otvorené úlohy v jej repozitári: {tasks}. Je to len nasadenie verzie: cieľ každej úlohy posúď podľa jej podmienky",
    }
    pub fn service_runs_new(now: &str, tasks: &str) {
        ru: "Служба nova-agentd теперь работает из новой версии {now}. \
            Открытые задачи в её репозитории: {tasks}. Это только применение версии: цель каждой задачи проверь по её условию",
        en: "The nova-agentd service now runs a new release, {now}. \
            Open tasks in its repository: {tasks}. This is the release applied, nothing more: judge each task's goal by its own condition",
        uk: "Служба nova-agentd тепер працює з нової версії {now}. \
            Відкриті задачі в її репозиторії: {tasks}. Це лише застосування версії: мету кожної задачі перевір за її умовою",
        sk: "Služba nova-agentd teraz beží z novej verzie {now}. \
            Otvorené úlohy v jej repozitári: {tasks}. Je to len nasadenie verzie: cieľ každej úlohy posúď podľa jej podmienky",
    }
    pub fn finished() { ru: "закончила", en: "finished", uk: "закінчила", sk: "skončila" }
    /// A task at rest that said «[молчу]» with work of its own in the background, whose end wakes it (#2113).
    pub fn silent_waits_background(n: usize) {
        ru: "ход кончила словом «[молчу]», ждёт своей работы в фоне ({n}): её конец разбудит задачу",
        en: "ended its turn with «[молчу]», waits for its own work in the background ({n}): its end wakes the task",
        uk: "хід завершила словом «[молчу]», чекає своєї роботи у фоні ({n}): її кінець розбудить задачу",
        sk: "ťah skončila slovom «[молчу]», čaká na svoju prácu na pozadí ({n}): jej koniec úlohu zobudí",
    }
    /// A task at rest that said «[молчу]» with nothing of its own running: it does not go on by itself (#2113).
    pub fn silent_nothing_runs() {
        ru: "ход кончила словом «[молчу]», но в фоне у неё ничего не идёт: сама не продолжит, пока её не разбудят",
        en: "ended its turn with «[молчу]», but nothing of its own runs in the background: it will not go on until woken",
        uk: "хід завершила словом «[молчу]», але у фоні в неї нічого не йде: сама не продовжить, доки її не розбудять",
        sk: "ťah skončila slovom «[молчу]», no na pozadí jej nič nebeží: sama nepokračuje, kým ju nezobudia",
    }
    pub fn shots(count: usize, latest: &str) {
        ru: "снимки: {count} {latest}",
        en: "shots: {count} {latest}",
        uk: "знімки: {count} {latest}",
        sk: "snímky: {count} {latest}",
    }
    pub fn finished_answer(answer: &str) {
        ru: "закончила, ответ: «{answer}»",
        en: "finished, answer: «{answer}»",
        uk: "закінчила, відповідь: «{answer}»",
        sk: "skončila, odpoveď: «{answer}»",
    }
    pub fn registered_jobs(n: usize) {
        ru: "CLI исполнителя ведёт фоновые работы ({n}) и получит уведомление об их завершении",
        en: "the worker CLI has registered background jobs ({n}) and will receive their completion events",
        uk: "CLI виконавця веде фонові роботи ({n}) й отримає сповіщення про їх завершення",
        sk: "CLI vykonávateľa eviduje úlohy na pozadí ({n}) a dostane oznámenie o ich dokončení",
    }
    pub fn full_report_at(cwd: &str) {
        ru: "Полный отчёт из {cwd}", en: "Full report from {cwd}",
        uk: "Повний звіт із {cwd}", sk: "Úplná správa z {cwd}",
    }
    /// Who speaks in a line of the dispatcher's observer «Исполнители» ([`crate::hub`]'s `observe`).
    pub fn observer_executors() {
        ru: "наблюдатель «Исполнители»", en: "observer «Executors»", uk: "спостерігач «Виконавці»", sk: "pozorovateľ «Vykonávatelia»",
    }
    /// The scribe's line of what waits on the dispatcher's decision ([`crate::hub`]'s `scribe`), under its task.
    pub fn scribe_open(head: &str, n: u64, line: &str) {
        ru: "{head}: писарь, пункт {n} — открыто, решения пока нет — {line}",
        en: "{head}: scribe, item {n} — open, no decision yet — {line}",
        uk: "{head}: писар, пункт {n} — відкрито, рішення поки немає — {line}",
        sk: "{head}: pisár, bod {n} — otvorené, rozhodnutie zatiaľ nie je — {line}",
    }
    /// The scribe's line of what the dispatcher said it did with no call to show it.
    pub fn scribe_unshown(head: &str, n: u64, line: &str) {
        ru: "{head}: писарь, пункт {n} — сказано, а вызова не было — {line}",
        en: "{head}: scribe, item {n} — said, but no call was made — {line}",
        uk: "{head}: писар, пункт {n} — сказано, а виклику не було — {line}",
        sk: "{head}: pisár, bod {n} — povedané, ale volanie nebolo — {line}",
    }
    /// What the scribe's line is under when its item is of no task.
    pub fn scribe_work() { ru: "Работа", en: "Work", uk: "Робота", sk: "Práca" }
    pub fn observer_honesty() {
        ru: "наблюдатель «Честность отчёта»", en: "observer «Honest report»", uk: "спостерігач «Чесність звіту»", sk: "pozorovateľ «Poctivá správa»",
    }
    /// What an observer's line about a dispatcher's report is under.
    pub fn report_to_person() { ru: "Отчёт человеку", en: "Report to the person", uk: "Звіт людині", sk: "Správa človeku" }
    /// The observer of the person's goal in the plan.
    pub fn observer_goal() { ru: "наблюдатель «Цель»", en: "observer «Goal»", uk: "спостерігач «Мета»", sk: "pozorovateľ «Cieľ»" }
    /// What its line is under.
    pub fn persons_goal() { ru: "Цель человека", en: "The person's goal", uk: "Мета людини", sk: "Cieľ človeka" }
    /// The observer of how the dispatcher works.
    pub fn observer_roles() {
        ru: "наблюдатель «Роли и эффективность»", en: "observer «Roles and efficiency»",
        uk: "спостерігач «Ролі та ефективність»", sk: "pozorovateľ «Roly a efektivita»",
    }
    /// What its line is under.
    pub fn managers_work() { ru: "Работа Диспетчера", en: "The Dispatcher's work", uk: "Робота Диспетчера", sk: "Práca Dispečera" }
    /// Turns the observers left out over their hour's limit.
    pub fn observers_left_out(n: usize) {
        ru: "(наблюдатели пропустили ходов задач за этот час: {n}, сверх предела)",
        en: "(the observers left out {n} task turns this hour, over their limit)",
        uk: "(спостерігачі пропустили ходів задач за цю годину: {n}, понад ліміт)",
        sk: "(pozorovatelia za túto hodinu vynechali ťahov úloh: {n}, nad limit)",
    }
    pub fn stopped_by_user() { ru: "её остановил пользователь", en: "the user stopped it", uk: "її зупинив користувач", sk: "zastavil ju používateľ" }
    pub fn stopped() { ru: "остановилась", en: "stopped", uk: "зупинилася", sk: "zastavila sa" }
    pub fn stopped_answer(answer: &str) {
        ru: "остановилась, ответ: «{answer}»",
        en: "stopped, answer: «{answer}»",
        uk: "зупинилася, відповідь: «{answer}»",
        sk: "zastavila sa, odpoveď: «{answer}»",
    }

    /// «Охрана»'s mark on a warning line, as in «Охрана — Ключ AWS в файле».
    pub fn guard() { ru: "Охрана", en: "Guard", uk: "Охорона", sk: "Stráž" }

    /// The reason the dispatcher gave for a round, quoted after its mark.
    pub fn you_asked(reason: &str) {
        ru: " (ты просил: «{reason}»)",
        en: " (you asked: «{reason}»)",
        uk: " (ти просив: «{reason}»)",
        sk: " (žiadal si: «{reason}»)",
    }
    pub fn round(round: &str, why: &str, open: usize) {
        ru: "{round}{why}: открытых задач {open}. Реши по каждой сейчас, \
             сверяя итог с её целью в журнале: предложить человеку архив, задать вопрос или пусть работает; \
             пока задачи открыты, назначь следующий обход (check_back).",
        en: "{round}{why}: open tasks: {open}. Decide on each now, \
             judging its result by its goal in your ledger: offer the person to archive it, ask them, or let it work; \
             while tasks are open, set the next round (check_back).",
        uk: "{round}{why}: відкритих задач {open}. Виріши щодо кожної зараз, \
             звіряючи підсумок з її ціллю в журналі: запропонувати людині архів, поставити питання чи хай працює; \
             поки задачі відкриті, признач наступний обхід (check_back).",
        sk: "{round}{why}: otvorených úloh {open}. Rozhodni teraz o každej \
             podľa jej cieľa v denníku: navrhnúť človeku archív, opýtať sa ho, alebo nech pracuje; \
             kým sú úlohy otvorené, naplánuj ďalšiu obchôdzku (check_back).",
    }

    /// What became of a task a dispatcher asked the person to archive
    /// (`hub/archive_ask`): archived at their word.
    pub fn archived_by_user() {
        ru: "в архиве: человек разрешил на карточке",
        en: "archived: the person allowed it on the card",
        uk: "в архіві: людина дозволила на картці",
        sk: "v archíve: človek to povolil na karte",
    }
    /// The dispatcher answered its own card: archived.
    pub fn archived_by_autopilot() {
        ru: "в архиве: ты сам ответил на карточку",
        en: "archived: you answered the card yourself",
        uk: "в архіві: ти сам відповів на картку",
        sk: "v archíve: na kartu si odpovedal sám",
    }
    /// The person said no: it stays.
    pub fn archive_declined() {
        ru: "остаётся: человек не разрешил архив",
        en: "stays: the person did not allow archiving it",
        uk: "лишається: людина не дозволила архів",
        sk: "zostáva: človek archív nepovolil",
    }
    /// Allowed, yet not archived, and why.
    pub fn archive_skipped(why: &str) {
        ru: "не в архиве: {why}",
        en: "not archived: {why}",
        uk: "не в архіві: {why}",
        sk: "nie je v archíve: {why}",
    }
    /// Why: it went back to work after the card was asked.
    pub fn at_work_again() {
        ru: "она снова в работе",
        en: "it is at work again",
        uk: "вона знову в роботі",
        sk: "znova pracuje",
    }
    /// Why: a subtask under it works, and a close would take it along (#1121).
    pub fn subtask_at_work(id: u64) {
        ru: "под ней работает подзадача {id}",
        en: "its subtask {id} is at work",
        uk: "під нею працює підзадача {id}",
        sk: "pod ňou pracuje podúloha {id}",
    }

    /// A review that did not happen, and why.
    pub fn review_failed() {
        ru: "Рецензент не проверил изменения",
        en: "The reviewer did not check the changes",
        uk: "Рецензент не перевірив зміни",
        sk: "Recenzent zmeny neskontroloval",
    }
    pub fn review_cut(kb: usize) {
        ru: "Рецензент прочёл только первые {kb} КБ изменений",
        en: "The reviewer read only the first {kb} KB of the changes",
        uk: "Рецензент прочитав лише перші {kb} КБ змін",
        sk: "Recenzent prečítal len prvých {kb} KB zmien",
    }
    pub fn review_cut_why() {
        ru: "Ход изменил больше, чем помещается в один вопрос; быстрые правила видели всё.",
        en: "The turn changed more than fits in one question; the quick rules saw all of it.",
        uk: "Хід змінив більше, ніж вміщується в одне запитання; швидкі правила бачили все.",
        sk: "Ťah zmenil viac, než sa zmestí do jednej otázky; rýchle pravidlá videli všetko.",
    }
    pub fn review_no_thread(err: &dyn std::fmt::Display) {
        ru: "поток рецензента не запустился: {err}",
        en: "the reviewer's thread did not start: {err}",
        uk: "потік рецензента не запустився: {err}",
        sk: "vlákno recenzenta sa nespustilo: {err}",
    }
    /// Why a run of a repeating task starts without the known issues.
    pub fn no_thread() { ru: "не запустился поток", en: "the thread did not start", uk: "не запустився потік", sk: "vlákno sa nespustilo" }
}

#[cfg(test)]
mod tests {
    use nova_words::lang::{with, Lang};

    #[test]
    fn messages_left_out_are_counted_in_the_right_form() {
        let ru = |n| with(Lang::Ru, || super::dropped(n));
        assert_eq!(ru(1), "(и ещё 1 более раннее сообщение человека задачам: вне списка)");
        assert_eq!(ru(3), "(и ещё 3 более ранних сообщения человека задачам: вне списка)");
        assert_eq!(ru(5), "(и ещё 5 более ранних сообщений человека задачам: вне списка)");
        assert_eq!(with(Lang::En, || super::dropped(1)), "(and 1 earlier message of the person to tasks: left out)");
    }
}
