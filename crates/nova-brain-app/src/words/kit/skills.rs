// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Настроить» says on its «Навыки» tab.

use nova_words::lang::Forms;

pub const INSTALLS: Forms = Forms {
    ru: ["установка", "установки", "установок"],
    en: ["install", "installs"],
    uk: ["встановлення", "встановлення", "встановлень"],
    sk: ["inštalácia", "inštalácie", "inštalácií"],
};
pub const FILES: Forms = Forms {
    ru: ["файл", "файла", "файлов"],
    en: ["file", "files"],
    uk: ["файл", "файли", "файлів"],
    sk: ["súbor", "súbory", "súborov"],
};

nova_words::phrases! {
    pub fn open_file() { ru: "Открыть", en: "Open", uk: "Відкрити", sk: "Otvoriť" }
    pub fn no_skills() {
        ru: "Навыков нет. Навык — папка с SKILL.md в .claude/skills проекта или в ~/.claude/skills.",
        en: "No skills. A skill is a folder with SKILL.md in the project's .claude/skills or in ~/.claude/skills.",
        uk: "Навичок немає. Навичка — тека з SKILL.md у .claude/skills проєкту або в ~/.claude/skills.",
        sk: "Žiadne zručnosti. Zručnosť je priečinok so SKILL.md v .claude/skills projektu alebo v ~/.claude/skills.",
    }
    pub fn search_hint() {
        ru: "Найти навык: среди своих и в каталогах (Enter)",
        en: "Find a skill: among yours and in catalogs (Enter)",
        uk: "Знайти навичку: серед своїх і в каталогах (Enter)",
        sk: "Nájsť zručnosť: medzi vašimi a v katalógoch (Enter)",
    }
    pub fn new_skill() { ru: "Новый навык", en: "New skill", uk: "Нова навичка", sk: "Nová zručnosť" }
    pub fn install() { ru: "Установить", en: "Install", uk: "Встановити", sk: "Inštalovať" }
    pub fn name_hint() { ru: "имя-навыка", en: "skill-name", uk: "назва-навички", sk: "nazov-zrucnosti" }
    pub fn source_hint() {
        ru: "Папка, архив (.zip, .skill, .tar.gz) или git-адрес",
        en: "A folder, an archive (.zip, .skill, .tar.gz) or a git address",
        uk: "Тека, архів (.zip, .skill, .tar.gz) або git-адреса",
        sk: "Priečinok, archív (.zip, .skill, .tar.gz) alebo git adresa",
    }
    pub fn to_project() { ru: "В проект", en: "To project", uk: "У проєкт", sk: "Do projektu" }
    pub fn to_mine() { ru: "Мне", en: "For me", uk: "Мені", sk: "Pre mňa" }
    pub fn new_note() {
        ru: "«В проект» — в .claude/skills папки чата, «Мне» — в ~/.claude/skills. SKILL.md откроется в Редакторе.",
        en: "«To project»: the chat folder's .claude/skills; «For me»: ~/.claude/skills. SKILL.md opens in the Editor.",
        uk: "«У проєкт» — у .claude/skills теки чату, «Мені» — у ~/.claude/skills. SKILL.md відкриється в Редакторі.",
        sk: "«Do projektu» — do .claude/skills priečinka chatu, «Pre mňa» — do ~/.claude/skills. SKILL.md sa otvorí v Editore.",
    }
    pub fn install_note() {
        ru: "Чужой навык — чужой код: перед установкой покажу, что внутри, и спрошу.",
        en: "Somebody else's skill is somebody else's code: what is inside is shown before it is installed.",
        uk: "Чужа навичка — чужий код: перед встановленням покажу, що всередині, і спитаю.",
        sk: "Cudzia zručnosť je cudzí kód: pred inštaláciou ukážem, čo je vnútri, a opýtam sa.",
    }
    pub fn remove() { ru: "Удалить", en: "Remove", uk: "Видалити", sk: "Odstrániť" }
    pub fn remove_ask(name: &str) {
        ru: "Удалить {name} в корзину?",
        en: "Move {name} to the trash?",
        uk: "Видалити {name} у кошик?",
        sk: "Presunúť {name} do koša?",
    }
    pub fn keep() { ru: "Нет", en: "No", uk: "Ні", sk: "Nie" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn creating(name: &str) { ru: "Создаю {name}…", en: "Making {name}…", uk: "Створюю {name}…", sk: "Vytváram {name}…" }
    pub fn fetching(what: &str) { ru: "Загружаю {what}…", en: "Fetching {what}…", uk: "Завантажую {what}…", sk: "Sťahujem {what}…" }
    pub fn installing(name: &str) { ru: "Устанавливаю {name}…", en: "Installing {name}…", uk: "Встановлюю {name}…", sk: "Inštalujem {name}…" }
    pub fn removing(name: &str) { ru: "Удаляю {name}…", en: "Removing {name}…", uk: "Видаляю {name}…", sk: "Odstraňujem {name}…" }
    pub fn looking(name: &str) { ru: "Открываю {name}…", en: "Opening {name}…", uk: "Відкриваю {name}…", sk: "Otváram {name}…" }
    pub fn created(name: &str) {
        ru: "Навык {name} создан, SKILL.md открыт в Редакторе",
        en: "Skill {name} made; its SKILL.md is open in the Editor",
        uk: "Навичку {name} створено, SKILL.md відкрито в Редакторі",
        sk: "Zručnosť {name} je vytvorená, SKILL.md je otvorený v Editore",
    }
    pub fn installed_project(name: &str) {
        ru: "Навык {name} установлен в проект: его получат новые чаты папки",
        en: "Skill {name} is installed in the project: the folder's new chats get it",
        uk: "Навичку {name} встановлено в проєкт: її отримають нові чати теки",
        sk: "Zručnosť {name} je nainštalovaná do projektu: dostanú ju nové chaty priečinka",
    }
    pub fn installed_mine(name: &str) {
        ru: "Навык {name} установлен вам: его получат ваши новые чаты",
        en: "Skill {name} is installed for you: your new chats get it",
        uk: "Навичку {name} встановлено вам: її отримають ваші нові чати",
        sk: "Zručnosť {name} je nainštalovaná pre vás: dostanú ju vaše nové chaty",
    }
    pub fn removed(name: &str) {
        ru: "Навык {name} в корзине",
        en: "Skill {name} is in the trash",
        uk: "Навичка {name} у кошику",
        sk: "Zručnosť {name} je v koši",
    }
    pub fn in_catalogs() { ru: "В каталогах", en: "In catalogs", uk: "У каталогах", sk: "V katalógoch" }
    pub fn searching() { ru: "Ищу в каталогах…", en: "Searching the catalogs…", uk: "Шукаю в каталогах…", sk: "Hľadám v katalógoch…" }
    pub fn nothing_found() {
        ru: "В каталогах ничего не нашлось",
        en: "Nothing found in the catalogs",
        uk: "У каталогах нічого не знайшлося",
        sk: "V katalógoch sa nič nenašlo",
    }
    pub fn catalog_failed(name: &str, why: &str) { ru: "{name}: {why}", en: "{name}: {why}", uk: "{name}: {why}", sk: "{name}: {why}" }
    pub fn press_enter() {
        ru: "Enter — искать и в каталогах: anthropics/skills, маркетплейсы плагинов, skills.sh",
        en: "Enter searches the catalogs too: anthropics/skills, plugin marketplaces, skills.sh",
        uk: "Enter — шукати й у каталогах: anthropics/skills, маркетплейси плагінів, skills.sh",
        sk: "Enter hľadá aj v katalógoch: anthropics/skills, obchody s doplnkami, skills.sh",
    }
    pub fn look() { ru: "Посмотреть", en: "View", uk: "Переглянути", sk: "Pozrieť" }
    pub fn back() { ru: "Назад", en: "Back", uk: "Назад", sk: "Späť" }
    pub fn choose(origin: &str) {
        ru: "В {origin} несколько навыков — какой установить?",
        en: "{origin} has several skills: which one to install?",
        uk: "У {origin} кілька навичок — яку встановити?",
        sk: "{origin} má viac zručností: ktorú nainštalovať?",
    }
    pub fn files_tab() { ru: "Файлы", en: "Files", uk: "Файли", sk: "Súbory" }
    pub fn script() { ru: "скрипт", en: "script", uk: "скрипт", sk: "skript" }
    pub fn scripts_note(n: usize) {
        ru: "Скриптов внутри: {n}. Это чужой код, и Claude сможет его запускать — перед установкой его проверят.",
        en: "Scripts inside: {n}. It is somebody else's code that Claude may run; it is checked before it is installed.",
        uk: "Скриптів усередині: {n}. Це чужий код, і Claude зможе його запускати — перед встановленням його перевірять.",
        sk: "Skriptov vnútri: {n}. Je to cudzí kód, ktorý môže Claude spúšťať; pred inštaláciou sa skontroluje.",
    }
    pub fn no_scripts() {
        ru: "Скриптов нет: только текст для Claude. Он всё равно может просить о чём угодно — прочитайте.",
        en: "No scripts: only text for Claude. It may still ask for anything, so read it.",
        uk: "Скриптів немає: лише текст для Claude. Він однаково може просити будь-що — прочитайте.",
        sk: "Žiadne skripty: len text pre Clauda. Aj tak môže žiadať čokoľvek, prečítajte si ho.",
    }
    pub fn no_match(q: &str) { ru: "Среди ваших нет «{q}»", en: "None of yours match «{q}»", uk: "Серед ваших немає «{q}»", sk: "Medzi vašimi nie je «{q}»" }
    /// The screen reader's names of the tab's controls.
    pub fn look_at(name: &str) { ru: "Посмотреть {name}", en: "View {name}", uk: "Переглянути {name}", sk: "Pozrieť {name}" }
    pub fn remove_named(name: &str) { ru: "Удалить {name}", en: "Remove {name}", uk: "Видалити {name}", sk: "Odstrániť {name}" }
    pub fn install_named(name: &str) { ru: "Установить {name}", en: "Install {name}", uk: "Встановити {name}", sk: "Inštalovať {name}" }
}
