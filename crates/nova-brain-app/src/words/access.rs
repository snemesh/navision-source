// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's controls by name, as the accessibility tree reads them
//! (screen readers, and agents that press them by name).

nova_words::phrases! {
    pub fn new_session() { ru: "Новая сессия", en: "New session", uk: "Нова сесія", sk: "Nová relácia" }
    pub fn restore(title: &str) {
        ru: "Вернуть из архива: {title}",
        en: "Restore from the archive: {title}",
        uk: "Повернути з архіву: {title}",
        sk: "Vrátiť z archívu: {title}",
    }
    /// Closing a chat puts it in the archive: the menu and the row's × say so (#835).
    pub fn archive_chat() { ru: "Убрать в архив", en: "Move to the archive", uk: "Прибрати в архів", sk: "Presunúť do archívu" }
    pub fn dismiss_note() { ru: "Скрыть", en: "Dismiss", uk: "Сховати", sk: "Skryť" }
    pub fn reply() { ru: "Ответить", en: "Reply", uk: "Відповісти", sk: "Odpovedať" }
    pub fn interrupt() { ru: "Прервать", en: "Interrupt", uk: "Перервати", sk: "Prerušiť" }
    pub fn stop_agent() { ru: "Остановить агента", en: "Stop the agent", uk: "Зупинити агента", sk: "Zastaviť agenta" }
    pub fn let_rest() {
        ru: "Диспетчер следит за задачами: отпустить отдыхать",
        en: "The Dispatcher watches its tasks: let it rest",
        uk: "Диспетчер стежить за задачами: відпустити відпочити",
        sk: "Dispečer sleduje úlohy: nechať ho oddychovať",
    }
    pub fn wake_up() {
        ru: "Диспетчер отдыхает: следить за задачами",
        en: "The Dispatcher rests: watch the tasks",
        uk: "Диспетчер відпочиває: стежити за задачами",
        sk: "Dispečer oddychuje: sledovať úlohy",
    }
    pub fn send() { ru: "Отправить", en: "Send", uk: "Надіслати", sk: "Odoslať" }
    pub fn hint() { ru: "Подсказка", en: "Hint", uk: "Підказка", sk: "Tip" }
    pub fn copy_code() { ru: "Копировать код", en: "Copy the code", uk: "Копіювати код", sk: "Kopírovať kód" }
    pub fn link() { ru: "Ссылка", en: "Link", uk: "Посилання", sk: "Odkaz" }
    pub fn open_in_browser() { ru: "Открыть в браузере", en: "Open in the browser", uk: "Відкрити в браузері", sk: "Otvoriť v prehliadači" }
    pub fn model_servers() { ru: "Серверы моделей", en: "Model servers", uk: "Сервери моделей", sk: "Servery modelov" }
    pub fn close() { ru: "Закрыть", en: "Close", uk: "Закрити", sk: "Zavrieť" }
    pub fn add_agent() { ru: "Добавить агента", en: "Add an agent", uk: "Додати агента", sk: "Pridať agenta" }
    pub fn sudo_free() { ru: "Sudo без пароля", en: "Sudo without a password", uk: "Sudo без пароля", sk: "Sudo bez hesla" }
    pub fn edit(name: &str) { ru: "Изменить {name}", en: "Edit {name}", uk: "Змінити {name}", sk: "Upraviť {name}" }
    pub fn delete(name: &str) { ru: "Удалить {name}", en: "Delete {name}", uk: "Видалити {name}", sk: "Odstrániť {name}" }
    pub fn save() { ru: "Сохранить", en: "Save", uk: "Зберегти", sk: "Uložiť" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn check_connection() { ru: "Проверить подключение", en: "Check connection", uk: "Перевірити підключення", sk: "Overiť pripojenie" }
    pub fn check(name: &str) { ru: "Проверить {name}", en: "Check {name}", uk: "Перевірити {name}", sk: "Overiť {name}" }
    pub fn model_of(name: &str) { ru: "Модель {name}", en: "Model of {name}", uk: "Модель {name}", sk: "Model {name}" }
    pub fn assistant_settings() { ru: "Настройки Помощника", en: "Assistant settings", uk: "Налаштування Помічника", sk: "Nastavenia asistenta" }
    pub fn talk() { ru: "Говорить голосом", en: "Talk by voice", uk: "Говорити голосом", sk: "Hovoriť hlasom" }
    pub fn voice_settings() { ru: "Настройки голоса", en: "Voice settings", uk: "Налаштування голосу", sk: "Nastavenia hlasu" }
    pub fn got_it() { ru: "Понятно", en: "Got it", uk: "Зрозуміло", sk: "Rozumiem" }
    pub fn unattach() { ru: "Убрать файл", en: "Remove the file", uk: "Прибрати файл", sk: "Odobrať súbor" }
    pub fn attach() { ru: "Прикрепить файлы", en: "Attach files", uk: "Прикріпити файли", sk: "Priložiť súbory" }
    pub fn insert() { ru: "Вставить", en: "Insert", uk: "Вставити", sk: "Vložiť" }
    pub fn add() { ru: "Добавить", en: "Add", uk: "Додати", sk: "Pridať" }
    pub fn subagent_steps() { ru: "Шаги подагента", en: "The subagent's steps", uk: "Кроки підагента", sk: "Kroky podagenta" }
    pub fn more_shots() { ru: "Ещё снимки", en: "More shots", uk: "Ще знімки", sk: "Ďalšie snímky" }
    pub fn show_whole() { ru: "Показать целиком", en: "Show it whole", uk: "Показати повністю", sk: "Zobraziť celé" }
    pub fn model() { ru: "Модель", en: "Model", uk: "Модель", sk: "Model" }
    pub fn effort() { ru: "Усилие", en: "Effort", uk: "Зусилля", sk: "Úsilie" }
    pub fn mode() { ru: "Режим", en: "Mode", uk: "Режим", sk: "Režim" }
    pub fn permission_mode() { ru: "Режим разрешений", en: "Permission mode", uk: "Режим дозволів", sk: "Režim povolení" }
    pub fn chat_working() { ru: "в работе", en: "working", uk: "у роботі", sk: "v práci" }
    pub fn chat_waiting() { ru: "ждёт вашего ответа", en: "waiting for your answer", uk: "чекає на вашу відповідь", sk: "čaká na vašu odpoveď" }
    pub fn chat_done() { ru: "готово", en: "done", uk: "готово", sk: "hotovo" }
    pub fn chat_failed() { ru: "не получилось", en: "went wrong", uk: "не вдалося", sk: "nepodarilo sa" }
    pub fn chat_back() { ru: "вернулся из «Отложено»", en: "back from «Snoozed»", uk: "повернувся з «Відкладено»", sk: "vrátil sa z «Odložené»" }
    pub fn chat_resumes() {
        ru: "продолжит после лимита", en: "goes on after the limit", uk: "продовжить після ліміту", sk: "pokračuje po limite",
    }
    pub fn chat_folder() { ru: "Папка чата", en: "The chat's folder", uk: "Тека чату", sk: "Priečinok chatu" }
    pub fn repeat() { ru: "Повторять", en: "Repeat", uk: "Повторювати", sk: "Opakovať" }
    pub fn who() { ru: "Кто делает", en: "Who does it", uk: "Хто робить", sk: "Kto to robí" }
    pub fn agent_cli() { ru: "Агент (CLI)", en: "Agent (CLI)", uk: "Агент (CLI)", sk: "Agent (CLI)" }
    /// A chip of the composer: what it chooses and what is chosen.
    pub fn chip(what: &str, chosen: &str) { ru: "{what}: {chosen}", en: "{what}: {chosen}", uk: "{what}: {chosen}", sk: "{what}: {chosen}" }
    pub fn folder() { ru: "Папка", en: "Folder", uk: "Тека", sk: "Priečinok" }
    pub fn pick_folder() { ru: "Выбрать папку…", en: "Choose a folder…", uk: "Вибрати теку…", sk: "Vybrať priečinok…" }
    pub fn limit() { ru: "Лимит подписки", en: "Subscription limit", uk: "Ліміт підписки", sk: "Limit predplatného" }
    pub fn option() { ru: "Вариант", en: "Option", uk: "Варіант", sk: "Možnosť" }
    pub fn search() { ru: "Поиск чатов", en: "Search chats", uk: "Пошук чатів", sk: "Hľadať chaty" }
    pub fn to_bottom() { ru: "К последнему сообщению", en: "To the last message", uk: "До останнього повідомлення", sk: "K poslednej správe" }
    /// «Отменить» going on by itself after the limit.
    pub fn cancel_resume() { ru: "Отменить", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn retry() { ru: "Повторить", en: "Retry", uk: "Повторити", sk: "Zopakovať" }
    pub fn sidebar() { ru: "Боковая панель", en: "Sidebar", uk: "Бічна панель", sk: "Bočný panel" }
    pub fn terminal() { ru: "Терминал", en: "Terminal", uk: "Термінал", sk: "Terminál" }
    pub fn message() { ru: "Сообщение", en: "Message", uk: "Повідомлення", sk: "Správa" }
    pub fn tasks() { ru: "Задачи", en: "Tasks", uk: "Задачі", sk: "Úlohy" }
    pub fn dispatcher_tasks() { ru: "Задачи Диспетчера", en: "The Dispatcher's tasks", uk: "Задачі Диспетчера", sk: "Úlohy Dispečera" }
    pub fn history(title: &str) { ru: "История · {title}", en: "History · {title}", uk: "Історія · {title}", sk: "História · {title}" }
    pub fn project_archive() { ru: "Архив проектов", en: "Project archive", uk: "Архів проєктів", sk: "Archív projektov" }
    pub fn allow() { ru: "Разрешить", en: "Allow", uk: "Дозволити", sk: "Povoliť" }
    pub fn allow_session() { ru: "Для этой команды", en: "For this command", uk: "Для цієї команди", sk: "Pre tento príkaz" }
    pub fn deny() { ru: "Запретить", en: "Deny", uk: "Заборонити", sk: "Zakázať" }
}
