// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window's chrome says: the composer and its chips, the
//! header, the sidebar, menus, tips, panes and the pictures in a reply.

nova_words::phrases! {
    pub fn choose() { ru: "Выбрать", en: "Choose", uk: "Вибрати", sk: "Vybrať" }
    pub fn attach() { ru: "Прикрепить", en: "Attach", uk: "Прикріпити", sk: "Priložiť" }
    pub fn svg_too_big(kb: usize) {
        ru: "{kb} КБ: слишком большая картинка",
        en: "{kb} KB: the picture is too big",
        uk: "{kb} КБ: завелика картинка",
        sk: "{kb} KB: obrázok je príliš veľký",
    }
    pub fn empty_picture() { ru: "пустая картинка", en: "an empty picture", uk: "порожня картинка", sk: "prázdny obrázok" }
    pub fn no_pixmap() { ru: "не выделить картинку", en: "cannot allocate the picture", uk: "не виділити картинку", sk: "obrázok sa nedá vytvoriť" }
    pub fn file_too_big(mb: u64) {
        ru: "{mb} МБ: слишком большой файл",
        en: "{mb} MB: the file is too big",
        uk: "{mb} МБ: завеликий файл",
        sk: "{mb} MB: súbor je príliš veľký",
    }
    pub fn and_more(name: &str, n: usize) { ru: "{name} и ещё {n}", en: "{name} and {n} more", uk: "{name} і ще {n}", sk: "{name} a ďalšie {n}" }
    pub fn drop_to_attach() { ru: "Отпустите, чтобы приложить", en: "Let go to attach", uk: "Відпустіть, щоб прикріпити", sk: "Pustite, aby ste priložili" }
    pub fn who_does(who: &str) { ru: "Кто делает: {who}", en: "Who does it: {who}", uk: "Хто робить: {who}", sk: "Kto to robí: {who}" }
    pub fn tip_who() {
        ru: "Агент (CLI), который ведёт чат: Claude Code, Codex или свой агент",
        en: "The agent (CLI) running the chat: Claude Code, Codex or your own agent",
        uk: "Агент (CLI), що веде чат: Claude Code, Codex або свій агент",
        sk: "Agent (CLI), ktorý vedie chat: Claude Code, Codex alebo vlastný agent",
    }
    /// The model chip's tooltip when the CLI told the model it runs.
    pub fn tip_model_known(name: &str, id: &str, effort: &str) {
        ru: "Модель: {name} ({id}) · усилие: {effort}. Нажмите, чтобы сменить",
        en: "Model: {name} ({id}) · effort: {effort}. Click to change",
        uk: "Модель: {name} ({id}) · зусилля: {effort}. Натисніть, щоб змінити",
        sk: "Model: {name} ({id}) · úsilie: {effort}. Kliknite pre zmenu",
    }
    /// …when only an alias is chosen («opus»): its CLI picks the version.
    pub fn tip_model_alias(name: &str, cli: &str, effort: &str) {
        ru: "Модель: {name} — последняя версия, которую выбирает {cli} · усилие: {effort}. Нажмите, чтобы сменить",
        en: "Model: {name}, the latest version {cli} picks · effort: {effort}. Click to change",
        uk: "Модель: {name} — остання версія, яку вибирає {cli} · зусилля: {effort}. Натисніть, щоб змінити",
        sk: "Model: {name}, najnovšia verzia, ktorú vyberá {cli} · úsilie: {effort}. Kliknite pre zmenu",
    }
    /// …when nothing is chosen: the CLI's own model.
    pub fn tip_model_default(cli: &str, effort: &str) {
        ru: "Модель по умолчанию — её выбирает {cli} · усилие: {effort}. Нажмите, чтобы сменить",
        en: "The default model, the one {cli} picks · effort: {effort}. Click to change",
        uk: "Модель за замовчуванням — її вибирає {cli} · зусилля: {effort}. Натисніть, щоб змінити",
        sk: "Predvolený model, ktorý vyberá {cli} · úsilie: {effort}. Kliknite pre zmenu",
    }
    /// …on an LLM profile: its server's model.
    pub fn tip_model_profile(name: &str) {
        ru: "Модель: {name} — её задаёт профиль сервера моделей",
        en: "Model: {name}, set by the model server's profile",
        uk: "Модель: {name} — її задає профіль сервера моделей",
        sk: "Model: {name}, nastavuje ho profil servera modelov",
    }
    /// The effort in the model's tooltip when Settings choose it…
    pub fn effort_settings(level: &str) {
        ru: "{level}, как в Настройках", en: "{level}, as in Settings", uk: "{level}, як у Налаштуваннях", sk: "{level}, ako v Nastaveniach",
    }
    /// …and when nothing does: the CLI's own.
    pub fn effort_cli(cli: &str) { ru: "по умолчанию {cli}", en: "{cli}'s default", uk: "за замовчуванням {cli}", sk: "predvolené v {cli}" }
    /// The context ring's tooltip.
    pub fn tip_context(percent: &str, used: &str, window: &str, compact: &str) {
        ru: "Контекст чата: занято {percent}% — {used} из {window} токенов. Ближе к 100% агент сожмёт переписку. Нажмите — подробнее и «{compact}»",
        en: "The chat's context: {percent}% full, {used} of {window} tokens. Near 100% the agent compacts the conversation. \
            Click for more and «{compact}»",
        uk: "Контекст чату: зайнято {percent}% — {used} з {window} токенів. Ближче до 100% агент стисне листування. \
            Натисніть — докладніше і «{compact}»",
        sk: "Kontext chatu: obsadené {percent} %, {used} z {window} tokenov. Blízko 100 % agent zhrnie konverzáciu. \
            Kliknite pre podrobnosti a «{compact}»",
    }
    pub fn worktree() { ru: "Рабочее дерево", en: "Worktree", uk: "Робоче дерево", sk: "Pracovný strom" }
    pub fn home_folder() { ru: "Домашняя папка", en: "Home folder", uk: "Домашня тека", sk: "Domovský priečinok" }
    pub fn finding_files() {
        ru: "Ищу файлы в папке чата…",
        en: "Looking for files in the chat's folder…",
        uk: "Шукаю файли в теці чату…",
        sk: "Hľadám súbory v priečinku chatu…",
    }
    pub fn composer_open() {
        ru: "Напишите задачу или ответ…",
        en: "Write a task or an answer…",
        uk: "Напишіть задачу або відповідь…",
        sk: "Napíšte úlohu alebo odpoveď…",
    }
    pub fn composer_new() {
        ru: "Поставьте задачу: код, сервер, программы…",
        en: "Give a task: code, a server, apps…",
        uk: "Поставте задачу: код, сервер, програми…",
        sk: "Zadajte úlohu: kód, server, programy…",
    }
    pub fn new_file() { ru: "Новый файл", en: "New file", uk: "Новий файл", sk: "Nový súbor" }
    pub fn delete() { ru: "Удалить", en: "Delete", uk: "Видалити", sk: "Odstrániť" }
    pub fn write() { ru: "Записать", en: "Write", uk: "Записати", sk: "Zapísať" }
    pub fn edit() { ru: "Изменить", en: "Edit", uk: "Змінити", sk: "Upraviť" }
    pub fn collapse() { ru: "Свернуть", en: "Collapse", uk: "Згорнути", sk: "Zbaliť" }
    pub fn show_all(lines: &str) {
        ru: "Показать всё · ещё {lines}",
        en: "Show all · {lines} more",
        uk: "Показати все · ще {lines}",
        sk: "Zobraziť všetko · ďalšie {lines}",
    }
    pub fn watches() { ru: "Следит за задачами", en: "Watching the tasks", uk: "Стежить за задачами", sk: "Sleduje úlohy" }
    pub fn rests() { ru: "Отдыхает", en: "Resting", uk: "Відпочиває", sk: "Oddychuje" }
    pub fn stop_esc() { ru: "Остановить · Esc", en: "Stop · Esc", uk: "Зупинити · Esc", sk: "Zastaviť · Esc" }
    pub fn limit(provider: &str, percent: &str, window: &str) {
        ru: "Лимит подписки {provider}: израсходовано {percent}% · окно: {window}",
        en: "{provider} subscription limit: {percent}% used · window: {window}",
        uk: "Ліміт підписки {provider}: витрачено {percent}% · вікно: {window}",
        sk: "Limit predplatného {provider}: minuté {percent} % · okno: {window}",
    }
    pub fn who_limit(provider: &str, who: &str, percent: &str, window: &str) {
        ru: "Лимит подписки {provider} (аккаунт {who}): израсходовано {percent}% · окно: {window}",
        en: "{provider} subscription limit (account {who}): {percent}% used · window: {window}",
        uk: "Ліміт підписки {provider} (акаунт {who}): витрачено {percent}% · вікно: {window}",
        sk: "Limit predplatného {provider} (účet {who}): minuté {percent} % · okno: {window}",
    }
    /// After the limit's words: when its window starts over («в 18:40»).
    pub fn limit_resets(when: &str) { ru: "обнулится {when}", en: "resets {when}", uk: "обнулиться {when}", sk: "vynuluje sa {when}" }
    pub fn app_name() { ru: "Помощник", en: "Assistant", uk: "Помічник", sk: "Asistent" }
    pub fn composer_keys() {
        ru: "/ — команды  ·  @ — чаты, проекты и файлы",
        en: "/: commands  ·  @: chats, projects and files",
        uk: "/ — команди  ·  @ — чати, проєкти й файли",
        sk: "/: príkazy  ·  @: chaty, projekty a súbory",
    }
    pub fn plan(done: u32, total: u32) { ru: "План · {done}/{total}", en: "Plan · {done}/{total}", uk: "План · {done}/{total}", sk: "Plán · {done}/{total}" }
    pub fn tip_talk_end() {
        ru: "Завершить разговор голосом · ⌘⇧R",
        en: "End the voice talk · ⌘⇧R",
        uk: "Завершити розмову голосом · ⌘⇧R",
        sk: "Ukončiť rozhovor hlasom · ⌘⇧R",
    }
    pub fn tip_mic_on() {
        ru: "Включить микрофон: я снова слушаю · или скажите «включи микрофон»",
        en: "Unmute: I listen again · or say «unmute»",
        uk: "Увімкнути мікрофон: я знову слухаю · або скажіть «увімкни мікрофон»",
        sk: "Zapnúť mikrofón: znova počúvam · alebo povedzte «zapni mikrofón»",
    }
    pub fn tip_talk() { ru: "Говорить голосом · ⌘⇧R", en: "Talk by voice · ⌘⇧R", uk: "Говорити голосом · ⌘⇧R", sk: "Hovoriť hlasom · ⌘⇧R" }
    pub fn tip_send() { ru: "Отправить · Enter", en: "Send · Enter", uk: "Надіслати · Enter", sk: "Odoslať · Enter" }
    pub fn tip_stop() { ru: "Остановить агента · Esc", en: "Stop the agent · Esc", uk: "Зупинити агента · Esc", sk: "Zastaviť agenta · Esc" }
    pub fn copied() { ru: "Скопировано", en: "Copied", uk: "Скопійовано", sk: "Skopírované" }
    pub fn copy() { ru: "Копировать", en: "Copy", uk: "Копіювати", sk: "Kopírovať" }
    pub fn cut() { ru: "Вырезать", en: "Cut", uk: "Вирізати", sk: "Vystrihnúť" }
    pub fn paste() { ru: "Вставить", en: "Paste", uk: "Вставити", sk: "Prilepiť" }
    pub fn select_all() { ru: "Выделить всё", en: "Select All", uk: "Виділити все", sk: "Vybrať všetko" }
    pub fn table() { ru: "таблица", en: "table", uk: "таблиця", sk: "tabuľka" }
    pub fn code() { ru: "Код", en: "Code", uk: "Код", sk: "Kód" }
    pub fn picture() { ru: "Картинка", en: "Picture", uk: "Картинка", sk: "Obrázok" }
    pub fn open() { ru: "Открыть", en: "Open", uk: "Відкрити", sk: "Otvoriť" }
    pub fn preview() { ru: "Предпросмотр", en: "Preview", uk: "Попередній перегляд", sk: "Náhľad" }
    pub fn not_drawn(err: &str) {
        ru: "Картинка не рисуется: {err}",
        en: "The picture does not draw: {err}",
        uk: "Картинка не малюється: {err}",
        sk: "Obrázok sa nevykresľuje: {err}",
    }
    pub fn drawing() { ru: "Рисую…", en: "Drawing…", uk: "Малюю…", sk: "Kreslím…" }
    pub fn not_opened(path: &str) {
        ru: "Картинка не открылась: {path}",
        en: "The picture did not open: {path}",
        uk: "Картинка не відкрилася: {path}",
        sk: "Obrázok sa neotvoril: {path}",
    }
    pub fn attach_files() { ru: "Прикрепить файлы или фото", en: "Attach files or photos", uk: "Прикріпити файли або фото", sk: "Priložiť súbory alebo fotky" }
    pub fn commands() { ru: "Команды", en: "Commands", uk: "Команди", sk: "Príkazy" }
    pub fn chat_file() { ru: "Файл из папки чата", en: "A file of the chat's folder", uk: "Файл із теки чату", sk: "Súbor z priečinka chatu" }
    pub fn recent() { ru: "Недавние", en: "Recent", uk: "Нещодавні", sk: "Nedávne" }
    pub fn computer() { ru: "Компьютер", en: "Computer", uk: "Комп'ютер", sk: "Počítač" }
    pub fn host_projects() { ru: "Проекты на нём", en: "Projects there", uk: "Проєкти на ньому", sk: "Projekty na ňom" }
    pub fn this_computer() { ru: "Этот компьютер", en: "This computer", uk: "Цей комп'ютер", sk: "Tento počítač" }
    pub fn from_next_answer() {
        ru: "Только этот чат, со следующего ответа или запуска.",
        en: "This chat only, from the next answer or run.",
        uk: "Лише цей чат, з наступної відповіді або запуску.",
        sk: "Len tento chat, od ďalšej odpovede alebo spustenia.",
    }
    pub fn this_chat_only() { ru: "Только для этой беседы.", en: "For this conversation only.", uk: "Лише для цієї розмови.", sk: "Len pre tento rozhovor." }
    pub fn model_servers_more() { ru: "Серверы моделей…", en: "Model servers…", uk: "Сервери моделей…", sk: "Servery modelov…" }
    pub fn servers_sub() { ru: "Добавить, ключ, проверить", en: "Add, key, check", uk: "Додати, ключ, перевірити", sk: "Pridať, kľúč, overiť" }
    pub fn pane() { ru: "Панель", en: "Pane", uk: "Панель", sk: "Panel" }
    pub fn close_named(name: &str) { ru: "Закрыть «{name}»", en: "Close «{name}»", uk: "Закрити «{name}»", sk: "Zavrieť «{name}»" }
    pub fn new_terminal() { ru: "Новый терминал", en: "New terminal", uk: "Новий термінал", sk: "Nový terminál" }
    pub fn narrow_terminal() { ru: "Свернуть терминал", en: "Narrow the terminal", uk: "Згорнути термінал", sk: "Zúžiť terminál" }
    pub fn widen_terminal() { ru: "Развернуть терминал", en: "Widen the terminal", uk: "Розгорнути термінал", sk: "Rozšíriť terminál" }
    pub fn opening_terminal() { ru: "Открываю терминал…", en: "Opening a terminal…", uk: "Відкриваю термінал…", sk: "Otváram terminál…" }
    pub fn no_terminals() { ru: "Нет терминалов", en: "No terminals", uk: "Немає терміналів", sk: "Žiadne terminály" }
    pub fn sign_in() { ru: "Войти", en: "Sign in", uk: "Увійти", sk: "Prihlásiť sa" }
    pub fn signed_out_note(cli: &str) {
        ru: "{cli}: не выполнен вход в подписку — сообщения не уйдут, пока не войдёте",
        en: "{cli}: not signed in to the subscription, messages will not go until you sign in",
        uk: "{cli}: вхід у підписку не виконано — повідомлення не підуть, доки не увійдете",
        sk: "{cli}: nie ste prihlásený do predplatného, správy neodídu, kým sa neprihlásite",
    }
    pub fn read_only_note() {
        ru: "Папки этой сессии больше нет: её можно читать, но не продолжить",
        en: "This session's folder is gone: you can read it, but not continue it",
        uk: "Теки цієї сесії більше немає: її можна читати, але не продовжити",
        sk: "Priečinok tejto relácie už neexistuje: možno ju čítať, ale nie pokračovať",
    }
    pub fn read_only_new() { ru: "Новый чат", en: "New chat", uk: "Новий чат", sk: "Nový chat" }
    pub fn files() { ru: "Файлы", en: "Files", uk: "Файли", sk: "Súbory" }
    pub fn files_back() { ru: "Назад к файлам", en: "Back to the files", uk: "Назад до файлів", sk: "Späť na súbory" }
    pub fn show_in_files() { ru: "Показать в Файлах", en: "Show in Files", uk: "Показати у Файлах", sk: "Zobraziť v Súboroch" }
    pub fn files_edit() { ru: "В редакторе", en: "In the editor", uk: "У редакторі", sk: "V editore" }
    pub fn files_no_chat() {
        ru: "Откройте чат: здесь будет его папка",
        en: "Open a chat: its folder shows here",
        uk: "Відкрийте чат: тут буде його тека",
        sk: "Otvorte chat: tu bude jeho priečinok",
    }
    pub fn files_reading() { ru: "Читаю…", en: "Reading…", uk: "Читаю…", sk: "Čítam…" }
    pub fn files_empty() { ru: "Папка пуста", en: "The folder is empty", uk: "Тека порожня", sk: "Priečinok je prázdny" }
    pub fn files_binary() {
        ru: "Это не текст: откройте файл в Файлах",
        en: "Not text: open the file in Files",
        uk: "Це не текст: відкрийте файл у Файлах",
        sk: "Nie je to text: otvorte súbor v Súboroch",
    }
    pub fn files_failed(why: &str) { ru: "Не прочитать: {why}", en: "Cannot read: {why}", uk: "Не прочитати: {why}", sk: "Nedá sa prečítať: {why}" }
    pub fn files_cut(n: usize) {
        ru: "Показаны первые {n} строк — целиком в редакторе",
        en: "The first {n} lines — the whole file in the editor",
        uk: "Показано перші {n} рядків — повністю в редакторі",
        sk: "Prvých {n} riadkov — celý súbor v editore",
    }
    pub fn open_in(ide: &str) { ru: "Открыть в {ide}", en: "Open in {ide}", uk: "Відкрити в {ide}", sk: "Otvoriť v {ide}" }
    // «Итог» of a chat.
    pub fn summary() { ru: "Итог", en: "Summary", uk: "Підсумок", sk: "Zhrnutie" }
    pub fn summary_button() {
        ru: "Итог чата: что сделано, проблемы, где сейчас · ⌘⇧I",
        en: "The chat's summary: what was done, problems, where it stands · ⌘⇧I",
        uk: "Підсумок чату: що зроблено, проблеми, де зараз · ⌘⇧I",
        sk: "Zhrnutie chatu: čo je hotové, problémy, kde to stojí · ⌘⇧I",
    }
    pub fn summary_waiting() {
        ru: "Читаю переписку и подвожу итог…",
        en: "Reading the chat and summing it up…",
        uk: "Читаю листування й підбиваю підсумок…",
        sk: "Čítam rozhovor a zhŕňam ho…",
    }
    pub fn summary_today(time: &str) { ru: "в {time}", en: "at {time}", uk: "о {time}", sk: "o {time}" }
    pub fn summary_close_ok() { ru: "Можно закрывать", en: "Can be closed", uk: "Можна закривати", sk: "Dá sa zavrieť" }
    pub fn summary_waits() { ru: "Ждёт", en: "Waiting", uk: "Чекає", sk: "Čaká" }
    pub fn summary_unfinished() { ru: "Не закончено", en: "Not finished", uk: "Не завершено", sk: "Nedokončené" }
    pub fn summary_refresh() { ru: "Обновить", en: "Refresh", uk: "Оновити", sk: "Obnoviť" }
    pub fn summary_copy() { ru: "Скопировать итог", en: "Copy the summary", uk: "Скопіювати підсумок", sk: "Skopírovať zhrnutie" }
    pub fn summary_close() { ru: "Закрыть итог", en: "Close the summary", uk: "Закрити підсумок", sk: "Zavrieť zhrnutie" }
    // «/btw» and the guess of the next message.
    pub fn aside() { ru: "Между делом", en: "On the side", uk: "Між іншим", sk: "Bokom" }
    pub fn aside_waiting() {
        ru: "Отвечаю по разговору чата…",
        en: "Answering from the chat's conversation…",
        uk: "Відповідаю за розмовою чату…",
        sk: "Odpovedám z rozhovoru chatu…",
    }
    pub fn aside_note() {
        ru: "В разговор не войдёт · Esc — закрыть",
        en: "Stays out of the conversation · Esc to close",
        uk: "У розмову не ввійде · Esc — закрити",
        sk: "Zostane mimo rozhovoru · Esc zavrie",
    }
    pub fn aside_carry() { ru: "Вернуть в чат", en: "Bring back", uk: "Повернути в чат", sk: "Vrátiť do rozhovoru" }
    pub fn aside_carried() {
        ru: "Ответ уйдёт в чат с вашим следующим сообщением",
        en: "The answer goes to the chat with your next message",
        uk: "Відповідь піде в чат із вашим наступним повідомленням",
        sk: "Odpoveď pôjde do rozhovoru s vašou ďalšou správou",
    }
    /// Under a user message that brought a side answer back.
    pub fn aside_brought(question: &str) { ru: "Между делом: {question}", en: "On the side: {question}", uk: "Між іншим: {question}", sk: "Bokom: {question}" }
    pub fn aside_copy() { ru: "Скопировать ответ", en: "Copy the answer", uk: "Скопіювати відповідь", sk: "Kopírovať odpoveď" }
    pub fn aside_close() { ru: "Закрыть ответ", en: "Close the answer", uk: "Закрити відповідь", sk: "Zavrieť odpoveď" }
    pub fn aside_cut() {
        ru: "…ответ длиннее — целиком копируется",
        en: "…the answer goes on: copy takes it whole",
        uk: "…відповідь довша — копіюється повністю",
        sk: "…odpoveď pokračuje: kopírovanie vezme celú",
    }
    pub fn next_key() { ru: "→ взять", en: "→ to take", uk: "→ взяти", sk: "→ vziať" }
    // «Превью»: the chat's dev servers.
    pub fn preview_pane() { ru: "Превью", en: "Preview", uk: "Превʼю", sk: "Náhľad" }
    pub fn preview_pick() { ru: "Выбрать элемент", en: "Pick an element", uk: "Вибрати елемент", sk: "Vybrať prvok" }
    pub fn pick_on_page() {
        ru: "Элемент со страницы «Превью»",
        en: "An element of the «Preview» page",
        uk: "Елемент зі сторінки «Превʼю»",
        sk: "Prvok zo stránky «Náhľad»",
    }
    pub fn preview_pick_cancel() { ru: "Отменить выбор", en: "Stop picking", uk: "Скасувати вибір", sk: "Zrušiť výber" }
    pub fn preview_servers() { ru: "Серверы проекта", en: "The project's servers", uk: "Сервери проєкту", sk: "Servery projektu" }
    pub fn preview_seen() { ru: "Найдено в разговоре", en: "Seen in the conversation", uk: "Знайдено в розмові", sk: "Nájdené v rozhovore" }
    pub fn preview_start() { ru: "Запустить", en: "Start", uk: "Запустити", sk: "Spustiť" }
    pub fn preview_stop() { ru: "Остановить", en: "Stop", uk: "Зупинити", sk: "Zastaviť" }
    pub fn preview_open() { ru: "Открыть", en: "Open", uk: "Відкрити", sk: "Otvoriť" }
    pub fn preview_running() { ru: "работает", en: "running", uk: "працює", sk: "beží" }
    pub fn preview_no_file() {
        ru: "В папке нет .claude/launch.json — в нём описывают dev-серверы проекта, как в Claude Code",
        en: "The folder has no .claude/launch.json: the project's dev servers are described there, as in Claude Code",
        uk: "У теці немає .claude/launch.json — у ньому описують dev-сервери проєкту, як у Claude Code",
        sk: "Priečinok nemá .claude/launch.json: opisujú sa v ňom dev servery projektu, ako v Claude Code",
    }
    pub fn preview_bad(why: &str) {
        ru: ".claude/launch.json не читается: {why}",
        en: ".claude/launch.json does not read: {why}",
        uk: ".claude/launch.json не читається: {why}",
        sk: ".claude/launch.json sa nedá prečítať: {why}",
    }
    pub fn preview_none_seen() {
        ru: "Агент ещё не запускал серверы и не менял HTML",
        en: "The agent has not started servers or changed HTML yet",
        uk: "Агент ще не запускав сервери й не змінював HTML",
        sk: "Agent zatiaľ nespúšťal servery ani nemenil HTML",
    }
    pub fn preview_ask() {
        ru: "Попросить агента настроить",
        en: "Ask the agent to set it up",
        uk: "Попросити агента налаштувати",
        sk: "Požiadať agenta o nastavenie",
    }
    pub fn preview_ask_prompt(file: &str) {
        ru: "Создай {file} для dev-серверов этого проекта в формате Claude Code: {{\"version\": \"0.0.1\", \
            \"configurations\": [{{\"name\": …, \"runtimeExecutable\": …, \"runtimeArgs\": […], \"port\": …}}]}}. \
            Найди, чем проект запускается (package.json, Cargo.toml, Makefile…). \
            Серверы не запускай.",
        en: "Create {file} for this project's dev servers in Claude Code's format: {{\"version\": \"0.0.1\", \
            \"configurations\": [{{\"name\": …, \"runtimeExecutable\": …, \"runtimeArgs\": […], \"port\": …}}]}}. \
            Find what runs the project (package.json, Cargo.toml, Makefile…). \
            Do not start the servers.",
        uk: "Створи {file} для dev-серверів цього проєкту у форматі Claude Code: {{\"version\": \"0.0.1\", \
            \"configurations\": [{{\"name\": …, \"runtimeExecutable\": …, \"runtimeArgs\": […], \"port\": …}}]}}. \
            Знайди, чим проєкт запускається (package.json, Cargo.toml, Makefile…). \
            Сервери не запускай.",
        sk: "Vytvor {file} pre dev servery tohto projektu vo formáte Claude Code: {{\"version\": \"0.0.1\", \
            \"configurations\": [{{\"name\": …, \"runtimeExecutable\": …, \"runtimeArgs\": […], \"port\": …}}]}}. \
            Nájdi, čím sa projekt spúšťa (package.json, Cargo.toml, Makefile…). \
            Servery nespúšťaj.",
    }
}
