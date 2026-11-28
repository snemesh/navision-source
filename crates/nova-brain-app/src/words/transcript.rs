// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the transcript says around the conversation: the agent at work,
//! its subagents and jobs, its question, «Охрана», rewinding files.

use nova_words::lang::Forms;

/// «3 шага» of a job or a subagent.
pub const STEPS: Forms = Forms { ru: ["шаг", "шага", "шагов"], en: ["step", "steps"], uk: ["крок", "кроки", "кроків"], sk: ["krok", "kroky", "krokov"] };
/// «2 файла» to rewind.
pub const FILES: Forms = Forms { ru: ["файл", "файла", "файлов"], en: ["file", "files"], uk: ["файл", "файли", "файлів"], sk: ["súbor", "súbory", "súborov"] };

/// «5 снимков» past a folded gallery.
pub const SHOTS: Forms =
    Forms { ru: ["снимок", "снимка", "снимков"], en: ["shot", "shots"], uk: ["знімок", "знімки", "знімків"], sk: ["snímka", "snímky", "snímok"] };

nova_words::phrases! {
    pub fn shots_more(more: &str) { ru: "Ещё {more}", en: "{more} more", uk: "Ще {more}", sk: "Ďalšie: {more}" }
    pub fn shots_fold() { ru: "Свернуть снимки", en: "Fold the shots", uk: "Згорнути знімки", sk: "Zbaliť snímky" }
    pub fn shot_gone() { ru: "Снимок уже удалён", en: "The shot is gone", uk: "Знімок уже видалено", sk: "Snímka už bola odstránená" }
    pub fn shot_step(step: &str) { ru: "Шаг: {step}", en: "Step: {step}", uk: "Крок: {step}", sk: "Krok: {step}" }
    pub fn preview() { ru: "Предпросмотр", en: "Preview", uk: "Попередній перегляд", sk: "Náhľad" }
    pub fn diagram() { ru: "Диаграмма", en: "Diagram", uk: "Діаграма", sk: "Diagram" }
    pub fn background() { ru: "Фоновые задачи", en: "Background tasks", uk: "Фонові задачі", sk: "Úlohy na pozadí" }
    pub fn background_n(running: &str) {
        ru: "Фоновые задачи · {running}",
        en: "Background tasks · {running}",
        uk: "Фонові задачі · {running}",
        sk: "Úlohy na pozadí · {running}",
    }
    pub fn jobs_label() { ru: "Команды и подагенты", en: "Commands and subagents", uk: "Команди й підагенти", sk: "Príkazy a podagenti" }
    pub fn no_jobs_1() {
        ru: "Пока нет. Здесь появятся команды, которые агент",
        en: "None yet. Commands the agent",
        uk: "Поки немає. Тут з'являться команди, які агент",
        sk: "Zatiaľ nič. Tu sa objavia príkazy, ktoré agent",
    }
    pub fn no_jobs_2() {
        ru: "пустил в фон, и его подагенты.",
        en: "sends to the background, and its subagents, show here.",
        uk: "пустив у фон, і його підагенти.",
        sk: "spustil na pozadí, a jeho podagenti.",
    }
    pub fn agent_plan() { ru: "План агента", en: "The agent's plan", uk: "План агента", sk: "Plán agenta" }
    pub fn job_running() { ru: "идёт", en: "running", uk: "іде", sk: "beží" }
    pub fn job_done() { ru: "готово", en: "done", uk: "готово", sk: "hotovo" }
    pub fn job_failed() { ru: "ошибка", en: "error", uk: "помилка", sk: "chyba" }
    pub fn job_stopped() { ru: "остановлена", en: "stopped", uk: "зупинена", sk: "zastavená" }
    pub fn job_ended() { ru: "закончилась", en: "ended", uk: "закінчилася", sk: "skončila" }
    pub fn stop() { ru: "Остановить", en: "Stop", uk: "Зупинити", sk: "Zastaviť" }
    pub fn working() { ru: "в работе", en: "working", uk: "у роботі", sk: "v práci" }
    pub fn waiting() { ru: "ждёт", en: "waiting", uk: "чекає", sk: "čaká" }
    pub fn no_description() { ru: "без описания", en: "no description", uk: "без опису", sk: "bez popisu" }
    pub fn subagent(what: &str) { ru: "Подагент: {what}", en: "Subagent: {what}", uk: "Підагент: {what}", sk: "Podagent: {what}" }
    pub fn subagent_kind(kind: &str, what: &str) {
        ru: "Подагент · {kind}: {what}",
        en: "Subagent · {kind}: {what}",
        uk: "Підагент · {kind}: {what}",
        sk: "Podagent · {kind}: {what}",
    }
    pub fn sub_working() { ru: "работает", en: "working", uk: "працює", sk: "pracuje" }
    pub fn sub_stopped() { ru: "остановлен", en: "stopped", uk: "зупинений", sk: "zastavený" }
    pub fn sub_ended() { ru: "закончил", en: "done", uk: "закінчив", sk: "skončil" }
    pub fn guard() { ru: "Охрана", en: "Guard", uk: "Охорона", sk: "Stráž" }
    pub fn guard_review() { ru: "Охрана · рецензент", en: "Guard · reviewer", uk: "Охорона · рецензент", sk: "Stráž · recenzent" }
    pub fn observer() { ru: "Наблюдатель Диспетчера", en: "Dispatcher's observer", uk: "Спостерігач Диспетчера", sk: "Pozorovateľ Dispečera" }
    pub fn starting() { ru: "Запускаю агента", en: "Starting the agent", uk: "Запускаю агента", sk: "Spúšťam agenta" }
    pub fn writing() { ru: "Пишет ответ", en: "Writing the answer", uk: "Пише відповідь", sk: "Píše odpoveď" }
    pub fn weighing() { ru: "Думает над результатом", en: "Thinking over the result", uk: "Думає над результатом", sk: "Premýšľa nad výsledkom" }
    pub fn thinking() { ru: "Думает", en: "Thinking", uk: "Думає", sk: "Premýšľa" }
    /// The turn runs, and the service found its agent silent with no command under it (`Event::Stalled`): a fact, no cause.
    pub fn no_progress() { ru: "Нет вестей от агента", en: "No progress from the agent", uk: "Немає новин від агента", sk: "Žiadny pokrok od agenta" }
    pub fn thought() { ru: "Размышления", en: "Thinking", uk: "Міркування", sk: "Úvahy" }
    pub fn secs(s: i64) { ru: "{s} с", en: "{s} s", uk: "{s} с", sk: "{s} s" }
    pub fn min_secs(m: i64, s: i64) { ru: "{m} мин {s} с", en: "{m} min {s} s", uk: "{m} хв {s} с", sk: "{m} min {s} s" }
    pub fn hours_min(h: i64, m: i64) { ru: "{h} ч {m} мин", en: "{h} h {m} min", uk: "{h} год {m} хв", sk: "{h} h {m} min" }
    pub fn turn_total(t: &str) { ru: "всего {t}", en: "{t} in all", uk: "усього {t}", sk: "spolu {t}" }
    /// The person's words their voice (a dispatcher's secretary, a chat's voice) passed on in their name.
    pub fn voice_passed() { ru: "Передано голосом", en: "Passed on by the voice", uk: "Передано голосом", sk: "Odovzdané hlasom" }
    pub fn task_updates() { ru: "Обновления задач", en: "Task updates", uk: "Оновлення задач", sk: "Novinky úloh" }
    /// A message another Claude session sent through Claude's app (Remote Control).
    pub fn peer_message() {
        ru: "Сообщение другой сессии Claude", en: "From another Claude session", uk: "Повідомлення іншої сесії Claude", sk: "Správa inej relácie Claude"
    }
    pub fn agent_asks() { ru: "Агент спрашивает", en: "The agent asks", uk: "Агент питає", sk: "Agent sa pýta" }
    pub fn own_answer() {
        ru: "Свой ответ — напишите в поле ввода и отправьте",
        en: "Your own answer: write it in the field below and send",
        uk: "Свою відповідь — напишіть у полі вводу й надішліть",
        sk: "Vlastná odpoveď: napíšte ju do poľa nižšie a odošlite",
    }
    pub fn reply() { ru: "Ответить", en: "Reply", uk: "Відповісти", sk: "Odpovedať" }
    pub fn skip_esc() { ru: "Не отвечать  Esc", en: "Do not answer  Esc", uk: "Не відповідати  Esc", sk: "Neodpovedať  Esc" }
    pub fn skip() { ru: "Не отвечать", en: "Do not answer", uk: "Не відповідати", sk: "Neodpovedať" }
    pub fn answered_with(answers: &str) { ru: "Ответ: {answers}", en: "Answer: {answers}", uk: "Відповідь: {answers}", sk: "Odpoveď: {answers}" }
    pub fn answered() { ru: "Отвечено", en: "Answered", uk: "Відповіли", sk: "Zodpovedané" }
    pub fn rewind_link() { ru: "↶ Вернуть сюда", en: "↶ Go back here", uk: "↶ Повернути сюди", sk: "↶ Vrátiť sem" }
    pub fn cannot_rewind(e: &str) {
        ru: "Вернуть файлы нельзя: {e}",
        en: "The files cannot go back: {e}",
        uk: "Повернути файли не можна: {e}",
        sk: "Súbory sa nedajú vrátiť: {e}",
    }
    pub fn partly(e: &str) {
        ru: "Файлы вернулись не все: {e}",
        en: "Not all files went back: {e}",
        uk: "Файли повернулися не всі: {e}",
        sk: "Nevrátili sa všetky súbory: {e}",
    }
    pub fn nothing_to_rewind() {
        ru: "С этого места файлы не менялись — возвращать нечего",
        en: "The files have not changed since here: nothing to restore",
        uk: "З цього місця файли не змінювалися — повертати нічого",
        sk: "Od tohto miesta sa súbory nezmenili: nie je čo vrátiť",
    }
    pub fn rewound(files: &str) {
        ru: "Файлы возвращены к этому месту: {files}",
        en: "Files restored to this point: {files}",
        uk: "Файли повернуто до цього місця: {files}",
        sk: "Súbory vrátené na toto miesto: {files}",
    }
    pub fn rewind_ask(files: &str) {
        ru: "Вернуть {files} к этому месту?",
        en: "Restore {files} to this point?",
        uk: "Повернути {files} до цього місця?",
        sk: "Vrátiť {files} na toto miesto?",
    }
    pub fn and_more(n: usize) { ru: "и ещё {n}", en: "and {n} more", uk: "і ще {n}", sk: "a ďalšie {n}" }
    pub fn rewind() { ru: "Вернуть", en: "Restore", uk: "Повернути", sk: "Vrátiť" }
    pub fn turn_stopped(why: &str) { ru: "Ход остановлен: {why}", en: "The turn stopped: {why}", uk: "Хід зупинено: {why}", sk: "Ťah sa zastavil: {why}" }
    pub fn turn_stopped_by_user() { ru: "Ход остановлен", en: "The turn was stopped", uk: "Хід зупинено", sk: "Ťah bol zastavený" }
    pub fn error(what: &str) { ru: "Ошибка: {what}", en: "Error: {what}", uk: "Помилка: {what}", sk: "Chyba: {what}" }
    /// A skill or plugin the agent put in place past «Настроить», and its check.
    pub fn installed(kind: &str, name: &str, path: &str, verdict: &str) {
        ru: "Агент поставил {kind} «{name}» в обход «Настроить» ({path}). Проверка: {verdict}",
        en: "The agent installed the {kind} «{name}» past «Customize» ({path}). The check: {verdict}",
        uk: "Агент встановив {kind} «{name}» в обхід «Налаштувати» ({path}). Перевірка: {verdict}",
        sk: "Agent nainštaloval {kind} «{name}» mimo «Prispôsobiť» ({path}). Kontrola: {verdict}",
    }
    pub fn installed_skill() { ru: "навык", en: "skill", uk: "навичку", sk: "zručnosť" }
    pub fn installed_plugin() { ru: "плагин", en: "plugin", uk: "плагін", sk: "doplnok" }
    pub fn installed_safe() { ru: "безопасно", en: "safe", uk: "безпечно", sk: "bezpečné" }
    pub fn installed_questions() { ru: "есть вопросы", en: "has questions", uk: "є питання", sk: "sú otázky" }
    pub fn installed_danger() { ru: "опасно", en: "dangerous", uk: "небезпечно", sk: "nebezpečné" }
    pub fn compacted() {
        ru: "Разговор сжат в сводку: агент помнит её, а не каждое сообщение",
        en: "The conversation was compacted: the agent keeps its summary, not every message",
        uk: "Розмову стиснуто в зведення: агент пам'ятає його, а не кожне повідомлення",
        sk: "Rozhovor bol zhrnutý: agent si pamätá súhrn, nie každú správu",
    }
    pub fn agent_stopped() {
        ru: "Агент остановился; следующее сообщение запустит его снова",
        en: "The agent stopped; the next message starts it again",
        uk: "Агент зупинився; наступне повідомлення запустить його знову",
        sk: "Agent sa zastavil; ďalšia správa ho znova spustí",
    }
    pub fn files_picker_failed() {
        ru: "Не удалось открыть выбор файлов",
        en: "Could not open the file picker",
        uk: "Не вдалося відкрити вибір файлів",
        sk: "Výber súborov sa nepodarilo otvoriť",
    }
    pub fn folder_picker_failed() {
        ru: "Не удалось открыть выбор папки",
        en: "Could not open the folder picker",
        uk: "Не вдалося відкрити вибір теки",
        sk: "Výber priečinka sa nepodarilo otvoriť",
    }
    pub fn folder_picker_why(why: &str) {
        ru: "Выбор папки не открылся: {why}",
        en: "The folder picker did not open: {why}",
        uk: "Вибір теки не відкрився: {why}",
        sk: "Výber priečinka sa neotvoril: {why}",
    }
    pub fn files_picker_why(why: &str) {
        ru: "Выбор файлов не открылся: {why}",
        en: "The file picker did not open: {why}",
        uk: "Вибір файлів не відкрився: {why}",
        sk: "Výber súborov sa neotvoril: {why}",
    }
    pub fn project_folder() { ru: "Папка проекта", en: "The project's folder", uk: "Тека проєкту", sk: "Priečinok projektu" }
    pub fn new_in_named(name: &str) {
        ru: "Новая задача в проекте «{name}»",
        en: "New task in the project «{name}»",
        uk: "Нова задача в проєкті «{name}»",
        sk: "Nová úloha v projekte «{name}»",
    }
    pub fn project_menu(name: &str) {
        ru: "Меню проекта «{name}»",
        en: "The menu of project «{name}»",
        uk: "Меню проєкту «{name}»",
        sk: "Ponuka projektu «{name}»",
    }
    pub fn delete_project() { ru: "Удалить проект", en: "Delete the project", uk: "Видалити проєкт", sk: "Odstrániť projekt" }
    pub fn add_folder() { ru: "Добавить папку", en: "Add a folder", uk: "Додати теку", sk: "Pridať priečinok" }
    pub fn remove_folder(path: &str) { ru: "Убрать папку {path}", en: "Remove folder {path}", uk: "Прибрати теку {path}", sk: "Odobrať priečinok {path}" }
    /// A link to what is not there.
    pub fn missing(path: &str) {
        ru: "Нет такого файла или папки: {path}",
        en: "No such file or folder: {path}",
        uk: "Немає такого файлу або теки: {path}",
        sk: "Taký súbor ani priečinok neexistuje: {path}",
    }
}
