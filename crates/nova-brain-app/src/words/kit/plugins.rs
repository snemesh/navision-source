// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Настроить» says on its «Плагины» tab.

nova_words::phrases! {
    pub fn no_plugins() {
        ru: "Плагинов нет. Найдите их в «Каталоге».",
        en: "No plugins. Find some in «Catalog».",
        uk: "Плагінів немає. Знайдіть їх у «Каталозі».",
        sk: "Žiadne doplnky. Nájdite ich v «Katalógu».",
    }
    pub fn plugin_off() { ru: "выключен", en: "off", uk: "вимкнено", sk: "vypnutý" }
    pub fn plugins_note() {
        ru: "Список — как его видит Claude Code этого чата. Включённый или выключенный плагин действует в новых чатах.",
        en: "The list is as this chat's Claude Code sees it. A plugin turned on or off takes effect in new chats.",
        uk: "Список — як його бачить Claude Code цього чату. Увімкнений чи вимкнений плагін діє в нових чатах.",
        sk: "Zoznam je taký, ako ho vidí Claude Code tohto chatu. Zapnutý alebo vypnutý doplnok platí v nových chatoch.",
    }
    pub fn turn(name: &str) { ru: "Плагин {name}", en: "Plugin {name}", uk: "Плагін {name}", sk: "Doplnok {name}" }
    pub fn installed(n: usize) { ru: "Установлены · {n}", en: "Installed · {n}", uk: "Встановлені · {n}", sk: "Nainštalované · {n}" }
    pub fn installed_view() { ru: "Установлены", en: "Installed", uk: "Встановлені", sk: "Nainštalované" }
    pub fn catalog() { ru: "Каталог", en: "Catalog", uk: "Каталог", sk: "Katalóg" }
    pub fn markets_view() { ru: "Маркетплейсы", en: "Marketplaces", uk: "Маркетплейси", sk: "Obchody" }
    pub fn markets_n(n: usize) { ru: "Маркетплейсы · {n}", en: "Marketplaces · {n}", uk: "Маркетплейси · {n}", sk: "Obchody · {n}" }
    pub fn from_account() { ru: "claude.ai", en: "claude.ai", uk: "claude.ai", sk: "claude.ai" }
    pub fn on_account() { ru: "claude.ai", en: "claude.ai", uk: "claude.ai", sk: "claude.ai" }
    pub fn remove() { ru: "Удалить", en: "Remove", uk: "Видалити", sk: "Odstrániť" }
    pub fn really_remove() { ru: "Точно удалить?", en: "Remove it?", uk: "Точно видалити?", sk: "Naozaj odstrániť?" }
    pub fn remove_named(name: &str) { ru: "Удалить {name}", en: "Remove {name}", uk: "Видалити {name}", sk: "Odstrániť {name}" }
    pub fn install() { ru: "Установить", en: "Install", uk: "Встановити", sk: "Inštalovať" }
    pub fn install_named(name: &str) { ru: "Установить {name}", en: "Install {name}", uk: "Встановити {name}", sk: "Inštalovať {name}" }
    pub fn have() { ru: "Установлен", en: "Installed", uk: "Встановлено", sk: "Nainštalovaný" }
    pub fn update() { ru: "Обновить", en: "Update", uk: "Оновити", sk: "Aktualizovať" }
    pub fn update_named(name: &str) { ru: "Обновить {name}", en: "Update {name}", uk: "Оновити {name}", sk: "Aktualizovať {name}" }
    pub fn add_market() { ru: "Добавить", en: "Add", uk: "Додати", sk: "Pridať" }
    pub fn market_hint() {
        ru: "owner/repo, git- или https-адрес, папка",
        en: "owner/repo, a git or https address, a folder",
        uk: "owner/repo, git- або https-адреса, тека",
        sk: "owner/repo, git alebo https adresa, priečinok",
    }
    pub fn no_markets() {
        ru: "Маркетплейсов нет. Добавьте адрес выше.",
        en: "No marketplaces. Add an address above.",
        uk: "Маркетплейсів немає. Додайте адресу вище.",
        sk: "Žiadne obchody. Pridajte adresu vyššie.",
    }
    pub fn search_hint() {
        ru: "Название или описание плагина",
        en: "A plugin's name or description",
        uk: "Назва або опис плагіна",
        sk: "Názov alebo popis doplnku",
    }
    pub fn reading_catalog() {
        ru: "Читаю каталог маркетплейсов…",
        en: "Reading the marketplaces' catalog…",
        uk: "Читаю каталог маркетплейсів…",
        sk: "Čítam katalóg obchodov…",
    }
    pub fn catalog_failed(why: &str) {
        ru: "Каталог не прочитан: {why}",
        en: "The catalog was not read: {why}",
        uk: "Каталог не прочитано: {why}",
        sk: "Katalóg sa neprečítal: {why}",
    }
    pub fn nothing_found() { ru: "Ничего не нашлось.", en: "Nothing found.", uk: "Нічого не знайшлося.", sk: "Nič sa nenašlo." }
    pub fn installing(name: &str) {
        ru: "Проверяю и устанавливаю {name}…",
        en: "Checking and installing {name}…",
        uk: "Перевіряю й встановлюю {name}…",
        sk: "Kontrolujem a inštalujem {name}…",
    }
    pub fn uninstalling(name: &str) { ru: "Удаляю {name}…", en: "Removing {name}…", uk: "Видаляю {name}…", sk: "Odstraňujem {name}…" }
    pub fn adding_market(name: &str) { ru: "Добавляю {name}…", en: "Adding {name}…", uk: "Додаю {name}…", sk: "Pridávam {name}…" }
    pub fn removing_market(name: &str) { ru: "Удаляю {name}…", en: "Removing {name}…", uk: "Видаляю {name}…", sk: "Odstraňujem {name}…" }
    pub fn updating_market(name: &str) { ru: "Обновляю {name}…", en: "Updating {name}…", uk: "Оновлюю {name}…", sk: "Aktualizujem {name}…" }
}

/// How many plugins found in the catalog.
pub fn found(n: usize) -> String {
    let forms = nova_words::lang::Forms {
        ru: ["плагин", "плагина", "плагинов"],
        en: ["plugin", "plugins"],
        uk: ["плагін", "плагіни", "плагінів"],
        sk: ["doplnok", "doplnky", "doplnkov"],
    };
    forms.count(n)
}

/// How many installed a plugin.
pub fn installs(n: u64) -> String {
    let forms = nova_words::lang::Forms {
        ru: ["установка", "установки", "установок"],
        en: ["install", "installs"],
        uk: ["встановлення", "встановлення", "встановлень"],
        sk: ["inštalácia", "inštalácie", "inštalácií"],
    };
    forms.count(n as usize)
}

/// The marketplaces' chip: with their count once listed.
pub fn markets(n: Option<usize>) -> String {
    n.map_or_else(|| markets_view().to_string(), markets_n)
}
