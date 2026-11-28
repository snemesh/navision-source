// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the «Изменения» and PR panes say: the bar's buttons, the agent's
//! drafts, the commit's author, the pull request and its checks.

use nova_words::lang::Forms;

/// «12 строк без изменений».
pub const LINES: Forms = Forms {
    ru: ["строка", "строки", "строк"],
    en: ["line", "lines"],
    uk: ["рядок", "рядки", "рядків"],
    sk: ["riadok", "riadky", "riadkov"],
};
/// «Ревью · 3 слова»: the review's comments.
pub const WORDS: Forms = Forms {
    ru: ["слово", "слова", "слов"],
    en: ["comment", "comments"],
    uk: ["коментар", "коментарі", "коментарів"],
    sk: ["komentár", "komentáre", "komentárov"],
};
/// «2 прошли, 1 упала, 1 идёт»: the checks by how they went.
pub const PASSED: Forms = Forms {
    ru: ["прошла", "прошли", "прошли"],
    en: ["passed", "passed"],
    uk: ["пройшла", "пройшли", "пройшли"],
    sk: ["prešla", "prešli", "prešlo"],
};
pub const FAILED: Forms = Forms {
    ru: ["упала", "упали", "упали"],
    en: ["failed", "failed"],
    uk: ["впала", "впали", "впали"],
    sk: ["zlyhala", "zlyhali", "zlyhalo"],
};
pub const PENDING: Forms = Forms { ru: ["идёт", "идут", "идут"], en: ["running", "running"], uk: ["іде", "ідуть", "ідуть"], sk: ["beží", "bežia", "beží"] };

