// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the composer offers: the questions of an empty chat and the
//! commands after `/`.

use nova_words::lang::{Forms, Text};

/// The questions an empty chat offers when the machine says nothing.
const USUAL: [Text; 4] = [
    Text { ru: "Какие у меня проекты?", en: "What projects do I have?", uk: "Які в мене проєкти?", sk: "Aké mám projekty?" },
    Text { ru: "Что сейчас грузит сервер?", en: "What is loading the server now?", uk: "Що зараз навантажує сервер?", sk: "Čo teraz zaťažuje server?" },
    Text {
        ru: "Поставь Docker и проверь, что он работает",
        en: "Install Docker and check that it works",
        uk: "Встанови Docker і перевір, що він працює",
        sk: "Nainštaluj Docker a over, že funguje",
    },
    Text { ru: "Что изменилось в git за сегодня?", en: "What changed in git today?", uk: "Що змінилося в git за сьогодні?", sk: "Čo sa dnes zmenilo v gite?" },
];

/// The questions an empty chat offers when the machine says nothing.
pub fn usual() -> [&'static str; 4] {
    USUAL.map(|q| q.get())
}

const PACKAGES: Forms = Forms {
    ru: ["пакет", "пакета", "пакетов"],
    en: ["package", "packages"],
    uk: ["пакет", "пакети", "пакетів"],
    sk: ["balík", "balíky", "balíkov"],
};
const FILES: Forms = Forms { ru: ["файл", "файла", "файлов"], en: ["file", "files"], uk: ["файл", "файли", "файлів"], sk: ["súbor", "súbory", "súborov"] };

/// «Обнови систему: 23 пакета».
pub fn upgrade(n: usize) -> String {
    upgrade_label(&PACKAGES.count(n))
}

/// «Что не закоммичено в NovaOS (3 файла)?».
pub fn uncommitted(project: &str, n: usize) -> String {
    uncommitted_label(project, &FILES.count(n))
}

nova_words::phrases! {
    pub fn unit_failed(name: &str) {
        ru: "Почему упала служба {name}?",
        en: "Why did {name} fail?",
        uk: "Чому впала служба {name}?",
        sk: "Prečo zlyhala služba {name}?",
    }
    pub fn units_failed(name: &str, more: usize) {
        ru: "Почему упала служба {name} (и ещё {more})?",
        en: "Why did {name} fail (and {more} more)?",
        uk: "Чому впала служба {name} (і ще {more})?",
        sk: "Prečo zlyhala služba {name} (a ďalšie {more})?",
    }
    pub fn unit_failed_ask(unit: &str) {
        ru: "Служба {unit} упала (systemctl --failed). Разберись, почему, и скажи, как починить. Без моего согласия ничего не меняй.",
        en: "Service {unit} failed (systemctl --failed). Find out why and tell me how to fix it. Change nothing without my consent.",
        uk: "Служба {unit} впала (systemctl --failed). Розберися, чому, і скажи, як полагодити. Без моєї згоди нічого не змінюй.",
        sk: "Služba {unit} zlyhala (systemctl --failed). Zisti prečo a povedz, ako ju opraviť. Bez môjho súhlasu nič nemeň.",
    }
    pub fn disk_full(mount: &str, used: u8) {
        ru: "Что занимает место на {mount} ({used}%)?",
        en: "What takes the space on {mount} ({used}%)?",
        uk: "Що займає місце на {mount} ({used}%)?",
        sk: "Čo zaberá miesto na {mount} ({used} %)?",
    }
    pub fn disk_full_ask(mount: &str, used: u8) {
        ru: "Диск {mount} заполнен на {used}%. Найди, что занимает больше всего места, и предложи, что можно безопасно удалить.",
        en: "Disk {mount} is {used}% full. Find what takes the most space and suggest what can be removed safely.",
        uk: "Диск {mount} заповнений на {used}%. Знайди, що займає найбільше місця, і запропонуй, що можна безпечно видалити.",
        sk: "Disk {mount} je plný na {used} %. Nájdi, čo zaberá najviac miesta, a navrhni, čo sa dá bezpečne odstrániť.",
    }
    fn upgrade_label(packages: &str) {
        ru: "Обнови систему: {packages}",
        en: "Update the system: {packages}",
        uk: "Онови систему: {packages}",
        sk: "Aktualizuj systém: {packages}",
    }
    pub fn upgrade_ask() {
        ru: "Покажи, какие пакеты можно обновить, и обнови их.",
        en: "Show which packages can be updated, and update them.",
        uk: "Покажи, які пакети можна оновити, і онови їх.",
        sk: "Ukáž, ktoré balíky sa dajú aktualizovať, a aktualizuj ich.",
    }
    fn uncommitted_label(project: &str, files: &str) {
        ru: "Что не закоммичено в {project} ({files})?",
        en: "What is not committed in {project} ({files})?",
        uk: "Що не закомічено в {project} ({files})?",
        sk: "Čo nie je commitnuté v {project} ({files})?",
    }
    pub fn uncommitted_ask(project: &str) {
        ru: "В проекте {project} есть незакоммиченные изменения. Покажи, что поменялось, и предложи сообщение коммита.",
        en: "Project {project} has uncommitted changes. Show what changed and suggest a commit message.",
        uk: "У проєкті {project} є незакомічені зміни. Покажи, що змінилося, і запропонуй повідомлення коміту.",
        sk: "Projekt {project} má necommitnuté zmeny. Ukáž, čo sa zmenilo, a navrhni správu commitu.",
    }
    pub fn busy_ask() {
        ru: "Что сейчас грузит сервер? Покажи самые тяжёлые процессы.",
        en: "What is loading the server now? Show the heaviest processes.",
        uk: "Що зараз навантажує сервер? Покажи найважчі процеси.",
        sk: "Čo teraz zaťažuje server? Ukáž najťažšie procesy.",
    }
    pub fn aside_needs_chat() {
        ru: "Вопрос между делом задают в открытом чате: он отвечает по его разговору",
        en: "A side question is asked in an open chat: it answers from that conversation",
        uk: "Питання між іншим ставлять у відкритому чаті: він відповідає за його розмовою",
        sk: "Otázka bokom sa kladie v otvorenom chate: odpovedá z jeho rozhovoru",
    }
    pub fn summary_empty() {
        ru: "Модель вернула пустой итог — нажмите «Обновить»",
        en: "The model gave an empty summary — press «Refresh»",
        uk: "Модель повернула порожній підсумок — натисніть «Оновити»",
        sk: "Model vrátil prázdne zhrnutie — stlačte «Obnoviť»",
    }
}

