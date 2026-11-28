// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a step of an agent is called, in words: each tool call as the
//! Помощник's transcript and the phone's activity say it (`crate::step`).

nova_words::phrases! {
    pub fn edit(path: &str) { ru: "Изменить {path}", en: "Edit {path}", uk: "Змінити {path}", sk: "Upraviť {path}" }
    pub fn read(path: &str) { ru: "Прочитать {path}", en: "Read {path}", uk: "Прочитати {path}", sk: "Prečítať {path}" }
    pub fn find(query: &str) { ru: "Найти «{query}»", en: "Find «{query}»", uk: "Знайти «{query}»", sk: "Nájsť «{query}»" }
    pub fn web(query: &str) { ru: "В интернете: {query}", en: "On the web: {query}", uk: "В інтернеті: {query}", sk: "Na webe: {query}" }
    pub fn start_task() { ru: "Поставить задачу", en: "Start a task", uk: "Поставити задачу", sk: "Spustiť úlohu" }
    pub fn start_named(task: &str) {
        ru: "Поставить задачу «{task}»",
        en: "Start the task «{task}»",
        uk: "Поставити задачу «{task}»",
        sk: "Spustiť úlohu «{task}»",
    }
    pub fn start_subtask() { ru: "Поставить подзадачу", en: "Start a subtask", uk: "Поставити підзадачу", sk: "Spustiť podúlohu" }
    pub fn start_subtask_named(task: &str) {
        ru: "Поставить подзадачу «{task}»",
        en: "Start the subtask «{task}»",
        uk: "Поставити підзадачу «{task}»",
        sk: "Spustiť podúlohu «{task}»",
    }
    pub fn see_tasks() { ru: "Посмотреть задачи", en: "Look at the tasks", uk: "Переглянути задачі", sk: "Pozrieť úlohy" }
    pub fn task_status() { ru: "Узнать, как идёт задача", en: "Ask how a task goes", uk: "Дізнатися, як іде задача", sk: "Zistiť, ako ide úloha" }
    pub fn project_summary() {
        ru: "Прочитать сводку проекта", en: "Read the project summary", uk: "Прочитати зведення проєкту", sk: "Prečítať súhrn projektu"
    }
    pub fn project_status() {
        ru: "Посмотреть задачи проекта, ветки и PR",
        en: "Look at the project's tasks, branches and PRs",
        uk: "Переглянути задачі проєкту, гілки й PR",
        sk: "Pozrieť úlohy projektu, vetvy a PR",
    }
    pub fn pause_microphone() { ru: "Выключить микрофон", en: "Mute the microphone", uk: "Вимкнути мікрофон", sk: "Vypnúť mikrofón" }
    pub fn tell_task() { ru: "Передать задаче", en: "Tell a task", uk: "Передати задачі", sk: "Odovzdať úlohe" }
    pub fn allow_task() { ru: "Разрешить задаче", en: "Allow a task", uk: "Дозволити задачі", sk: "Povoliť úlohe" }
    pub fn allow_task_all() { ru: "Разрешить задаче до конца", en: "Allow a task to the end", uk: "Дозволити задачі до кінця", sk: "Povoliť úlohe až do konca" }
    pub fn refuse_task() { ru: "Отказать задаче", en: "Refuse a task", uk: "Відмовити задачі", sk: "Odmietnuť úlohu" }
    pub fn answer_task() { ru: "Ответить задаче", en: "Answer a task", uk: "Відповісти задачі", sk: "Odpovedať úlohe" }
    pub fn stop_task() { ru: "Остановить задачу", en: "Stop a task", uk: "Зупинити задачу", sk: "Zastaviť úlohu" }
    pub fn archive_task() { ru: "Задачу в архив", en: "Archive a task", uk: "Задачу в архів", sk: "Úlohu do archívu" }
    pub fn no_round() { ru: "Без обхода до новостей", en: "No round until there is news", uk: "Без обходу до новин", sk: "Bez obchôdzky až do noviniek" }
    pub fn round_in(m: &str) { ru: "Обход задач через {m} мин", en: "Task round in {m} min", uk: "Обхід задач через {m} хв", sk: "Obchôdzka úloh o {m} min" }
    pub fn set_round() { ru: "Назначить обход задач", en: "Set a task round", uk: "Призначити обхід задач", sk: "Naplánovať obchôdzku úloh" }
    pub fn deny_task() { ru: "Запретить задаче", en: "Deny a task", uk: "Заборонити задачі", sk: "Zakázať úlohe" }
    pub fn screenshot() { ru: "Снимок экрана", en: "Screenshot", uk: "Знімок екрана", sk: "Snímka obrazovky" }
    pub fn see_windows() { ru: "Посмотреть окна", en: "Look at the windows", uk: "Переглянути вікна", sk: "Pozrieť okná" }
    pub fn see_apps() { ru: "Посмотреть программы", en: "Look at the apps", uk: "Переглянути програми", sk: "Pozrieť programy" }
    pub fn see_projects() { ru: "Посмотреть проекты", en: "Look at the projects", uk: "Переглянути проєкти", sk: "Pozrieť projekty" }
    pub fn check_system() { ru: "Проверить систему", en: "Check the system", uk: "Перевірити систему", sk: "Skontrolovať systém" }
    pub fn open_app() { ru: "Открыть программу", en: "Open an app", uk: "Відкрити програму", sk: "Otvoriť program" }
    pub fn open_named(name: &str) { ru: "Открыть «{name}»", en: "Open «{name}»", uk: "Відкрити «{name}»", sk: "Otvoriť «{name}»" }
    pub fn open_folder() { ru: "Открыть папку", en: "Open a folder", uk: "Відкрити теку", sk: "Otvoriť priečinok" }
    pub fn open_folder_at(path: &str) { ru: "Открыть папку {path}", en: "Open folder {path}", uk: "Відкрити теку {path}", sk: "Otvoriť priečinok {path}" }
    pub fn click() { ru: "Нажать мышью", en: "Click", uk: "Натиснути мишею", sk: "Kliknúť myšou" }
    pub fn type_text() { ru: "Набрать текст", en: "Type text", uk: "Набрати текст", sk: "Napísať text" }
    pub fn press_keys() { ru: "Нажать клавиши", en: "Press keys", uk: "Натиснути клавіші", sk: "Stlačiť klávesy" }
    pub fn press(keys: &str) { ru: "Нажать {keys}", en: "Press {keys}", uk: "Натиснути {keys}", sk: "Stlačiť {keys}" }
    pub fn scroll() { ru: "Прокрутить", en: "Scroll", uk: "Прокрутити", sk: "Posunúť" }
    pub fn drag() { ru: "Перетащить", en: "Drag", uk: "Перетягнути", sk: "Presunúť" }
    pub fn pointer_move() { ru: "Подвести указатель", en: "Move the pointer", uk: "Підвести вказівник", sk: "Posunúť ukazovateľ" }
    pub fn wait_settled() {
        ru: "Подождать, пока экран успокоится",
        en: "Wait for the screen to settle",
        uk: "Зачекати, поки екран заспокоїться",
        sk: "Počkať, kým sa obrazovka upokojí",
    }
    pub fn say() { ru: "Сказать вслух", en: "Say aloud", uk: "Сказати вголос", sk: "Povedať nahlas" }
    pub fn restart_now() { ru: "Перезапустить NovaOS", en: "Restart NovaOS", uk: "Перезапустити NovaOS", sk: "Reštartovať NovaOS" }
    pub fn restart_cancel() {
        ru: "Отменить перезапуск NovaOS",
        en: "Cancel the NovaOS restart",
        uk: "Скасувати перезапуск NovaOS",
        sk: "Zrušiť reštart NovaOS",
    }
    pub fn restart_status() {
        ru: "Узнать о перезапуске NovaOS",
        en: "Ask about the NovaOS restart",
        uk: "Дізнатися про перезапуск NovaOS",
        sk: "Zistiť stav reštartu NovaOS",
    }
    pub fn restart_later() {
        ru: "Перезапустить NovaOS, когда агенты закончат",
        en: "Restart NovaOS when the agents are done",
        uk: "Перезапустити NovaOS, коли агенти закінчать",
        sk: "Reštartovať NovaOS, keď agenti skončia",
    }
    pub fn open_browser() { ru: "Открыть браузер", en: "Open the browser", uk: "Відкрити браузер", sk: "Otvoriť prehliadač" }
    pub fn read_page() { ru: "Прочитать страницу", en: "Read a page", uk: "Прочитати сторінку", sk: "Prečítať stránku" }
    pub fn study_window() { ru: "Изучить окно", en: "Study a window", uk: "Вивчити вікно", sk: "Preskúmať okno" }
}
