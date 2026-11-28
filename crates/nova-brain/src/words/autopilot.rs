// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a dispatcher's «Автопилот» says: its button, the card that tells
//! what is handed over before it turns on, and the lines of its record.

nova_words::phrases! {
    /// The header's button, off and on alike: lit while on.
    pub fn name() { ru: "Автопилот", en: "Autopilot", uk: "Автопілот", sk: "Autopilot" }
    pub fn tip_off() {
        ru: "Автопилот выключен: Диспетчер спрашивает вас. Включить — он будет решать сам",
        en: "Autopilot is off: the dispatcher asks you. Turn it on and it decides itself",
        uk: "Автопілот вимкнено: Диспетчер питає вас. Увімкнути — він вирішуватиме сам",
        sk: "Autopilot je vypnutý: Dispečer sa pýta vás. Po zapnutí rozhoduje sám",
    }
    pub fn tip_on() {
        ru: "Автопилот включён: Диспетчер решает за вас. Нажмите, чтобы выключить",
        en: "Autopilot is on: the dispatcher decides for you. Press to turn it off",
        uk: "Автопілот увімкнено: Диспетчер вирішує за вас. Натисніть, щоб вимкнути",
        sk: "Autopilot je zapnutý: Dispečer rozhoduje za vás. Stlačením ho vypnete",
    }
    pub fn ask() {
        ru: "Включить Автопилот? Диспетчер будет решать за вас",
        en: "Turn Autopilot on? The dispatcher will decide for you",
        uk: "Увімкнути Автопілот? Диспетчер вирішуватиме за вас",
        sk: "Zapnúť Autopilot? Dispečer bude rozhodovať za vás",
    }
    pub fn answers() {
        ru: "Сам отвечает на вопросы и запросы разрешений задач — и на команды вне песочницы",
        en: "Answers the tasks' questions and permission requests itself — commands out of the sandbox too",
        uk: "Сам відповідає на питання й запити дозволів задач — і на команди поза пісочницею",
        sk: "Sám odpovedá na otázky a žiadosti úloh o povolenie — aj na príkazy mimo pieskoviska",
    }
    pub fn decides() {
        ru: "Сам принимает рабочие решения: влить, продолжить, какой вариант выбрать",
        en: "Makes the working decisions itself: merge, go on, which option to take",
        uk: "Сам ухвалює робочі рішення: влити, продовжити, який варіант обрати",
        sk: "Sám robí pracovné rozhodnutia: zlúčiť, pokračovať, ktorú možnosť zvoliť",
    }
    pub fn manages() {
        ru: "Меняет режим задач (не свободнее своего), останавливает, ставит расписание и убирает в архив",
        en: "Changes the tasks' mode (never freer than its own), stops, schedules and archives them",
        uk: "Змінює режим задач (не вільніше за свій), зупиняє, ставить розклад і прибирає в архів",
        sk: "Mení režim úloh (nie voľnejší než vlastný), zastavuje ich, plánuje a archivuje",
    }
    pub fn chats() {
        ru: "То же — в ваших чатах, до которых он дотягивается",
        en: "The same in your own chats within its reach",
        uk: "Те саме — у ваших чатах, до яких він дотягується",
        sk: "To isté vo vašich chatoch v jeho dosahu",
    }
    pub fn recorded() {
        ru: "Каждое решение записывается строкой «Автопилот» в его чате и в чате задачи",
        en: "Every decision is written as an «Autopilot» line in its chat and in the task's",
        uk: "Кожне рішення записується рядком «Автопілот» у його чаті й у чаті задачі",
        sk: "Každé rozhodnutie sa zapíše riadkom «Autopilot» v jeho chate aj v chate úlohy",
    }
    pub fn kept() {
        ru: "За вами: этот переключатель, «Полный доступ», удаление навсегда, проекты.",
        en: "Still yours: this switch, «Full access», deleting forever, projects.",
        uk: "За вами: цей перемикач, «Повний доступ», видалення назавжди, проєкти.",
        sk: "Zostáva vám: tento prepínač, «Plný prístup», odstránenie navždy, projekty.",
    }
    pub fn turn_on() { ru: "Включить", en: "Turn on", uk: "Увімкнути", sk: "Zapnúť" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }

    // The record's lines.
    pub fn turned_on() { ru: "Автопилот включён вами", en: "You turned Autopilot on", uk: "Автопілот увімкнено вами", sk: "Zapli ste Autopilot" }
    pub fn turned_off() { ru: "Автопилот выключен вами", en: "You turned Autopilot off", uk: "Автопілот вимкнено вами", sk: "Vypli ste Autopilot" }
    pub fn line(who: &str, did: &str) {
        ru: "Автопилот · {who}: {did}",
        en: "Autopilot · {who}: {did}",
        uk: "Автопілот · {who}: {did}",
        sk: "Autopilot · {who}: {did}",
    }
    pub fn about(did: &str, what: &str) { ru: "{did} — {what}", en: "{did} — {what}", uk: "{did} — {what}", sk: "{did} — {what}" }
    pub fn task(id: u64) { ru: "чат {id}", en: "chat {id}", uk: "чат {id}", sk: "chat {id}" }
    pub fn allowed() { ru: "разрешил", en: "allowed", uk: "дозволив", sk: "povolil" }
    pub fn allowed_session() { ru: "разрешил до конца задачи", en: "allowed until the task ends", uk: "дозволив до кінця задачі", sk: "povolil do konca úlohy" }
    pub fn denied() { ru: "отказал", en: "denied", uk: "відмовив", sk: "zamietol" }
    pub fn allowed_out() {
        ru: "разрешил команду вне песочницы",
        en: "allowed a command out of the sandbox",
        uk: "дозволив команду поза пісочницею",
        sk: "povolil príkaz mimo pieskoviska",
    }
    pub fn denied_out() {
        ru: "отказал в команде вне песочницы",
        en: "denied a command out of the sandbox",
        uk: "відмовив у команді поза пісочницею",
        sk: "zamietol príkaz mimo pieskoviska",
    }
    pub fn answered(answer: &str) { ru: "ответил «{answer}»", en: "answered «{answer}»", uk: "відповів «{answer}»", sk: "odpovedal «{answer}»" }
    pub fn mode(mode: &str) { ru: "режим — {mode}", en: "mode — {mode}", uk: "режим — {mode}", sk: "režim — {mode}" }
    pub fn stopped() { ru: "остановил", en: "stopped it", uk: "зупинив", sk: "zastavil" }
    pub fn scheduled() { ru: "изменил расписание", en: "changed its schedule", uk: "змінив розклад", sk: "zmenil plán" }
    pub fn archived() { ru: "убрал в архив", en: "archived", uk: "прибрав в архів", sk: "archivoval" }
    pub fn not_archived() { ru: "не стал архивировать", en: "did not archive", uk: "не став архівувати", sk: "nearchivoval" }

    pub fn mode_plan() { ru: "план", en: "plan", uk: "план", sk: "plán" }
    pub fn mode_ask() { ru: "спрашивать", en: "ask", uk: "питати", sk: "pýtať sa" }
    pub fn mode_edits() { ru: "правки без вопросов", en: "edits without asking", uk: "правки без питань", sk: "úpravy bez otázok" }
    pub fn mode_reviewed() { ru: "авто", en: "auto-review", uk: "авто", sk: "auto" }
    pub fn mode_auto() { ru: "без вопросов", en: "without asking", uk: "без питань", sk: "bez otázok" }
}