/// The words after `/` that find a command besides its English name, and
/// what it does, as the list says.
pub mod commands {
    use nova_words::lang::Text;

    pub const NEW: Text = Text { ru: "новый", en: "new", uk: "новий", sk: "nový" };
    pub const MODEL: Text = Text { ru: "модель", en: "model", uk: "модель", sk: "model" };
    pub const ASK: Text = Text { ru: "спрашивать", en: "ask", uk: "питати", sk: "pýtať" };
    pub const AUTO: Text = Text { ru: "сам", en: "auto", uk: "сам", sk: "sám" };
    pub const FOLDER: Text = Text { ru: "папка", en: "folder", uk: "тека", sk: "priečinok" };
    pub const ATTACH: Text = Text { ru: "файлы", en: "attach", uk: "файли", sk: "súbory" };
    pub const STOP: Text = Text { ru: "стоп", en: "stop", uk: "стоп", sk: "stop" };
    pub const RETRY: Text = Text { ru: "повторить", en: "retry", uk: "повторити", sk: "zopakovať" };
    pub const TALK: Text = Text { ru: "разговор", en: "talk", uk: "розмова", sk: "rozhovor" };
    pub const PROFILES: Text = Text { ru: "профили", en: "profiles", uk: "профілі", sk: "profily" };
    pub const MCP: Text = Text { ru: "серверы", en: "mcp", uk: "сервери", sk: "servery" };
    pub const PLUGINS: Text = Text { ru: "плагины", en: "plugins", uk: "плагіни", sk: "doplnky" };
    pub const SKILLS: Text = Text { ru: "навыки", en: "skills", uk: "навички", sk: "zručnosti" };

