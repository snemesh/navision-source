// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Настроить» says on its «MCP-серверы» tab.

nova_words::phrases! {
    pub fn account_server() {
        ru: "Коннектор вашего аккаунта claude.ai",
        en: "A connector of your claude.ai account",
        uk: "Конектор вашого акаунта claude.ai",
        sk: "Konektor vášho účtu claude.ai",
    }
    pub fn nova_server() {
        ru: "Окна, рабочие столы, руки и глаза агента в NovaOS — есть в каждом чате",
        en: "Windows, desktops, the agent's hands and eyes in NovaOS: in every chat",
        uk: "Вікна, робочі столи, руки й очі агента в NovaOS — є в кожному чаті",
        sk: "Okná, plochy, ruky a oči agenta v NovaOS: v každom chate",
    }
    pub fn no_servers() {
        ru: "Своих MCP-серверов нет. Добавьте сервер кнопкой выше.",
        en: "No MCP servers of your own. Add one with the button above.",
        uk: "Власних MCP-серверів немає. Додайте сервер кнопкою вище.",
        sk: "Žiadne vlastné MCP servery. Pridajte server tlačidlom vyššie.",
    }
    pub fn servers_note() {
        ru: "Состояние — каким его сейчас видит Claude Code этого чата.",
        en: "The state is as this chat's Claude Code sees it now.",
        uk: "Стан — яким його зараз бачить Claude Code цього чату.",
        sk: "Stav je taký, ako ho teraz vidí Claude Code tohto chatu.",
    }
    pub fn servers_checked() {
        ru: "Состояние — как его проверил Claude Code для этой папки (claude mcp list).",
        en: "The state is as Claude Code checked it for this folder (claude mcp list).",
        uk: "Стан — як його перевірив Claude Code для цієї теки (claude mcp list).",
        sk: "Stav je taký, ako ho Claude Code overil pre tento priečinok (claude mcp list).",
    }
    pub fn list_failed(why: &str) {
        ru: "Claude Code не проверил серверы: {why}",
        en: "Claude Code did not check the servers: {why}",
        uk: "Claude Code не перевірив сервери: {why}",
        sk: "Claude Code servery neoveril: {why}",
    }
    pub fn checking() { ru: "Проверяю серверы…", en: "Checking the servers…", uk: "Перевіряю сервери…", sk: "Overujem servery…" }
    pub fn mcp_connected() { ru: "подключён", en: "connected", uk: "підключено", sk: "pripojený" }
    pub fn mcp_pending() { ru: "подключается", en: "connecting", uk: "підключається", sk: "pripája sa" }
    pub fn mcp_needs_auth() { ru: "нужен вход", en: "needs sign-in", uk: "потрібен вхід", sk: "treba sa prihlásiť" }
    pub fn mcp_failed() { ru: "ошибка", en: "failed", uk: "помилка", sk: "chyba" }
    pub fn mcp_disabled() { ru: "выключен", en: "off", uk: "вимкнено", sk: "vypnutý" }
    pub fn mcp_not_configured() { ru: "не настроен", en: "not configured", uk: "не налаштовано", sk: "nenastavený" }
    pub fn mcp_approval() { ru: "ждёт разрешения", en: "awaits approval", uk: "чекає дозволу", sk: "čaká na schválenie" }
    pub fn mcp_unknown() { ru: "не проверен", en: "not checked", uk: "не перевірено", sk: "neoverený" }
    /// The counts over the list: «6 подключены».
    pub fn n_connected() { ru: "подключены", en: "connected", uk: "підключено", sk: "pripojené" }
    pub fn n_pending() { ru: "подключаются", en: "connecting", uk: "підключаються", sk: "pripájajú sa" }
    pub fn n_needs_auth() { ru: "ждут входа", en: "need sign-in", uk: "чекають входу", sk: "čakajú na prihlásenie" }
    pub fn n_failed() { ru: "с ошибкой", en: "failed", uk: "з помилкою", sk: "s chybou" }
    pub fn n_disabled() { ru: "выключены", en: "off", uk: "вимкнено", sk: "vypnuté" }
    pub fn n_not_configured() { ru: "не настроены", en: "not configured", uk: "не налаштовано", sk: "nenastavené" }
    pub fn n_approval() { ru: "ждут разрешения", en: "await approval", uk: "чекають дозволу", sk: "čakajú na schválenie" }
    pub fn reconnecting() { ru: "переподключается…", en: "reconnecting…", uk: "перепідключається…", sk: "znova sa pripája…" }
    pub fn turning_on() { ru: "включаю…", en: "turning on…", uk: "вмикаю…", sk: "zapínam…" }
    pub fn turning_off() { ru: "выключаю…", en: "turning off…", uk: "вимикаю…", sk: "vypínam…" }
    pub fn removing() { ru: "удаляю…", en: "removing…", uk: "видаляю…", sk: "odstraňujem…" }
    pub fn adding() { ru: "добавляю…", en: "adding…", uk: "додаю…", sk: "pridávam…" }
    pub fn add_server() { ru: "Добавить сервер", en: "Add server", uk: "Додати сервер", sk: "Pridať server" }
    pub fn refresh() { ru: "Проверить", en: "Check", uk: "Перевірити", sk: "Overiť" }
    pub fn sign_in() { ru: "Войти", en: "Sign in", uk: "Увійти", sk: "Prihlásiť" }
    pub fn sign_in_named(name: &str) { ru: "Войти в {name}", en: "Sign in to {name}", uk: "Увійти до {name}", sk: "Prihlásiť do {name}" }
    pub fn reconnect() { ru: "Переподключить", en: "Reconnect", uk: "Перепідключити", sk: "Znova pripojiť" }
    pub fn reconnect_named(name: &str) { ru: "Переподключить {name}", en: "Reconnect {name}", uk: "Перепідключити {name}", sk: "Znova pripojiť {name}" }
    pub fn allow() { ru: "Разрешить", en: "Allow", uk: "Дозволити", sk: "Povoliť" }
    pub fn turn_named(name: &str) { ru: "Сервер {name}", en: "Server {name}", uk: "Сервер {name}", sk: "Server {name}" }
    pub fn remove() { ru: "Удалить", en: "Remove", uk: "Видалити", sk: "Odstrániť" }
    pub fn really_remove() { ru: "Точно удалить?", en: "Remove it?", uk: "Точно видалити?", sk: "Naozaj odstrániť?" }
    pub fn remove_named(name: &str) { ru: "Удалить {name}", en: "Remove {name}", uk: "Видалити {name}", sk: "Odstrániť {name}" }
    pub fn on_account() { ru: "claude.ai", en: "claude.ai", uk: "claude.ai", sk: "claude.ai" }
    pub fn account_connectors() {
        ru: "Коннекторы claude.ai",
        en: "claude.ai connectors",
        uk: "Конектори claude.ai",
        sk: "Konektory claude.ai",
    }
    pub fn cancel() { ru: "Отменить", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn open_address() { ru: "Открыть ссылку", en: "Open the link", uk: "Відкрити посилання", sk: "Otvoriť odkaz" }
    pub fn waiting_sign_in(name: &str) {
        ru: "Жду вход в браузере: {name}…",
        en: "Waiting for the sign-in in the browser: {name}…",
        uk: "Чекаю вхід у браузері: {name}…",
        sk: "Čakám na prihlásenie v prehliadači: {name}…",
    }
    pub fn stub_with(connector: &str, state: &str) {
        ru: "Заглушка плагина: вместо неё работает коннектор {connector} ({state})",
        en: "A plugin's placeholder: the connector {connector} works in its place ({state})",
        uk: "Заглушка плагіна: замість неї працює конектор {connector} ({state})",
        sk: "Zástupca doplnku: namiesto neho funguje konektor {connector} ({state})",
    }
    pub fn stub_without(name: &str) {
        ru: "Заглушка плагина без адреса: подключите коннектор {name} на claude.ai",
        en: "A plugin's placeholder with no address: connect the {name} connector on claude.ai",
        uk: "Заглушка плагіна без адреси: підключіть конектор {name} на claude.ai",
        sk: "Zástupca doplnku bez adresy: pripojte konektor {name} na claude.ai",
    }
    pub fn name_hint() { ru: "Имя", en: "Name", uk: "Назва", sk: "Názov" }
    pub fn how_hint() {
        ru: "Команда (npx -y …) или адрес https://…",
        en: "A command (npx -y …) or an https://… address",
        uk: "Команда (npx -y …) або адреса https://…",
        sk: "Príkaz (npx -y …) alebo adresa https://…",
    }
    pub fn env_hint() {
        ru: "Переменные KEY=value или заголовки Header: value — необязательно",
        en: "Variables KEY=value or headers Header: value, if any",
        uk: "Змінні KEY=value або заголовки Header: value — необов'язково",
        sk: "Premenné KEY=value alebo hlavičky Header: value, ak treba",
    }
    pub fn scope_local() { ru: "Эта папка, только я", en: "This folder, only me", uk: "Ця тека, лише я", sk: "Tento priečinok, len ja" }
    pub fn scope_project() { ru: "Проект (.mcp.json)", en: "Project (.mcp.json)", uk: "Проєкт (.mcp.json)", sk: "Projekt (.mcp.json)" }
    pub fn scope_user() { ru: "Все мои папки", en: "All my folders", uk: "Усі мої теки", sk: "Všetky moje priečinky" }
    pub fn sse() { ru: "SSE", en: "SSE", uk: "SSE", sk: "SSE" }
    pub fn add() { ru: "Добавить", en: "Add", uk: "Додати", sk: "Pridať" }
}