nova_words::phrases! {
    pub fn name() { ru: "Имя", en: "Name", uk: "Ім'я", sk: "Meno" }
    pub fn name_hint() {
        ru: "Как в коммитах: Имя Фамилия",
        en: "As in commits: First Last",
        uk: "Як у комітах: Ім'я Прізвище",
        sk: "Ako v commitoch: Meno Priezvisko",
    }
    pub fn email() { ru: "Почта", en: "Email", uk: "Пошта", sk: "E-mail" }
    pub fn email_hint() { ru: "имя@домен", en: "name@domain", uk: "ім'я@домен", sk: "meno@doména" }
    pub fn this_repo() { ru: "Этот репозиторий", en: "This repository", uk: "Цей репозиторій", sk: "Tento repozitár" }
    pub fn all_repos() { ru: "Все репозитории", en: "All repositories", uk: "Усі репозиторії", sk: "Všetky repozitáre" }
    pub fn author_head() {
        ru: "Автор коммитов — git не знает, кто коммитит",
        en: "The commits' author: git does not know who commits",
        uk: "Автор комітів — git не знає, хто комітить",
        sk: "Autor commitov: git nevie, kto commituje",
    }
    pub fn to_repo_config() {
        ru: "Запишется в .git/config этого репозитория",
        en: "Goes to this repository's .git/config",
        uk: "Запишеться в .git/config цього репозиторію",
        sk: "Zapíše sa do .git/config tohto repozitára",
    }
    pub fn to_global_config() {
        ru: "Запишется в ~/.gitconfig: для всех репозиториев без своего автора",
        en: "Goes to ~/.gitconfig: for all repositories without their own author",
        uk: "Запишеться в ~/.gitconfig: для всіх репозиторіїв без свого автора",
        sk: "Zapíše sa do ~/.gitconfig: pre všetky repozitáre bez vlastného autora",
    }
    pub fn filled_in(from: &str, note: &str) {
        ru: "Подставлено {from}. {note}",
        en: "Filled in {from}. {note}",
        uk: "Підставлено {from}. {note}",
        sk: "Doplnené {from}. {note}",
    }
    pub fn save_commit() { ru: "Сохранить и закоммитить", en: "Save and commit", uk: "Зберегти й закомітити", sk: "Uložiť a commitnúť" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn changes() { ru: "Изменения", en: "Changes", uk: "Зміни", sk: "Zmeny" }
    pub fn set_author() { ru: "Задать автора", en: "Set the author", uk: "Задати автора", sk: "Nastaviť autora" }
    pub fn author_repo() {
        ru: "Автор для этого репозитория",
        en: "Author for this repository",
        uk: "Автор для цього репозиторію",
        sk: "Autor pre tento repozitár",
    }
    pub fn author_all() {
        ru: "Автор для всех репозиториев",
        en: "Author for all repositories",
        uk: "Автор для всіх репозиторіїв",
        sk: "Autor pre všetky repozitáre",
    }
    pub fn author_field(field: &str) { ru: "Автор: {field}", en: "Author: {field}", uk: "Автор: {field}", sk: "Autor: {field}" }
    pub fn reading_changes() { ru: "Читаю изменения…", en: "Reading the changes…", uk: "Читаю зміни…", sk: "Čítam zmeny…" }
    pub fn changes_failed() { ru: "Изменения не прочитаны", en: "The changes were not read", uk: "Зміни не прочитано", sk: "Zmeny sa neprečítali" }
    pub fn no_changes() { ru: "Изменений пока нет", en: "No changes yet", uk: "Змін поки немає", sk: "Zatiaľ žiadne zmeny" }
    pub fn no_lines() {
        ru: "Строк для показа нет: двоичный файл или только права",
        en: "No lines to show: a binary file or permissions only",
        uk: "Рядків для показу немає: двійковий файл або лише права",
        sk: "Žiadne riadky na zobrazenie: binárny súbor alebo len práva",
    }
    pub fn unchanged(lines: &str) { ru: "⋯ {lines} без изменений", en: "⋯ {lines} unchanged", uk: "⋯ {lines} без змін", sk: "⋯ {lines} bez zmien" }
    pub fn cut_change() {
        ru: "… изменение длиннее 64 КБ: показано начало",
        en: "… the change is over 64 KB: its start is shown",
        uk: "… зміна довша за 64 КБ: показано початок",
        sk: "… zmena je dlhšia ako 64 KB: zobrazený je začiatok",
    }
    pub fn agent_writes() { ru: "Агент пишет…", en: "The agent is writing…", uk: "Агент пише…", sk: "Agent píše…" }
    pub fn commit() { ru: "Коммит", en: "Commit", uk: "Коміт", sk: "Commit" }
    pub fn push() { ru: "Отправить", en: "Push", uk: "Надіслати", sk: "Odoslať" }
    pub fn create_pr() { ru: "Создать PR", en: "Create PR", uk: "Створити PR", sk: "Vytvoriť PR" }
    pub fn preview(label: &str) { ru: "Превью · {label}", en: "Preview · {label}", uk: "Превʼю · {label}", sk: "Náhľad · {label}" }
    pub fn commit_draft() {
        ru: "Сообщение коммита — от агента",
        en: "Commit message, from the agent",
        uk: "Повідомлення коміту — від агента",
        sk: "Správa commitu od agenta",
    }
    pub fn commit_confirm() { ru: "Закоммитить", en: "Commit", uk: "Закомітити", sk: "Commitnúť" }
    pub fn pr_draft(base: &str, branch: &str) {
        ru: "PR в {base} из {branch} — от агента",
        en: "PR into {base} from {branch}, from the agent",
        uk: "PR в {base} з {branch} — від агента",
        sk: "PR do {base} z {branch} od agenta",
    }
    pub fn retry() { ru: "Повторить", en: "Retry", uk: "Повторити", sk: "Zopakovať" }
    pub fn not_read() { ru: "Не прочитал", en: "Not read", uk: "Не прочитав", sk: "Neprečítané" }
    pub fn not_committed() { ru: "Коммит не сделан", en: "Not committed", uk: "Коміт не зроблено", sk: "Necommitnuté" }
    pub fn pr_not_created() { ru: "PR не создан", en: "PR not created", uk: "PR не створено", sk: "PR sa nevytvoril" }
    pub fn not_pushed() { ru: "Не отправлено", en: "Not pushed", uk: "Не надіслано", sk: "Neodoslané" }
    pub fn log_not_read() { ru: "Журнал не прочитан", en: "The log was not read", uk: "Журнал не прочитано", sk: "Záznam sa neprečítal" }
    pub fn author_not_set() { ru: "Автор не задан", en: "The author was not set", uk: "Автора не задано", sk: "Autor sa nenastavil" }
    pub fn pr_no_chat() {
        ru: "PR показывает ветку сессии: начните чат, и панель прочитает её",
        en: "The PR pane shows the session's branch: start a chat, and the pane reads it",
        uk: "PR показує гілку сесії: почніть чат, і панель прочитає її",
        sk: "PR ukazuje vetvu relácie: začnite chat a panel ju prečíta",
    }
    pub fn refresh() { ru: "Обновить", en: "Refresh", uk: "Оновити", sk: "Obnoviť" }
    pub fn open_github() { ru: "Открыть на GitHub", en: "Open on GitHub", uk: "Відкрити на GitHub", sk: "Otvoriť na GitHube" }
    pub fn open() { ru: "Открыть", en: "Open", uk: "Відкрити", sk: "Otvoriť" }
    pub fn review(words: &str) { ru: "Ревью · {words}", en: "Review · {words}", uk: "Рев'ю · {words}", sk: "Revízia · {words}" }
    pub fn no_checks() { ru: "Проверок нет", en: "No checks", uk: "Перевірок немає", sk: "Žiadne kontroly" }
    pub fn checks(parts: &str) { ru: "Проверки · {parts}", en: "Checks · {parts}", uk: "Перевірки · {parts}", sk: "Kontroly · {parts}" }
    pub fn waiting_end() { ru: " · жду конца", en: " · waiting for the end", uk: " · чекаю кінця", sk: " · čakám na koniec" }
    pub fn approved() { ru: "одобрен", en: "approved", uk: "схвалено", sk: "schválený" }
    pub fn changes_asked() { ru: "просят правки", en: "changes requested", uk: "просять правки", sk: "žiadajú zmeny" }
    pub fn review_waits() { ru: "ждёт ревью", en: "waiting for review", uk: "чекає рев'ю", sk: "čaká na revíziu" }
    pub fn fix() { ru: "Починить", en: "Fix", uk: "Полагодити", sk: "Opraviť" }
    pub fn approved_by() { ru: " · одобрил", en: " · approved", uk: " · схвалив", sk: " · schválil" }
    pub fn asks_changes() { ru: " · просит правки", en: " · asks for changes", uk: " · просить правки", sk: " · žiada zmeny" }
    pub fn no_origin() {
        ru: "У репозитория нет удалённого (origin): PR открыть некуда. Добавьте его — git remote add origin …",
        en: "The repository has no remote (origin): there is nowhere to open a PR. Add one: git remote add origin …",
        uk: "У репозиторію немає віддаленого (origin): PR відкрити нікуди. Додайте його — git remote add origin …",
        sk: "Repozitár nemá vzdialený (origin): PR nie je kam otvoriť. Pridajte ho: git remote add origin …",
    }
    pub fn detached() {
        ru: "HEAD отсоединён: PR открывается от ветки",
        en: "HEAD is detached: a PR opens from a branch",
        uk: "HEAD від'єднано: PR відкривається від гілки",
        sk: "HEAD je odpojený: PR sa otvára z vetvy",
    }
    pub fn no_pr_yet(branch: &str) {
        ru: "У ветки {branch} ещё нет PR: «Создать PR» — в «Изменениях»",
        en: "Branch {branch} has no PR yet: «Create PR» is in «Changes»",
        uk: "У гілки {branch} ще немає PR: «Створити PR» — у «Змінах»",
        sk: "Vetva {branch} ešte nemá PR: «Vytvoriť PR» je v «Zmenách»",
    }
}

// «Ревью» over «Изменения»; «Влить», «Готов к ревью», «В архив» and the
// switches of what goes by itself in «PR».
nova_words::phrases! {
    pub fn review_it() { ru: "Ревью", en: "Review", uk: "Рев'ю", sk: "Revízia" }
    pub fn reviewing() { ru: "Агент смотрит…", en: "The agent looks…", uk: "Агент дивиться…", sk: "Agent pozerá…" }
    pub fn found_on(line: u32, what: &str) {
        ru: "{what} · строка {line}",
        en: "{what} · line {line}",
        uk: "{what} · рядок {line}",
        sk: "{what} · riadok {line}",
    }
    pub fn merge() { ru: "Влить", en: "Merge", uk: "Злити", sk: "Zlúčiť" }
    pub fn ready() { ru: "Готов к ревью", en: "Ready for review", uk: "Готовий до рев'ю", sk: "Pripravené na revíziu" }
    pub fn to_archive() { ru: "В архив", en: "Archive", uk: "В архів", sk: "Do archívu" }
    pub fn merged_archive() {
        ru: "PR влит. Чат можно убрать в архив: он останется в «Задачах»",
        en: "The PR is merged. The chat can go to the archive: it stays in «Tasks»",
        uk: "PR злитий. Чат можна прибрати в архів: він лишиться в «Задачах»",
        sk: "PR je zlúčené. Chat môže ísť do archívu: zostane v «Úlohách»",
    }
    pub fn autopilot() { ru: "Само", en: "By itself", uk: "Само", sk: "Samo" }
    pub fn auto_merge() {
        ru: "Влить, когда проверки пройдут",
        en: "Merge when the checks pass",
        uk: "Злити, коли перевірки пройдуть",
        sk: "Zlúčiť, keď kontroly prejdú",
    }
    pub fn auto_fix() {
        ru: "Чинить упавшие проверки и ревью",
        en: "Fix failed checks and review",
        uk: "Лагодити перевірки, що впали, і рев'ю",
        sk: "Opravovať zlyhané kontroly a revíziu",
    }
    pub fn auto_while() {
        ru: "Пока этот чат открыт в Помощнике",
        en: "While this chat is open in the Assistant",
        uk: "Поки цей чат відкритий у Помічнику",
        sk: "Kým je tento chat otvorený v Pomocníkovi",
    }
    pub fn review_to_agent() { ru: "Передать агенту", en: "Give to the agent", uk: "Передати агенту", sk: "Odovzdať agentovi" }
    pub fn not_merged() { ru: "Не влилось", en: "Not merged", uk: "Не злилося", sk: "Nezlúčené" }
    pub fn not_ready() { ru: "Не отмечено готовым", en: "Not marked ready", uk: "Не позначено готовим", sk: "Neoznačené ako pripravené" }
    pub fn conflict() { ru: "конфликт с базой", en: "conflicts with the base", uk: "конфлікт з базою", sk: "konflikt so základom" }
}