    nova_words::phrases! {
        pub fn new() { ru: "Новый чат", en: "New chat", uk: "Новий чат", sk: "Nový chat" }
        pub fn model() { ru: "Выбрать модель", en: "Choose a model", uk: "Вибрати модель", sk: "Vybrať model" }
        pub fn ask() { ru: "Спрашивать перед действиями", en: "Ask before acting", uk: "Питати перед діями", sk: "Pýtať sa pred krokmi" }
        pub fn auto() { ru: "Действовать без вопросов", en: "Act without asking", uk: "Діяти без питань", sk: "Konať bez otázok" }
        pub fn folder() { ru: "Папка нового чата", en: "The new chat's folder", uk: "Тека нового чату", sk: "Priečinok nového chatu" }
        pub fn attach() { ru: "Прикрепить файлы", en: "Attach files", uk: "Прикріпити файли", sk: "Priložiť súbory" }
        pub fn stop() { ru: "Остановить агента", en: "Stop the agent", uk: "Зупинити агента", sk: "Zastaviť agenta" }
        pub fn retry() { ru: "Отправить последнее ещё раз", en: "Send the last one again", uk: "Надіслати останнє ще раз", sk: "Poslať posledné znova" }
        pub fn talk() { ru: "Разговор голосом", en: "Talk by voice", uk: "Розмова голосом", sk: "Rozhovor hlasom" }
        pub fn profiles() { ru: "Профили моделей", en: "Model profiles", uk: "Профілі моделей", sk: "Profily modelov" }
        pub fn mcp() {
            ru: "MCP-серверы: войти, переподключить, добавить",
            en: "MCP servers: sign in, reconnect, add",
            uk: "MCP-сервери: увійти, перепідключити, додати",
            sk: "MCP servery: prihlásiť, znova pripojiť, pridať",
        }
        pub fn plugins() {
            ru: "Плагины и маркетплейсы: найти, поставить, включить",
            en: "Plugins and marketplaces: find, install, turn on",
            uk: "Плагіни й маркетплейси: знайти, встановити, увімкнути",
            sk: "Doplnky a obchody: nájsť, nainštalovať, zapnúť",
        }
        pub fn skills() {
            ru: "Навыки: создать, установить, найти",
            en: "Skills: create, install, find",
            uk: "Навички: створити, встановити, знайти",
            sk: "Zručnosti: vytvoriť, nainštalovať, nájsť",
        }
    }
}

/// The CLI's own commands and where a skill of the `/` list comes from.
pub mod skills {
    nova_words::phrases! {
        pub fn compact() {
            ru: "Сжать разговор в сводку",
            en: "Compact the conversation into a summary",
            uk: "Стиснути розмову в зведення",
            sk: "Zhrnúť rozhovor do súhrnu",
        }
        pub fn code_review() { ru: "Ревью изменений ветки", en: "Review the branch's changes", uk: "Рев'ю змін гілки", sk: "Revízia zmien vetvy" }
        pub fn security_review() {
            ru: "Проверить изменения на уязвимости",
            en: "Check the changes for vulnerabilities",
            uk: "Перевірити зміни на вразливості",
            sk: "Skontrolovať zmeny na zraniteľnosti",
        }
        pub fn init() {
            ru: "Написать CLAUDE.md для проекта",
            en: "Write CLAUDE.md for the project",
            uk: "Написати CLAUDE.md для проєкту",
            sk: "Napísať CLAUDE.md pre projekt",
        }
        pub fn btw() {
            ru: "Вопрос между делом: ответ не войдёт в разговор",
            en: "A side question: its answer stays out of the conversation",
            uk: "Питання між іншим: відповідь не ввійде в розмову",
            sk: "Otázka bokom: odpoveď zostane mimo rozhovoru",
        }
        pub fn project() { ru: "проект", en: "project", uk: "проєкт", sk: "projekt" }
        pub fn mine() { ru: "мои", en: "mine", uk: "мої", sk: "moje" }
        pub fn cli() { ru: "Claude Code", en: "Claude Code", uk: "Claude Code", sk: "Claude Code" }
        pub fn account() { ru: "claude.ai", en: "claude.ai", uk: "claude.ai", sk: "claude.ai" }
        /// A command that works only in Claude Code's own terminal.
        pub fn terminal() { ru: "только в терминале", en: "terminal only", uk: "лише в терміналі", sk: "len v termináli" }
        /// The `/` list's groups.
        pub fn group_window() { ru: "Помощник", en: "Assistant", uk: "Помічник", sk: "Pomocník" }
        pub fn group_skills() { ru: "Навыки", en: "Skills", uk: "Навички", sk: "Zručnosti" }
        pub fn group_plugins() { ru: "Плагины", en: "Plugins", uk: "Плагіни", sk: "Doplnky" }
    }
}

/// Chats and projects in the `@` list ([`crate::complete::mention`]): the
/// tag at a row's right and the word of the mention put in the draft.
pub mod mentions {
    nova_words::phrases! {
        pub fn chat() { ru: "чат", en: "chat", uk: "чат", sk: "chat" }
        pub fn project() { ru: "проект", en: "project", uk: "проєкт", sk: "projekt" }
    }
}
