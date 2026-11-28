// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the pages over the chat say: the model servers and the tasks.

nova_words::phrases! {
    pub fn about_servers() {
        ru: "Свой сервер моделей вместо подписки (локальная машина, Ollama, OpenRouter): Помощник запускает тот же CLI с вашим адресом и ключом, \
             Диспетчер отдаёт ему задачи, повторяющиеся задачи идут на нём сами. Anthropic-совместимый сервер работает через Claude Code, OpenAI-совместимый \
             — через Codex. Выбирается в чате внизу справа, «Кто делает».",
        en: "Your own model server instead of a subscription (this machine, Ollama, OpenRouter): Assistant runs the same CLI with your address and \
             key, the Dispatcher gives it tasks, repeating tasks run on it by themselves. An Anthropic-compatible server works through Claude Code, an \
             OpenAI-compatible one through Codex. Choose it in the chat, bottom right, «Who does it».",
        uk: "Свій сервер моделей замість підписки (локальна машина, Ollama, OpenRouter): Помічник запускає той самий CLI з вашою адресою й ключем, \
             Диспетчер віддає йому задачі, повторювані задачі йдуть на ньому самі. Anthropic-сумісний сервер працює через Claude Code, OpenAI-сумісний — \
             через Codex. Вибирається в чаті внизу праворуч, «Хто робить».",
        sk: "Vlastný server modelov namiesto predplatného (tento počítač, Ollama, OpenRouter): asistent spúšťa ten istý CLI s vašou adresou a kľúčom, \
             Dispečer mu dáva úlohy, opakované úlohy na ňom bežia samy. Server kompatibilný s Anthropic beží cez Claude Code, kompatibilný s OpenAI cez \
             Codex. Vyberá sa v chate vpravo dole, «Kto to robí».",
    }
    pub fn model_servers() { ru: "Серверы моделей", en: "Model servers", uk: "Сервери моделей", sk: "Servery modelov" }
    pub fn done() { ru: "Готово", en: "Done", uk: "Готово", sk: "Hotovo" }
    pub fn assistant_settings() { ru: "Настройки Помощника", en: "Assistant settings", uk: "Налаштування Помічника", sk: "Nastavenia asistenta" }
    pub fn no_servers() {
        ru: "Своих серверов пока нет.",
        en: "No servers of your own yet.",
        uk: "Своїх серверів поки немає.",
        sk: "Zatiaľ nemáte vlastné servery.",
    }
    pub fn delete() { ru: "Удалить", en: "Delete", uk: "Видалити", sk: "Odstrániť" }
    pub fn edit() { ru: "Изменить", en: "Edit", uk: "Змінити", sk: "Upraviť" }
    pub fn check() { ru: "Проверить", en: "Check", uk: "Перевірити", sk: "Overiť" }
    pub fn default_model() { ru: "модель по умолчанию", en: "the default model", uk: "модель за замовчуванням", sk: "predvolený model" }
    pub fn slots(n: u32) { ru: " · задач сразу: {n}", en: " · tasks at once: {n}", uk: " · задач одразу: {n}", sk: " · úloh naraz: {n}" }
    pub fn add_server() { ru: "Добавить сервер", en: "Add a server", uk: "Додати сервер", sk: "Pridať server" }
    pub fn key_saved(n: usize) {
        ru: "Сохранён ключ из {n} знаков; пусто — останется он.",
        en: "A key of {n} characters is saved; leave empty to keep it.",
        uk: "Збережено ключ з {n} знаків; порожньо — лишиться він.",
        sk: "Uložený kľúč má {n} znakov; prázdne ho ponechá.",
    }
    pub fn no_key() { ru: "Ключа нет: введите его.", en: "There is no key: enter it.", uk: "Ключа немає: введіть його.", sk: "Kľúč chýba: zadajte ho." }
    pub fn keyring_silent(err: &dyn std::fmt::Display) {
        ru: "Связка ключей не ответила: {err}",
        en: "The keyring did not answer: {err}",
        uk: "В'язка ключів не відповіла: {err}",
        sk: "Kľúčenka neodpovedala: {err}",
    }
    pub fn checking() { ru: "Проверяю подключение…", en: "Checking the connection…", uk: "Перевіряю підключення…", sk: "Overujem pripojenie…" }
    pub fn server_said(said: &str) {
        ru: "Ответ сервера: {said}",
        en: "The server said: {said}",
        uk: "Відповідь сервера: {said}",
        sk: "Server odpovedal: {said}",
    }
    pub fn server_named(name: &str) { ru: "Сервер «{name}»", en: "Server «{name}»", uk: "Сервер «{name}»", sk: "Server «{name}»" }
    pub fn new_server() { ru: "Новый сервер", en: "New server", uk: "Новий сервер", sk: "Nový server" }
    pub fn kind() { ru: "Тип", en: "Type", uk: "Тип", sk: "Typ" }
    pub fn save() { ru: "Сохранить", en: "Save", uk: "Зберегти", sk: "Uložiť" }
    pub fn check_connection() { ru: "Проверить подключение", en: "Check connection", uk: "Перевірити підключення", sk: "Overiť pripojenie" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn about_tasks() {
        ru: "Вся работа агентов: задачи Диспетчера и ваши чаты, на подписке или своём сервере. Что ждёт вас, что в работе, что закончилось ошибкой, что \
             готово и что в архиве.",
        en: "All the agents' work: the Dispatcher's tasks and your chats, on a subscription or your own server. What waits for you, what is working, what \
             failed, what is done and what is archived.",
        uk: "Уся робота агентів: задачі Диспетчера й ваші чати, на підписці або своєму сервері. Що чекає на вас, що в роботі, що завершилося помилкою, що \
             готово і що в архіві.",
        sk: "Všetka práca agentov: úlohy Dispečera a vaše chaty, na predplatnom alebo vlastnom serveri. Čo čaká na vás, čo beží, čo skončilo chybou, čo je \
             hotové a čo je v archíve.",
    }
    pub fn tasks() { ru: "Задачи", en: "Tasks", uk: "Задачі", sk: "Úlohy" }
    pub fn no_work() {
        ru: "Работы пока нет. Скажите Диспетчеру, что сделать, или начните чат.",
        en: "No work yet. Tell the Dispatcher what to do, or start a chat.",
        uk: "Роботи поки немає. Скажіть Диспетчеру, що зробити, або почніть чат.",
        sk: "Zatiaľ žiadna práca. Povedzte Dispečerovi, čo urobiť, alebo začnite chat.",
    }
    pub fn none_in_group() {
        ru: "В этой группе сейчас пусто. Выберите «Все» или другую группу выше.",
        en: "Nothing in this group now. Choose «All» or another group above.",
        uk: "У цій групі зараз порожньо. Виберіть «Усі» або іншу групу вище.",
        sk: "V tejto skupine teraz nič nie je. Vyberte «Všetky» alebo inú skupinu vyššie.",
    }
    pub fn open_talk() { ru: "Открыть разговор", en: "Open the conversation", uk: "Відкрити розмову", sk: "Otvoriť rozhovor" }
    pub fn start_dispatcher() { ru: "Запустить Диспетчера", en: "Start the Dispatcher", uk: "Запустити Диспетчера", sk: "Spustiť Dispečera" }
    pub fn dispatcher_about() {
        ru: "Говорите с ним голосом или текстом: он ставит задачи и рассказывает, как они идут.",
        en: "Talk to it by voice or text: it starts tasks and tells how they go.",
        uk: "Говоріть з ним голосом або текстом: він ставить задачі й розповідає, як вони йдуть.",
        sk: "Hovorte s ním hlasom alebo textom: spúšťa úlohy a hovorí, ako idú.",
    }
    pub fn no_dispatcher() {
        ru: "Диспетчера ещё нет: запустите его, и он будет раздавать задачи.",
        en: "There is no Dispatcher yet: start it, and it will hand out tasks.",
        uk: "Диспетчера ще немає: запустіть його, і він роздаватиме задачі.",
        sk: "Dispečer ešte nie je: spustite ho a bude rozdávať úlohy.",
    }
    pub fn give_task() { ru: "Дать задачу Диспетчеру…", en: "Give the Dispatcher a task…", uk: "Дати задачу Диспетчеру…", sk: "Dať úlohu Dispečerovi…" }
    pub fn all(total: usize) { ru: "Все · {total}", en: "All · {total}", uk: "Усі · {total}", sk: "Všetky · {total}" }
    pub fn refuse() { ru: "Отказать", en: "Refuse", uk: "Відмовити", sk: "Odmietnuť" }
    pub fn allow() { ru: "Разрешить", en: "Allow", uk: "Дозволити", sk: "Povoliť" }
    pub fn open() { ru: "Открыть", en: "Open", uk: "Відкрити", sk: "Otvoriť" }
    pub fn stop() { ru: "Остановить", en: "Stop", uk: "Зупинити", sk: "Zastaviť" }
    pub fn archive() { ru: "В архив", en: "Archive", uk: "В архів", sk: "Do archívu" }
    pub fn reopen() { ru: "Вернуть", en: "Restore", uk: "Повернути", sk: "Vrátiť" }
    pub fn new_task() { ru: "Новая задача", en: "New task", uk: "Нова задача", sk: "Nová úloha" }
    pub fn archived_line() {
        ru: "в архиве — можно вернуть в список",
        en: "archived: can go back to the list",
        uk: "в архіві — можна повернути до списку",
        sk: "v archíve: dá sa vrátiť do zoznamu",
    }
    pub fn repeat_paused() { ru: "повтор на паузе", en: "repeat paused", uk: "повтор на паузі", sk: "opakovanie pozastavené" }
    pub fn open_task(title: &str) {
        ru: "Открыть задачу «{title}»",
        en: "Open the task «{title}»",
        uk: "Відкрити задачу «{title}»",
        sk: "Otvoriť úlohu «{title}»",
    }
    pub fn refuse_task(title: &str) {
        ru: "Отказать задаче «{title}»",
        en: "Refuse the task «{title}»",
        uk: "Відмовити задачі «{title}»",
        sk: "Odmietnuť úlohu «{title}»",
    }
    pub fn allow_task(title: &str) {
        ru: "Разрешить задаче «{title}»",
        en: "Allow the task «{title}»",
        uk: "Дозволити задачі «{title}»",
        sk: "Povoliť úlohe «{title}»",
    }
    pub fn stop_task(title: &str) {
        ru: "Остановить задачу «{title}»",
        en: "Stop the task «{title}»",
        uk: "Зупинити задачу «{title}»",
        sk: "Zastaviť úlohu «{title}»",
    }
    pub fn archive_task(title: &str) {
        ru: "Задачу «{title}» в архив",
        en: "Archive the task «{title}»",
        uk: "Задачу «{title}» в архів",
        sk: "Úlohu «{title}» do archívu",
    }
    pub fn reopen_task(title: &str) {
        ru: "Вернуть задачу «{title}» из архива",
        en: "Restore the task «{title}» from the archive",
        uk: "Повернути задачу «{title}» з архіву",
        sk: "Vrátiť úlohu «{title}» z archívu",
    }
    pub fn all_tasks() { ru: "Все задачи", en: "All tasks", uk: "Усі задачі", sk: "Všetky úlohy" }
}
