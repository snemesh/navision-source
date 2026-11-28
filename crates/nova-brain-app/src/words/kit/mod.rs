// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Настроить» says: its title, tabs and where each thing comes from;
//! each tab's own words are in its module.

pub mod connect;
pub mod needs;
pub mod plugins;
pub mod servers;
pub mod skills;
pub mod vet;

use nova_words::lang::Forms;

pub const SKILLS: Forms = Forms {
    ru: ["навык", "навыка", "навыков"],
    en: ["skill", "skills"],
    uk: ["навичка", "навички", "навичок"],
    sk: ["zručnosť", "zručnosti", "zručností"],
};
pub const AGENTS: Forms = Forms {
    ru: ["агент", "агента", "агентов"],
    en: ["agent", "agents"],
    uk: ["агент", "агенти", "агентів"],
    sk: ["agent", "agenti", "agentov"],
};
pub const SERVERS: Forms = Forms {
    ru: ["сервер", "сервера", "серверов"],
    en: ["server", "servers"],
    uk: ["сервер", "сервери", "серверів"],
    sk: ["server", "servery", "serverov"],
};

nova_words::phrases! {
    /// The sidebar's entry and the page's title.
    pub fn kit() { ru: "Настроить", en: "Customize", uk: "Налаштувати", sk: "Prispôsobiť" }
    pub fn about(folder: &str) {
        ru: "Что Claude Code получает в чатах папки {folder}: навыки и команды, плагины и MCP-серверы. \
             Проектные лежат в её .claude, ваши — в ~/.claude.",
        en: "What Claude Code gets in the chats of {folder}: skills and commands, plugins and MCP servers. \
             The project's are in its .claude, yours in ~/.claude.",
        uk: "Що Claude Code отримує в чатах теки {folder}: навички й команди, плагіни та MCP-сервери. \
             Проєктні лежать у її .claude, ваші — у ~/.claude.",
        sk: "Čo Claude Code dostáva v chatoch priečinka {folder}: zručnosti a príkazy, doplnky a MCP servery. \
             Projektové sú v jeho .claude, vaše v ~/.claude.",
    }
    pub fn skills(n: usize) { ru: "Навыки · {n}", en: "Skills · {n}", uk: "Навички · {n}", sk: "Zručnosti · {n}" }
    pub fn plugins(n: usize) { ru: "Плагины · {n}", en: "Plugins · {n}", uk: "Плагіни · {n}", sk: "Doplnky · {n}" }
    pub fn servers(n: usize) { ru: "MCP-серверы · {n}", en: "MCP servers · {n}", uk: "MCP-сервери · {n}", sk: "MCP servery · {n}" }
    /// The tabs while nothing is read yet.
    pub fn skills_tab() { ru: "Навыки", en: "Skills", uk: "Навички", sk: "Zručnosti" }
    pub fn plugins_tab() { ru: "Плагины", en: "Plugins", uk: "Плагіни", sk: "Doplnky" }
    pub fn servers_tab() { ru: "MCP-серверы", en: "MCP servers", uk: "MCP-сервери", sk: "MCP servery" }
    pub fn reading() { ru: "Читаю…", en: "Reading…", uk: "Читаю…", sk: "Čítam…" }
    pub fn from_project() { ru: "проект", en: "project", uk: "проєкт", sk: "projekt" }
    pub fn from_mine() { ru: "мои", en: "mine", uk: "мої", sk: "moje" }
    pub fn from_account() { ru: "claude.ai", en: "claude.ai", uk: "claude.ai", sk: "claude.ai" }
    pub fn from_nova() { ru: "NovaOS", en: "NovaOS", uk: "NovaOS", sk: "NovaOS" }
    /// The fields' names to a screen reader.
    pub fn search() { ru: "Поиск", en: "Search", uk: "Пошук", sk: "Hľadať" }
    pub fn field_market() { ru: "Адрес маркетплейса", en: "Marketplace address", uk: "Адреса маркетплейсу", sk: "Adresa obchodu" }
    pub fn field_skill_source() {
        ru: "Папка, архив или git-адрес навыка",
        en: "The skill's folder, archive or git address",
        uk: "Тека, архів або git-адреса навички",
        sk: "Priečinok, archív alebo git adresa zručnosti",
    }
    pub fn field_skill_name() { ru: "Имя навыка", en: "Skill name", uk: "Назва навички", sk: "Názov zručnosti" }
    pub fn field_server_name() { ru: "Имя сервера", en: "Server name", uk: "Назва сервера", sk: "Názov servera" }
    pub fn field_server_how() { ru: "Команда или адрес", en: "Command or address", uk: "Команда або адреса", sk: "Príkaz alebo adresa" }
    pub fn field_server_env() { ru: "Переменные или заголовки", en: "Variables or headers", uk: "Змінні або заголовки", sk: "Premenné alebo hlavičky" }
    pub fn field_confirm() { ru: "Название для подтверждения", en: "Name to confirm", uk: "Назва для підтвердження", sk: "Názov na potvrdenie" }
}
