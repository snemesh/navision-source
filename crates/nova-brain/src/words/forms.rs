// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the forms of the window say: a server profile, a project, and the
//! roles a project gives its agents.

nova_words::phrases! {
    pub fn name() { ru: "Имя", en: "Name", uk: "Ім'я", sk: "Meno" }
    pub fn address() { ru: "Адрес", en: "Address", uk: "Адреса", sk: "Adresa" }
    pub fn model() { ru: "Модель", en: "Model", uk: "Модель", sk: "Model" }
    pub fn key() { ru: "Ключ", en: "Key", uk: "Ключ", sk: "Kľúč" }
    pub fn slots() { ru: "Задач сразу", en: "Tasks at once", uk: "Задач одразу", sk: "Úloh naraz" }
    pub fn window() { ru: "Окно модели", en: "Model window", uk: "Вікно моделі", sk: "Okno modelu" }
    pub fn window_hint() {
        ru: "Пусто — как скажет сервер; например 65536",
        en: "Empty: as the server says; for example 65536",
        uk: "Порожньо — як скаже сервер; наприклад 65536",
        sk: "Prázdne: ako povie server; napríklad 65536",
    }
    pub fn window_note() {
        ru: "Сколько токенов держит модель. Агент сжимает разговор заранее и оставляет место для ответа",
        en: "How many tokens the model holds. The agent compacts the conversation early and leaves room for the answer",
        uk: "Скільки токенів тримає модель. Агент стискає розмову заздалегідь і лишає місце для відповіді",
        sk: "Koľko tokenov model udrží. Agent zhustí rozhovor vopred a nechá miesto na odpoveď",
    }
    pub fn about() { ru: "Для Диспетчера", en: "For the Dispatcher", uk: "Для Диспетчера", sk: "Pre Dispečera" }
    pub fn name_hint() { ru: "Например, Мой сервер", en: "For example, My server", uk: "Наприклад, Мій сервер", sk: "Napríklad Môj server" }
    pub fn model_hint() {
        ru: "Модель сервера по умолчанию",
        en: "The server's default model",
        uk: "Модель сервера за замовчуванням",
        sk: "Predvolený model servera",
    }
    pub fn key_kept() {
        ru: "Пусто — ключ остаётся прежним",
        en: "Empty: the key stays as it was",
        uk: "Порожньо — ключ лишається тим самим",
        sk: "Prázdne: kľúč zostane ako bol",
    }
    pub fn key_hint() {
        ru: "Вставьте ключ как есть, без «Bearer» (⌘V)",
        en: "Paste the key as it is, without «Bearer» (⌘V)",
        uk: "Вставте ключ як є, без «Bearer» (⌘V)",
        sk: "Vložte kľúč tak, ako je, bez «Bearer» (⌘V)",
    }
    pub fn slots_hint() {
        ru: "Сколько задач сервер берёт сразу; пусто — без предела",
        en: "How many tasks the server takes at once; empty: no limit",
        uk: "Скільки задач сервер бере одразу; порожньо — без межі",
        sk: "Koľko úloh server berie naraz; prázdne: bez obmedzenia",
    }
    pub fn about_hint() {
        ru: "Например, бесплатно, медленнее, для фоновой работы",
        en: "For example: free, slower, for background work",
        uk: "Наприклад, безкоштовно, повільніше, для фонової роботи",
        sk: "Napríklad zadarmo, pomalší, na prácu na pozadí",
    }
    pub fn url_anthropic() {
        ru: "Адрес сервера без /v1, например http://localhost:8080",
        en: "The server's address without /v1, for example http://localhost:8080",
        uk: "Адреса сервера без /v1, наприклад http://localhost:8080",
        sk: "Adresa servera bez /v1, napríklad http://localhost:8080",
    }
    pub fn url_openai() {
        ru: "Адрес с /v1, например http://localhost:8000/v1",
        en: "The address with /v1, for example http://localhost:8000/v1",
        uk: "Адреса з /v1, наприклад http://localhost:8000/v1",
        sk: "Adresa s /v1, napríklad http://localhost:8000/v1",
    }
    pub fn key_note() {
        ru: "Хранится в связке ключей и больше не показывается. Серверу без ключа подойдёт любое слово.",
        en: "Kept in the keyring and never shown again. A server without a key takes any word.",
        uk: "Зберігається у в'язці ключів і більше не показується. Серверу без ключа підійде будь-яке слово.",
        sk: "Uloží sa do kľúčenky a už sa nezobrazí. Serveru bez kľúča stačí akékoľvek slovo.",
    }
    pub fn model_note() {
        ru: "Имя модели, как его знает сервер; «Проверить подключение» покажет список",
        en: "The model's name as the server knows it; «Check connection» shows the list",
        uk: "Ім'я моделі, як його знає сервер; «Перевірити підключення» покаже список",
        sk: "Meno modelu, ako ho pozná server; «Overiť pripojenie» ukáže zoznam",
    }
    pub fn slots_number() {
        ru: "«Задач сразу» — число, например 1",
        en: "«Tasks at once» is a number, for example 1",
        uk: "«Задач одразу» — число, наприклад 1",
        sk: "«Úloh naraz» je číslo, napríklad 1",
    }
    pub fn window_number() {
        ru: "«Окно модели» — число токенов от 4096, например 65536",
        en: "«Model window» is a number of tokens from 4096, for example 65536",
        uk: "«Вікно моделі» — число токенів від 4096, наприклад 65536",
        sk: "«Okno modelu» je počet tokenov od 4096, napríklad 65536",
    }
    pub fn enter_address() { ru: "Введите адрес сервера", en: "Enter the server's address", uk: "Введіть адресу сервера", sk: "Zadajte adresu servera" }
    pub fn enter_key() {
        ru: "Введите ключ сервера (серверу без ключа подойдёт любое слово)",
        en: "Enter the server's key (a server without a key takes any word)",
        uk: "Введіть ключ сервера (серверу без ключа підійде будь-яке слово)",
        sk: "Zadajte kľúč servera (serveru bez kľúča stačí akékoľvek slovo)",
    }
    pub fn saving() { ru: "Сохраняю…", en: "Saving…", uk: "Зберігаю…", sk: "Ukladám…" }
    pub fn profile_saved(name: &str) {
        ru: "Профиль «{name}» сохранён",
        en: "Profile «{name}» saved",
        uk: "Профіль «{name}» збережено",
        sk: "Profil «{name}» uložený",
    }
    pub fn profile_deleted(name: &str) {
        ru: "Профиль «{name}» удалён",
        en: "Profile «{name}» deleted",
        uk: "Профіль «{name}» видалено",
        sk: "Profil «{name}» odstránený",
    }
    pub fn checking() { ru: "Проверяю…", en: "Checking…", uk: "Перевіряю…", sk: "Overujem…" }
    pub fn unchecked() { ru: "Не проверить", en: "Cannot check", uk: "Не перевірити", sk: "Nedá sa overiť" }

    pub fn project_name() { ru: "Имя проекта", en: "Project name", uk: "Назва проєкту", sk: "Názov projektu" }
    pub fn instructions() { ru: "Инструкции", en: "Instructions", uk: "Інструкції", sk: "Pokyny" }
    pub fn on_archive_command() { ru: "Команда при архиве", en: "Command on archive", uk: "Команда під час архівації", sk: "Príkaz pri archivácii" }
    pub fn on_archive_hint() {
        ru: "Например, cargo clean — пусто, если ничего",
        en: "For example, cargo clean — empty for none",
        uk: "Наприклад, cargo clean — порожньо, якщо нічого",
        sk: "Napríklad cargo clean — prázdne, ak nič",
    }
    pub fn project_hint() { ru: "Например, Магазин", en: "For example, Shop", uk: "Наприклад, Магазин", sk: "Napríklad Obchod" }
    pub fn instructions_hint() {
        ru: "Что знать каждому агенту проекта: язык, правила, как проверять работу…",
        en: "What every agent of the project should know: the language, the rules, how to check the work…",
        uk: "Що знати кожному агентові проєкту: мова, правила, як перевіряти роботу…",
        sk: "Čo má vedieť každý agent projektu: jazyk, pravidlá, ako overiť prácu…",
    }
    pub fn name_the_project() { ru: "Дайте проекту имя", en: "Give the project a name", uk: "Дайте проєкту назву", sk: "Pomenujte projekt" }
    pub fn add_folder() {
        ru: "Добавьте папку проекта: в главной работают Диспетчер и задачи",
        en: "Add the project's folder: the Dispatcher and the tasks work in the main one",
        uk: "Додайте теку проєкту: у головній працюють Диспетчер і задачі",
        sk: "Pridajte priečinok projektu: v hlavnom pracujú Dispečer a úlohy",
    }
    pub fn project_gone() { ru: "Этого проекта уже нет", en: "This project is gone", uk: "Цього проєкту вже немає", sk: "Tento projekt už neexistuje" }
    pub fn projects_unread() {
        ru: "Не удалось прочитать проекты",
        en: "Could not read the projects",
        uk: "Не вдалося прочитати проєкти",
        sk: "Projekty sa nepodarilo načítať",
    }
    pub fn project_unsaved() { ru: "Проект не сохранён", en: "The project is not saved", uk: "Проєкт не збережено", sk: "Projekt sa neuložil" }
    pub fn project_undeleted() { ru: "Проект не удалён", en: "The project is not deleted", uk: "Проєкт не видалено", sk: "Projekt sa neodstránil" }
    pub fn service_too_old(what: &str) {
        ru: "{what}: служба помощника старше окна и не знает проектов — перезапустите её",
        en: "{what}: the assistant service is older than the window and knows no projects; restart it",
        uk: "{what}: служба помічника старша за вікно й не знає проєктів — перезапустіть її",
        sk: "{what}: služba asistenta je staršia ako okno a nepozná projekty; reštartujte ju",
    }
    pub fn reading_project() { ru: "Читаю проект…", en: "Reading the project…", uk: "Читаю проєкт…", sk: "Čítam projekt…" }

    pub fn as_in_settings() { ru: "Как в Настройках", en: "As in Settings", uk: "Як у Налаштуваннях", sk: "Ako v Nastaveniach" }
    pub fn rules_only() { ru: "Только правила", en: "Rules only", uk: "Лише правила", sk: "Len pravidlá" }
    pub fn fast() { ru: "Быстрая", en: "Fast", uk: "Швидка", sk: "Rýchly" }
    pub fn agent() { ru: "Агент", en: "Agent", uk: "Агент", sk: "Agent" }
    pub fn effort() { ru: "Усилие", en: "Effort", uk: "Зусилля", sk: "Úsilie" }
    pub fn dispatcher_about() { ru: "с ним вы говорите", en: "the one you talk to", uk: "з ним ви говорите", sk: "s ním hovoríte" }
    pub fn tasks() { ru: "Задачи", en: "Tasks", uk: "Задачі", sk: "Úlohy" }
    pub fn tasks_about() {
        ru: "сессии, которые ставит Диспетчер",
        en: "sessions the Dispatcher starts",
        uk: "сесії, які ставить Диспетчер",
        sk: "relácie, ktoré spúšťa Dispečer",
    }
    pub fn subtasks() { ru: "Подзадачи", en: "Subtasks", uk: "Підзадачі", sk: "Podúlohy" }
    pub fn subtasks_about() { ru: "подагенты задач", en: "the tasks' subagents", uk: "підагенти задач", sk: "podagenti úloh" }
    pub fn guard() { ru: "Охрана", en: "Guard", uk: "Охорона", sk: "Stráž" }
    pub fn guard_about() { ru: "проверяет изменения задач", en: "checks the tasks' changes", uk: "перевіряє зміни задач", sk: "kontroluje zmeny úloh" }
    pub fn as_cli() { ru: "Как у CLI", en: "As the CLI has it", uk: "Як у CLI", sk: "Ako v CLI" }
    pub fn profile_model() { ru: "Модель профиля", en: "The profile's model", uk: "Модель профілю", sk: "Model profilu" }
    pub fn as_on_server() { ru: "Как на сервере", en: "As on the server", uk: "Як на сервері", sk: "Ako na serveri" }
    pub fn subscription_n(cli: &str, n: u32) {
        ru: "{cli} · подписка {n}",
        en: "{cli} · subscription {n}",
        uk: "{cli} · підписка {n}",
        sk: "{cli} · predplatné {n}",
    }
    pub fn missing_server() { ru: "Профиль недоступен", en: "Profile unavailable", uk: "Профіль недоступний", sk: "Profil je nedostupný" }
    pub fn no_project_review() {
        ru: "Этот CLI не поддерживает проверку изменений проекта",
        en: "This CLI does not support project change reviews",
        uk: "Цей CLI не підтримує перевірку змін проєкту",
        sk: "Toto CLI nepodporuje kontrolu zmien projektu",
    }
    pub fn subagents_on_task_login() {
        ru: "подагенты идут на входе задачи",
        en: "subagents run on the task's login",
        uk: "підагенти працюють на вході задачі",
        sk: "podagenti bežia na prihlásení úlohy",
    }
    pub fn signed_out(agent: &str) { ru: "{agent} — не вошли", en: "{agent}: not signed in", uk: "{agent} — не ввійшли", sk: "{agent}: neprihlásený" }
    pub fn subtasks_apart(sub: &str, tasks: &str) {
        ru: "Подзадачи на {sub} не работают с задачами на {tasks}: подагенты живут внутри CLI задачи, и задача возьмёт своих. \
             Выберите для подзадач агента задач.",
        en: "Subtasks on {sub} do not work with tasks on {tasks}: subagents live inside the task's CLI, and the task takes its own. \
             Choose the tasks' agent for the subtasks.",
        uk: "Підзадачі на {sub} не працюють із задачами на {tasks}: підагенти живуть усередині CLI задачі, і задача візьме своїх. \
             Виберіть для підзадач агента задач.",
        sk: "Podúlohy na {sub} nefungujú s úlohami na {tasks}: podagenti žijú vnútri CLI úlohy a úloha si vezme vlastných. \
             Vyberte pre podúlohy agenta úloh.",
    }
    pub fn subtasks_note() {
        ru: "Подагенты живут внутри CLI задачи: роль действует, когда её агент тот же, что у задач.",
        en: "Subagents live inside the task's CLI: the role works when its agent is the tasks' one.",
        uk: "Підагенти живуть усередині CLI задачі: роль діє, коли її агент той самий, що в задач.",
        sk: "Podagenti žijú vnútri CLI úlohy: rola platí, keď je jej agent ten istý ako pri úlohách.",
    }
    /// A chat pressed while a form holds changes not saved: the page stays.
    pub fn unsaved() {
        ru: "Есть несохранённые изменения: сохраните или отмените их",
        en: "There are unsaved changes: save or cancel them",
        uk: "Є незбережені зміни: збережіть або скасуйте їх",
        sk: "Sú tu neuložené zmeny: uložte ich alebo ich zrušte",
    }
}
