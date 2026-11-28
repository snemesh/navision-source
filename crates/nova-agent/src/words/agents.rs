// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a chat says when its agent fails: protocol errors, refused rewinds, messages too long.

nova_words::phrases! {
    /// A resumed conversation of a CLI that keeps its first instructions did not take what changed in them
    /// ([`crate::renew`]): it goes on with the old ones, and the next start tries again.
    pub fn not_renewed(why: &str) {
        ru: "Агент продолжает на прежних инструкциях: новые не приняты ({why}). Служба передаст их при следующем запуске.",
        en: "The agent goes on with its earlier instructions: the new ones were not taken ({why}). The service tells them at its next start.",
        uk: "Агент продовжує на попередніх інструкціях: нові не прийнято ({why}). Служба передасть їх під час наступного запуску.",
        sk: "Agent pokračuje podľa predchádzajúcich pokynov: nové neprijal ({why}). Služba ich odovzdá pri ďalšom spustení.",
    }
    /// goose's `permission.yaml` may grant NovaOS's catalog door for good in a shape NovaOS does not edit (#1715).
    pub fn goose_door_unknown(door: &str, file: &str) {
        ru: "в {file} {door} может стоять в user.always_allow в виде, который NovaOS не умеет проверить, а так goose выполнял бы инструменты NovaOS \
             без вопроса. Уберите {door} из always_allow (запрет в never_allow можно оставить) и повторите сообщение.",
        en: "{file} may list {door} in user.always_allow in a shape NovaOS cannot check, and goose would then run NovaOS's tools unasked. Remove \
             {door} from always_allow (a refusal in never_allow may stay) and send the message again.",
        uk: "у {file} {door} може стояти в user.always_allow у вигляді, який NovaOS не вміє перевірити. Так goose виконував би інструменти NovaOS без \
             запитання. Приберіть {door} з always_allow (заборону в never_allow можна залишити) і повторіть повідомлення.",
        sk: "{file} môže mať {door} v user.always_allow v tvare, ktorý NovaOS nevie overiť, a goose by potom spúšťal nástroje NovaOS bez opýtania. \
             Odstráňte {door} z always_allow (zákaz v never_allow môže zostať) a pošlite správu znova.",
    }
    /// goose's `permission.yaml` could not be read or set right (#1715).
    pub fn goose_door_unchecked(door: &str, why: &str) {
        ru: "NovaOS не смогла проверить, не разрешён ли goose {door} навсегда ({why}). Повторите сообщение, когда файл будет доступен.",
        en: "NovaOS could not check that goose is not allowed {door} for good ({why}). Send the message again once the file can be read.",
        uk: "NovaOS не змогла перевірити, чи не дозволено goose {door} назавжди ({why}). Повторіть повідомлення, коли файл буде доступний.",
        sk: "NovaOS nemohla overiť, či goose nemá {door} povolený natrvalo ({why}). Pošlite správu znova, keď bude súbor dostupný.",
    }
    /// goose on another computer with NovaOS's tools: its `permission.yaml` there is out of NovaOS's reach.
    pub fn goose_door_remote(door: &str) {
        ru: "goose на другом компьютере не запускается с инструментами NovaOS: NovaOS не может проверить там его разрешение {door}.",
        en: "goose on another computer does not start with NovaOS's tools: NovaOS cannot check its grant of {door} there.",
        uk: "goose на іншому комп'ютері не запускається з інструментами NovaOS: NovaOS не може перевірити там його дозвіл {door}.",
        sk: "goose na inom počítači sa s nástrojmi NovaOS nespúšťa: NovaOS tam nevie overiť jeho povolenie {door}.",
    }
    pub fn not_started(why: &str) {
        ru: "Агент не начал работу: {why}",
        en: "The agent did not start: {why}",
        uk: "Агент не почав роботу: {why}",
        sk: "Agent nezačal pracovať: {why}",
    }
    pub fn login_failed(why: &str) {
        ru: "Вход агента не удался: {why}",
        en: "The agent's sign-in failed: {why}",
        uk: "Вхід агента не вдався: {why}",
        sk: "Prihlásenie agenta zlyhalo: {why}",
    }
    pub fn wants_login(hint: &str) {
        ru: "Агент просит войти{hint}",
        en: "The agent asks to sign in{hint}",
        uk: "Агент просить увійти{hint}",
        sk: "Agent žiada prihlásenie{hint}",
    }
    pub fn session_gone(session: &str) {
        ru: "CLI не нашёл сессию {session}: следующее сообщение начнёт новую",
        en: "The CLI did not find session {session}: the next message starts a new one",
        uk: "CLI не знайшов сесію {session}: наступне повідомлення почне нову",
        sk: "CLI nenašlo reláciu {session}: ďalšia správa začne novú",
    }
    pub fn not_opened(why: &str) {
        ru: "Агент не открыл сессию: {why}",
        en: "The agent did not open a session: {why}",
        uk: "Агент не відкрив сесію: {why}",
        sk: "Agent neotvoril reláciu: {why}",
    }
    pub fn setting_refused(why: &str) {
        ru: "Агент не принял настройку: {why}",
        en: "The agent refused a setting: {why}",
        uk: "Агент не прийняв налаштування: {why}",
        sk: "Agent neprijal nastavenie: {why}",
    }
    pub fn max_tokens() {
        ru: "Ответ упёрся в предел токенов модели",
        en: "The answer hit the model's token limit",
        uk: "Відповідь уперлася в ліміт токенів моделі",
        sk: "Odpoveď narazila na limit tokenov modelu",
    }
    pub fn max_requests() {
        ru: "Агент сделал предельное число запросов за ход",
        en: "The agent made the most requests a turn allows",
        uk: "Агент зробив граничну кількість запитів за хід",
        sk: "Agent urobil najvyšší počet požiadaviek za ťah",
    }
    pub fn refused() {
        ru: "Агент отказался продолжать",
        en: "The agent refused to go on",
        uk: "Агент відмовився продовжувати",
        sk: "Agent odmietol pokračovať",
    }
    pub fn claude_note() {
        ru: "Правки, сделанные командами (Bash) и подагентами, не откатываются: Claude Code хранит только то, что меняли его Edit и Write.",
        en: "Changes made by commands (Bash) and subagents are not undone: Claude Code keeps only what its Edit and Write changed.",
        uk: "Правки, зроблені командами (Bash) і підагентами, не відкочуються: Claude Code зберігає лише те, що змінювали його Edit і Write.",
        sk: "Zmeny urobené príkazmi (Bash) a podagentmi sa nevrátia: Claude Code uchováva len to, čo menili jeho Edit a Write.",
    }
    pub fn failed() { ru: "ошибка", en: "error", uk: "помилка", sk: "chyba" }
    pub fn no_way_back() {
        ru: "Claude Code не может вернуть файлы к этому месту",
        en: "Claude Code cannot take the files back to this point",
        uk: "Claude Code не може повернути файли до цього місця",
        sk: "Claude Code nevie vrátiť súbory do tohto bodu",
    }
    pub fn mode_kept(why: &str) {
        ru: "Режим не сменился: {why}",
        en: "The mode did not change: {why}",
        uk: "Режим не змінився: {why}",
        sk: "Režim sa nezmenil: {why}",
    }
    pub fn not_stopped(why: &str) {
        ru: "Задача не остановилась: {why}",
        en: "The task did not stop: {why}",
        uk: "Задача не зупинилася: {why}",
        sk: "Úloha sa nezastavila: {why}",
    }
    pub fn key_refused() { ru: "сервер не принял ключ", en: "the server refused the key", uk: "сервер не прийняв ключ", sk: "server neprijal kľúč" }
    pub fn git_note() {
        ru: "Вернутся все файлы репозитория, кто бы их ни менял; файлы, которые git не видит (.gitignore), и всё вне репозитория останутся как есть.",
        en: "Every file of the repository comes back, whoever changed it; files git does not see (.gitignore) and everything outside the repository stay as \
             they are.",
        uk: "Повернуться всі файли репозиторію, хто б їх не змінював; файли, яких git не бачить (.gitignore), і все поза репозиторієм лишаться як є.",
        sk: "Vrátia sa všetky súbory repozitára, nech ich menil ktokoľvek; súbory, ktoré git nevidí (.gitignore), a všetko mimo repozitára zostanú, ako sú.",
    }
    pub fn not_a_point() { ru: "это не точка git", en: "this is not a git point", uk: "це не точка git", sk: "toto nie je bod git" }
    pub fn not_in_repo() {
        ru: "папка сессии больше не в репозитории git",
        en: "the session's folder is no longer in a git repository",
        uk: "тека сесії більше не в репозиторії git",
        sk: "priečinok relácie už nie je v repozitári git",
    }
    pub fn point_gone() {
        ru: "этой точки больше нет: git удалил её при уборке (git gc)",
        en: "this point is gone: git removed it when cleaning up (git gc)",
        uk: "цієї точки більше немає: git видалив її під час прибирання (git gc)",
        sk: "tento bod už nie je: git ho odstránil pri upratovaní (git gc)",
    }
    pub fn no_diff(why: &str) {
        ru: "git не сравнил файлы: {why}",
        en: "git did not compare the files: {why}",
        uk: "git не порівняв файли: {why}",
        sk: "git neporovnal súbory: {why}",
    }
    pub fn partly(why: &str) {
        ru: "вернул не всё: {why}",
        en: "not everything came back: {why}",
        uk: "повернув не все: {why}",
        sk: "nevrátilo sa všetko: {why}",
    }
    pub fn not_reading() {
        ru: "агент не читает сообщения: он завис или занят; остановите его кнопкой «Стоп» или закройте чат",
        en: "the agent does not read messages: it hangs or is busy; stop it with «Stop» or close the chat",
        uk: "агент не читає повідомлення: він завис або зайнятий; зупиніть його кнопкою «Стоп» або закрийте чат",
        sk: "agent nečíta správy: zamrzol alebo je zaneprázdnený; zastavte ho tlačidlom «Stop» alebo zatvorte chat",
    }
    pub fn too_long(most: usize, len: usize) {
        ru: "Сообщение агента длиннее {most} МБ ({len} МБ) пропущено.",
        en: "An agent message longer than {most} MB ({len} MB) was skipped.",
        uk: "Повідомлення агента довше за {most} МБ ({len} МБ) пропущено.",
        sk: "Správa agenta dlhšia ako {most} MB ({len} MB) bola vynechaná.",
    }
    pub fn unreadable(path: &str, why: &str) {
        ru: "{path} не читается ({why}): исправьте или удалите его",
        en: "{path} cannot be read ({why}): fix or delete it",
        uk: "{path} не читається ({why}): виправте або видаліть його",
        sk: "{path} sa nedá prečítať ({why}): opravte ho alebo ho zmažte",
    }
    pub fn from_session(name: &str, body: &str) {
        ru: "Сообщение от сессии «{name}»:\n{body}",
        en: "A message from session «{name}»:\n{body}",
        uk: "Повідомлення від сесії «{name}»:\n{body}",
        sk: "Správa od relácie «{name}»:\n{body}",
    }
    pub fn more_kb(kb: usize) {
        ru: "\n… (ещё {kb} КБ — полностью в сессии CLI)",
        en: "\n… ({kb} KB more: the whole of it is in the CLI session)",
        uk: "\n… (ще {kb} КБ — повністю в сесії CLI)",
        sk: "\n… (ešte {kb} KB: celé je v relácii CLI)",
    }
}
