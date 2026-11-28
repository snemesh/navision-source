// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a chat of the window says around the conversation: the link to the
//! service, the agents to pick, the risk of a command, a terminal tab, a
//! preview that does not open.

type Shown<'a> = &'a dyn std::fmt::Display;

nova_words::phrases! {
    /// The title of a chat that has none yet.
    pub fn new_chat() { ru: "Новый чат", en: "New chat", uk: "Новий чат", sk: "Nový chat" }
    /// A title of markup alone.
    pub fn untitled() { ru: "Без названия", en: "Untitled", uk: "Без назви", sk: "Bez názvu" }
    /// When the chat the subscription's limit stopped goes on by itself.
    pub fn resume_today(clock: &str) {
        ru: "Продолжу в {clock}", en: "Going on at {clock}", uk: "Продовжу о {clock}", sk: "Pokračujem o {clock}",
    }
    pub fn resume_tomorrow(clock: &str) {
        ru: "Продолжу завтра в {clock}", en: "Going on tomorrow at {clock}", uk: "Продовжу завтра о {clock}", sk: "Pokračujem zajtra o {clock}",
    }
    pub fn resume_on(date: &str, clock: &str) {
        ru: "Продолжу {date} в {clock}", en: "Going on {date} at {clock}", uk: "Продовжу {date} о {clock}", sk: "Pokračujem {date} o {clock}",
    }
    /// Under a turn the subscription's limit stopped, in place of the CLI's own words.
    pub fn limit_stopped() {
        ru: "Ход остановил лимит подписки", en: "The subscription's limit stopped the turn",
        uk: "Хід зупинив ліміт підписки", sk: "Ťah zastavil limit predplatného",
    }
    pub fn limit_stopped_until(when: &str) {
        ru: "Ход остановил лимит подписки, сброс {when}", en: "The subscription's limit stopped the turn, it resets {when}",
        uk: "Хід зупинив ліміт підписки, скидання {when}", sk: "Ťah zastavil limit predplatného, obnoví sa {when}",
    }
    pub fn at_today(clock: &str) { ru: "в {clock}", en: "at {clock}", uk: "о {clock}", sk: "o {clock}" }
    pub fn at_tomorrow(clock: &str) { ru: "завтра в {clock}", en: "tomorrow at {clock}", uk: "завтра о {clock}", sk: "zajtra o {clock}" }
    pub fn at_on(date: &str, clock: &str) { ru: "{date} в {clock}", en: "{date} at {clock}", uk: "{date} о {clock}", sk: "{date} o {clock}" }
    /// The mark where the service went on after the limit.
    pub fn resumed() {
        ru: "Лимит сбросился, продолжаю", en: "The limit has reset, going on", uk: "Ліміт скинувся, продовжую", sk: "Limit sa obnovil, pokračujem",
    }
    /// The dispatcher's chat, as lists name it.
    pub fn dispatcher() { ru: "Диспетчер", en: "Dispatcher", uk: "Диспетчер", sk: "Dispečer" }

    pub fn link_lost() {
        ru: "Связь со службой помощника прервалась; переподключаюсь…",
        en: "Lost the link to the assistant service; reconnecting…",
        uk: "Зв'язок зі службою помічника перервався; перепідключаюся…",
        sk: "Spojenie so službou asistenta sa prerušilo; pripájam sa znova…",
    }
    pub fn service_off() {
        ru: "Служба помощника не запущена. Запустите её: scripts/nova-agentd",
        en: "The assistant service is not running. Start it: scripts/nova-agentd",
        uk: "Служба помічника не запущена. Запустіть її: scripts/nova-agentd",
        sk: "Služba asistenta nebeží. Spustite ju: scripts/nova-agentd",
    }
    pub fn service_silent(err: Shown<'_>) {
        ru: "Служба помощника не отвечает: {err}",
        en: "The assistant service does not answer: {err}",
        uk: "Служба помічника не відповідає: {err}",
        sk: "Služba asistenta neodpovedá: {err}",
    }
    pub fn repeat_not_set(err: Shown<'_>) {
        ru: "Повтор не поставлен: {err}",
        en: "The repeat was not set: {err}",
        uk: "Повтор не поставлено: {err}",
        sk: "Opakovanie sa nenastavilo: {err}",
    }
    /// A phrase said in «Разговор» did not reach the service: which, and why.
    pub fn phrase_unsent(phrase: &str, why: &str) {
        ru: "Фраза «{phrase}» не дошла: {why}. Скажите её ещё раз.",
        en: "The phrase «{phrase}» did not get through: {why}. Say it again.",
        uk: "Фраза «{phrase}» не дійшла: {why}. Скажіть її ще раз.",
        sk: "Veta «{phrase}» neprešla: {why}. Povedzte ju ešte raz.",
    }
    /// A chat went to the archive: where to find it again.
    pub fn archived(title: &str) {
        ru: "«{title}» — в архиве. Вернуть чат: поиск в списке чатов, строка с меткой «в архиве».",
        en: "«{title}» is in the archive. To bring it back: search the chat list, the line marked «archived».",
        uk: "«{title}» — в архіві. Повернути чат: пошук у списку чатів, рядок з позначкою «в архіві».",
        sk: "«{title}» je v archíve. Vrátiť chat: hľadanie v zozname chatov, riadok so značkou «v archíve».",
    }
    /// A chat went to the archive and its worktree stays: why, and where the chat is.
    pub fn tree_kept(branch: &str, why: &str) {
        ru: "Чат — в архиве, его рабочее дерево оставлено (ветка {branch}: {why}). Вернуть чат: поиск в списке чатов, строка с меткой «в архиве».",
        en: "The chat is in the archive, its worktree is kept (branch {branch}: {why}). To bring it back: search the chat list, the line marked «archived».",
        uk: "Чат — в архіві, його робоче дерево залишено (гілка {branch}: {why}). Повернути чат: пошук у списку чатів, рядок з позначкою «в архіві».",
        sk: "Chat je v archíve, jeho pracovný strom zostal (vetva {branch}: {why}). Vrátiť chat: hľadanie v zozname chatov, riadok so značkou «v archíve».",
    }
    /// A chat came back from the archive: it is live again.
    pub fn unarchived(title: &str) {
        ru: "«{title}» возвращён из архива: он снова в списке, «×» уберёт его обратно.",
        en: "«{title}» is back from the archive: it is in the list again, «×» puts it back.",
        uk: "«{title}» повернуто з архіву: він знову в списку, «×» прибере його назад.",
        sk: "«{title}» je späť z archívu: je znova v zozname, «×» ho vráti späť.",
    }
    pub fn picture_not_saved(err: Shown<'_>) {
        ru: "Картинку не удалось сохранить: {err}",
        en: "The picture could not be saved: {err}",
        uk: "Картинку не вдалося зберегти: {err}",
        sk: "Obrázok sa nepodarilo uložiť: {err}",
    }

    pub fn not_installed(cmd: &str) { ru: "Не установлен: {cmd}", en: "Not installed: {cmd}", uk: "Не встановлено: {cmd}", sk: "Nie je nainštalovaný: {cmd}" }
    pub fn no_program(program: &str) {
        ru: "Не установлен: нет программы «{program}»",
        en: "Not installed: there is no program «{program}»",
        uk: "Не встановлено: немає програми «{program}»",
        sk: "Nie je nainštalovaný: chýba program «{program}»",
    }
    pub fn signed_out_do(cmd: &str) {
        ru: "Не выполнен вход: {cmd}",
        en: "Not signed in: {cmd}",
        uk: "Вхід не виконано: {cmd}",
        sk: "Nie ste prihlásený: {cmd}",
    }
    pub fn signed_out() { ru: "Не выполнен вход", en: "Not signed in", uk: "Вхід не виконано", sk: "Nie ste prihlásený" }
    pub fn silent() {
        ru: "Не ответил, проверить не удалось",
        en: "No answer, could not check",
        uk: "Не відповів, перевірити не вдалося",
        sk: "Neodpovedal, nedá sa overiť",
    }

    /// The chip of a CLI on its own subscription.
    pub fn no_sign_in() { ru: "Нет входа", en: "Not signed in", uk: "Немає входу", sk: "Neprihlásené" }
    pub fn login_signed_out() {
        ru: "Не выполнен вход: «Войти» в Настройках Помощника → Агенты",
        en: "Not signed in: «Sign in» in Assistant Settings → Agents",
        uk: "Вхід не виконано: «Увійти» в Налаштуваннях Помічника → Агенти",
        sk: "Nie ste prihlásený: «Prihlásiť» v Nastaveniach Asistenta → Agenti",
    }
    pub fn subscription() { ru: "Подписка", en: "Subscription", uk: "Підписка", sk: "Predplatné" }
    pub fn subscription_checking() { ru: "Подписка · проверяю…", en: "Subscription · checking…", uk: "Підписка · перевіряю…", sk: "Predplatné · overujem…" }
    pub fn own_agent(address: &str) { ru: "Свой агент · {address}", en: "Own agent · {address}", uk: "Свій агент · {address}", sk: "Vlastný agent · {address}" }
    pub fn takes_over() {
        ru: "Продолжит этот чат",
        en: "Picks up this chat",
        uk: "Продовжить цей чат",
        sk: "Prevezme tento chat",
    }
    /// The mark where another agent took the chat over (`Item::Handoff`).
    pub fn handed(to: &str, kept: u32, total: u32) {
        ru: "Дальше — {to} · из чата передано {kept} из {total}",
        en: "{to} from here · {kept} of {total} handed over",
        uk: "Далі — {to} · з чату передано {kept} з {total}",
        sk: "Ďalej {to} · odovzdané {kept} z {total}",
    }
    /// The same when the whole conversation fitted.
    pub fn handed_all(to: &str) {
        ru: "Дальше — {to} · чат передан целиком",
        en: "{to} from here · the whole chat handed over",
        uk: "Далі — {to} · чат передано повністю",
        sk: "Ďalej {to} · odovzdaný celý chat",
    }
    /// NovaOS compacted the conversation: the same CLI goes on in a new
    /// session that hears digest `n` (`docs/system-brain/compaction.md`).
    pub fn compacted(to: &str, n: u32) {
        ru: "Контекст сжат NovaOS · выжимка {n} · дальше новая сессия {to}",
        en: "Context compacted by NovaOS · digest {n} · {to} goes on in a new session",
        uk: "Контекст стиснуто NovaOS · вижимка {n} · далі нова сесія {to}",
        sk: "Kontext zhustil NovaOS · výťah {n} · ďalej nová relácia {to}",
    }
    /// The same CLI went on in a new session: its old one was lost.
    pub fn lost_handed(to: &str, kept: u32, total: u32) {
        ru: "Прошлая сессия {to} не нашлась · продолжаю в новой, передано {kept} из {total}",
        en: "{to}'s earlier session was not found · going on in a new one, {kept} of {total} handed over",
        uk: "Попередню сесію {to} не знайдено · продовжую в новій, передано {kept} з {total}",
        sk: "Predchádzajúca relácia {to} sa nenašla · pokračujem v novej, odovzdané {kept} z {total}",
    }
    /// The same when the whole conversation fitted.
    pub fn lost_handed_all(to: &str) {
        ru: "Прошлая сессия {to} не нашлась · продолжаю в новой, чат передан целиком",
        en: "{to}'s earlier session was not found · going on in a new one with the whole chat",
        uk: "Попередню сесію {to} не знайдено · продовжую в новій, чат передано повністю",
        sk: "Predchádzajúca relácia {to} sa nenašla · pokračujem v novej s celým chatom",
    }

    pub fn wipes_disk() { ru: "Стирает диск", en: "Wipes a disk", uk: "Стирає диск", sk: "Zmaže disk" }
    pub fn powers_off() {
        ru: "Выключит или перезагрузит компьютер",
        en: "Turns the computer off or restarts it",
        uk: "Вимкне або перезавантажить комп'ютер",
        sk: "Vypne alebo reštartuje počítač",
    }
    pub fn removes_for_good() { ru: "Удаляет без возврата", en: "Removes for good", uk: "Видаляє без вороття", sk: "Odstraňuje natrvalo" }
    pub fn as_root() { ru: "С правами root", en: "As root", uk: "З правами root", sk: "S právami root" }

    pub fn stop_task() { ru: "Остановить задачу", en: "Stop the task", uk: "Зупинити задачу", sk: "Zastaviť úlohu" }
    pub fn rewind_here() { ru: "Вернуть к этому месту", en: "Go back to here", uk: "Повернути до цього місця", sk: "Vrátiť na toto miesto" }
    pub fn rewind_files() { ru: "Вернуть файлы", en: "Restore the files", uk: "Повернути файли", sk: "Vrátiť súbory" }
    pub fn keep_files() { ru: "Не возвращать", en: "Keep as is", uk: "Не повертати", sk: "Nevracať" }

    pub fn full_access_waits() {
        ru: "Ждёт пароль в окне NovaOS…",
        en: "Waiting for the password in the NovaOS window…",
        uk: "Чекає пароль у вікні NovaOS…",
        sk: "Čaká na heslo v okne NovaOS…",
    }
    pub fn not_changed(why: &str) { ru: "Не изменено: {why}", en: "Not changed: {why}", uk: "Не змінено: {why}", sk: "Nezmenené: {why}" }
    pub fn full_access_on() {
        ru: "Агенты и их задачи работают без песочницы, sudo проходит без пароля. Это Полный доступ из Настроек → Помощник: root без пароля у всей машины.",
        en: "Agents and their tasks run outside the sandbox, sudo needs no password. This is Full access from Settings → Assistant: root without a password \
             for the whole machine.",
        uk: "Агенти та їхні задачі працюють без пісочниці, sudo проходить без пароля. Це Повний доступ із Налаштувань → Помічник: root без пароля для всієї \
             машини.",
        sk: "Agenti a ich úlohy bežia mimo pieskoviska, sudo nepýta heslo. Toto je Plný prístup z Nastavení → Asistent: root bez hesla pre celý počítač.",
    }
    pub fn full_access_off() {
        ru: "Агенты спрашивают пароль на каждый sudo. Включите, чтобы повторяющиеся задачи шли сами: пароль спросят один раз.",
        en: "Agents ask for the password at every sudo. Turn it on so repeating tasks run by themselves: the password is asked once.",
        uk: "Агенти питають пароль на кожен sudo. Увімкніть, щоб повторювані задачі йшли самі: пароль спитають один раз.",
        sk: "Agenti pýtajú heslo pri každom sudo. Zapnite to, aby opakované úlohy bežali samy: heslo sa vypýta raz.",
    }

    /// A terminal tab with no title of its own.
    pub fn terminal() { ru: "Терминал", en: "Terminal", uk: "Термінал", sk: "Terminál" }
    pub fn process_exited(code: Shown<'_>) {
        ru: "Процесс завершён, код {code}",
        en: "The process ended, code {code}",
        uk: "Процес завершено, код {code}",
        sk: "Proces skončil, kód {code}",
    }
    pub fn terminal_taken() {
        ru: "Терминал открыт в другом окне",
        en: "The terminal is open in another window",
        uk: "Термінал відкрито в іншому вікні",
        sk: "Terminál je otvorený v inom okne",
    }
    pub fn terminal_lost(why: Shown<'_>) {
        ru: "Терминал недоступен: {why}",
        en: "The terminal is gone: {why}",
        uk: "Термінал недоступний: {why}",
        sk: "Terminál nie je dostupný: {why}",
    }

    pub fn server_silent(addr: &str) {
        ru: "Сервер {addr} не отвечает: он остановлен? Попросите агента запустить его снова",
        en: "Server {addr} does not answer: is it stopped? Ask the agent to start it again",
        uk: "Сервер {addr} не відповідає: його зупинено? Попросіть агента запустити його знову",
        sk: "Server {addr} neodpovedá: je zastavený? Požiadajte agenta, nech ho spustí znova",
    }
    pub fn browser_fails(program: Shown<'_>, err: Shown<'_>) {
        ru: "Браузер не запускается ({program}): {err}",
        en: "The browser does not start ({program}): {err}",
        uk: "Браузер не запускається ({program}): {err}",
        sk: "Prehliadač sa nespúšťa ({program}): {err}",
    }

    pub fn beside_fails(err: Shown<'_>) {
        ru: "Второе окно не открывается: {err}",
        en: "The second window does not open: {err}",
        uk: "Друге вікно не відкривається: {err}",
        sk: "Druhé okno sa neotvára: {err}",
    }

    pub fn no_link_to_nova(path: Shown<'_>, err: Shown<'_>) {
        ru: "Нет связи с NovaOS ({path}): {err}",
        en: "No link to NovaOS ({path}): {err}",
        uk: "Немає зв'язку з NovaOS ({path}): {err}",
        sk: "Žiadne spojenie s NovaOS ({path}): {err}",
    }
    pub fn nova_link_lost() {
        ru: "Связь с NovaOS прервалась",
        en: "The link to NovaOS broke",
        uk: "Зв'язок з NovaOS перервався",
        sk: "Spojenie s NovaOS sa prerušilo",
    }
    pub fn nova_link_lost_for(err: Shown<'_>) {
        ru: "Связь с NovaOS прервалась: {err}",
        en: "The link to NovaOS broke: {err}",
        uk: "Зв'язок з NovaOS перервався: {err}",
        sk: "Spojenie s NovaOS sa prerušilo: {err}",
    }
}

/// Whether the window's status is about the link to the service, which a
/// listing that came puts right.
pub fn is_link_trouble(status: &str) -> bool {
    status.starts_with(link_lost()) || status.starts_with(service_off()) || status.starts_with(&service_silent(&""))
}
