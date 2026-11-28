// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the «Изменения» pane says: its branch and pull request, what git
//! and the forge answered, and what it asks the agent to write.

nova_words::phrases! {
    pub fn waiting_checks() {
        ru: "Жду, когда GitHub поставит проверки нового коммита…",
        en: "Waiting for GitHub to start the checks of the new commit…",
        uk: "Чекаю, коли GitHub поставить перевірки нового коміту…",
        sk: "Čakám, kým GitHub spustí kontroly nového commitu…",
    }
    pub fn no_checks_yet() {
        ru: "Проверки ещё не появились: «Обновить» прочтёт их снова",
        en: "No checks yet: «Refresh» reads them again",
        uk: "Перевірки ще не з'явилися: «Оновити» прочитає їх знову",
        sk: "Kontroly sa ešte neobjavili: «Obnoviť» ich načíta znova",
    }
    pub fn checks_not_waited(why: &str) {
        ru: "Не дождался проверок: {why}. «Обновить» прочтёт их снова",
        en: "Did not wait out the checks: {why}. «Refresh» reads them again",
        uk: "Не дочекався перевірок: {why}. «Оновити» прочитає їх знову",
        sk: "Nedočkal som sa kontrol: {why}. «Obnoviť» ich načíta znova",
    }

    pub fn open() { ru: "открыт", en: "open", uk: "відкритий", sk: "otvorený" }
    pub fn draft() { ru: "черновик", en: "draft", uk: "чернетка", sk: "koncept" }
    pub fn merged() { ru: "влит", en: "merged", uk: "злитий", sk: "zlúčený" }
    pub fn closed() { ru: "закрыт", en: "closed", uk: "закритий", sk: "zatvorený" }

    pub fn reading() { ru: "Читаю ветку…", en: "Reading the branch…", uk: "Читаю гілку…", sk: "Čítam vetvu…" }
    pub fn committing() { ru: "Коммичу…", en: "Committing…", uk: "Комічу…", sk: "Commitujem…" }
    pub fn publishing() {
        ru: "Отправляю ветку и открываю PR…",
        en: "Pushing the branch and opening the PR…",
        uk: "Надсилаю гілку й відкриваю PR…",
        sk: "Posielam vetvu a otváram PR…",
    }
    pub fn pushing() { ru: "Отправляю…", en: "Pushing…", uk: "Надсилаю…", sk: "Posielam…" }
    pub fn reading_log() { ru: "Читаю журнал проверки…", en: "Reading the check's log…", uk: "Читаю журнал перевірки…", sk: "Čítam záznam kontroly…" }
    pub fn setting_author() {
        ru: "Задаю автора и коммичу…",
        en: "Setting the author and committing…",
        uk: "Задаю автора й комічу…",
        sk: "Nastavujem autora a commitujem…",
    }

    pub fn ask_unsent() {
        ru: "Просьба агенту не дошла до службы: нажмите ещё раз, когда она вернётся",
        en: "The request to the agent did not reach the service: press again when it is back",
        uk: "Прохання до агента не дійшло до служби: натисніть ще раз, коли вона повернеться",
        sk: "Žiadosť agentovi sa nedostala k službe: stlačte znova, keď sa vráti",
    }
    pub fn agent_busy() {
        ru: "Агент сейчас занят: попросите, когда он закончит ход",
        en: "The agent is busy: ask when it finishes its turn",
        uk: "Агент зараз зайнятий: попросіть, коли він закінчить хід",
        sk: "Agent je zaneprázdnený: požiadajte, keď dokončí ťah",
    }
    pub fn log_given(check: &str) {
        ru: "Агенту отдан журнал «{check}»",
        en: "The agent has the log of «{check}»",
        uk: "Агентові віддано журнал «{check}»",
        sk: "Agent dostal záznam «{check}»",
    }
    pub fn committed(id: &str) { ru: "Закоммичено: {id}", en: "Committed: {id}", uk: "Закомічено: {id}", sk: "Commitnuté: {id}" }
    pub fn pushed() { ru: "Отправлено", en: "Pushed", uk: "Надіслано", sk: "Odoslané" }
    pub fn pr_opened() { ru: "PR открыт", en: "PR opened", uk: "PR відкрито", sk: "PR otvorený" }

    pub fn name_needed() { ru: "Укажите имя", en: "Enter a name", uk: "Вкажіть ім'я", sk: "Zadajte meno" }
    pub fn no_marks() {
        ru: "Без знаков < > и переводов строки",
        en: "No < > or line breaks",
        uk: "Без знаків < > і переносів рядка",
        sk: "Bez znakov < > a zalomení riadka",
    }
    pub fn email_form() { ru: "Почта вида имя@домен", en: "An email like name@domain", uk: "Пошта виду ім'я@домен", sk: "E-mail v tvare meno@doména" }
    pub fn for_repo() { ru: "для этого репозитория", en: "for this repository", uk: "для цього репозиторію", sk: "pre tento repozitár" }
    pub fn for_all() { ru: "для всех репозиториев", en: "for all repositories", uk: "для всіх репозиторіїв", sk: "pre všetky repozitáre" }
    pub fn author_set(whose: &str) { ru: "Автор задан {whose}", en: "Author set {whose}", uk: "Автора задано {whose}", sk: "Autor nastavený {whose}" }
    pub fn author_set_committed(whose: &str, id: &str) {
        ru: "Автор задан {whose}. Закоммичено: {id}",
        en: "Author set {whose}. Committed: {id}",
        uk: "Автора задано {whose}. Закомічено: {id}",
        sk: "Autor nastavený {whose}. Commitnuté: {id}",
    }
    pub fn from_git() { ru: "из git", en: "from git", uk: "з git", sk: "z git" }
    pub fn from_forge(forge: &str) { ru: "из {forge}", en: "from {forge}", uk: "з {forge}", sk: "z {forge}" }
    pub fn from_agent() { ru: "из аккаунта агента", en: "from the agent's account", uk: "з акаунта агента", sk: "z účtu agenta" }
    pub fn author_not_here() { ru: "Здесь автора не задать", en: "The author cannot be set here", uk: "Тут автора не задати", sk: "Tu sa autor nedá nastaviť" }

    pub fn on_host() {
        ru: "Коммит и PR ветки на сервере делает агент в чате",
        en: "On a host, the agent in the chat commits and opens the PR",
        uk: "Коміт і PR гілки на сервері робить агент у чаті",
        sk: "Commit a PR vetvy na serveri robí agent v chate",
    }
    pub fn not_a_repo() {
        ru: "Папка сессии — не репозиторий git",
        en: "The session's folder is not a git repository",
        uk: "Тека сесії — не репозиторій git",
        sk: "Priečinok relácie nie je repozitár git",
    }
    pub fn no_tool(tool: &str) {
        ru: "Нет программы {tool}: поставьте её (sudo apt install {tool})",
        en: "There is no {tool}: install it (sudo apt install {tool})",
        uk: "Немає програми {tool}: встановіть її (sudo apt install {tool})",
        sk: "Chýba program {tool}: nainštalujte ho (sudo apt install {tool})",
    }
    pub fn not_signed_in(tool: &str) {
        ru: "{tool} не вошёл в аккаунт: выполните «{tool} auth login» в терминале",
        en: "{tool} is not signed in: run «{tool} auth login» in a terminal",
        uk: "{tool} не увійшов в акаунт: виконайте «{tool} auth login» у терміналі",
        sk: "{tool} nie je prihlásený: spustite «{tool} auth login» v termináli",
    }
    pub fn offline(said: &str) {
        ru: "Нет связи с сервером: {said}",
        en: "No link to the server: {said}",
        uk: "Немає зв'язку з сервером: {said}",
        sk: "Žiadne spojenie so serverom: {said}",
    }
    pub fn no_author() {
        ru: "git не знает автора коммита: задайте имя и почту",
        en: "git does not know the commit's author: set a name and email",
        uk: "git не знає автора коміту: задайте ім'я та пошту",
        sk: "git nepozná autora commitu: nastavte meno a e-mail",
    }
    pub fn no_forge(tool: &str) {
        ru: "origin этой папки — не GitHub и не другой хост, который знает {tool}: PR открыть негде",
        en: "This folder's origin is not GitHub or another host {tool} knows: there is nowhere to open a PR",
        uk: "origin цієї теки — не GitHub і не інший хост, який знає {tool}: PR відкрити ніде",
        sk: "origin tohto priečinka nie je GitHub ani iný hostiteľ, ktorého {tool} pozná: PR nie je kde otvoriť",
    }
    pub fn tool_failed(tool: &str) {
        ru: "{tool} завершился с ошибкой",
        en: "{tool} ended with an error",
        uk: "{tool} завершився з помилкою",
        sk: "{tool} skončil chybou",
    }
    pub fn log_not_in_actions(check: &str, link: &str) {
        ru: "Журнал проверки «{check}» не в GitHub Actions: {link}",
        en: "The log of check «{check}» is not in GitHub Actions: {link}",
        uk: "Журнал перевірки «{check}» не в GitHub Actions: {link}",
        sk: "Záznam kontroly «{check}» nie je v GitHub Actions: {link}",
    }

    /// The agent asked for a commit message; `block` names its answer's block.
    pub fn commit_request(block: &str) {
        ru: "Напиши сообщение коммита для всех изменений рабочей папки этой сессии (посмотри `git status` и `git diff HEAD`). \
             Следуй принятому в репозитории стилю (`git log`). Сам не коммить: коммит сделает кнопка в панели «Изменения». \
             Ответь блоком\n```{block}\nзаголовок\n\nтело\n```",
        en: "Write a commit message for all the changes in this session's working folder (see `git status` and `git diff HEAD`). \
             Follow the repository's style (`git log`). Do not commit yourself: the button in the «Changes» pane commits. \
             Answer with a block\n```{block}\ntitle\n\nbody\n```",
        uk: "Напиши повідомлення коміту для всіх змін робочої теки цієї сесії (подивись `git status` і `git diff HEAD`). \
             Дотримуйся прийнятого в репозиторії стилю (`git log`). Сам не коміть: коміт зробить кнопка в панелі «Зміни». \
             Відповідай блоком\n```{block}\nзаголовок\n\nтіло\n```",
        sk: "Napíš správu commitu pre všetky zmeny v pracovnom priečinku tejto relácie (pozri `git status` a `git diff HEAD`). \
             Drž sa štýlu repozitára (`git log`). Sám necommituj: commit urobí tlačidlo v paneli «Zmeny». \
             Odpovedz blokom\n```{block}\nnadpis\n\ntelo\n```",
    }
    /// What a pull request is about: this session's changes over `base`.
    pub fn changes_over(base: &str) {
        ru: "изменений этой сессии поверх `{base}`",
        en: "this session's changes over `{base}`",
        uk: "змін цієї сесії поверх `{base}`",
        sk: "zmien tejto relácie nad `{base}`",
    }
    /// … or `branch` over `base`.
    pub fn branch_over(branch: &str, base: &str) {
        ru: "ветки `{branch}` поверх `{base}` (`git log {base}..HEAD`, `git diff {base}...HEAD`)",
        en: "branch `{branch}` over `{base}` (`git log {base}..HEAD`, `git diff {base}...HEAD`)",
        uk: "гілки `{branch}` поверх `{base}` (`git log {base}..HEAD`, `git diff {base}...HEAD`)",
        sk: "vetvy `{branch}` nad `{base}` (`git log {base}..HEAD`, `git diff {base}...HEAD`)",
    }
    pub fn name_the_branch() {
        ru: "\nПервой строкой блока — имя новой ветки: `branch: имя`.",
        en: "\nThe block's first line names the new branch: `branch: name`.",
        uk: "\nПершим рядком блоку — ім'я нової гілки: `branch: ім'я`.",
        sk: "\nPrvý riadok bloku je meno novej vetvy: `branch: meno`.",
    }
    pub fn pr_request(what: &str, name: &str, block: &str) {
        ru: "Напиши заголовок и описание pull request для {what}: что сделано, зачем, как проверено. \
             Сам ничего не пушь и PR не создавай: это сделает кнопка в панели.{name} Ответь блоком\n```{block}\nзаголовок\n\nописание в Markdown\n```",
        en: "Write the title and description of a pull request for {what}: what was done, why, how it was checked. \
             Do not push or open the PR yourself: the button in the pane does.{name} Answer with a block\n```{block}\ntitle\n\ndescription in Markdown\n```",
        uk: "Напиши заголовок і опис pull request для {what}: що зроблено, навіщо, як перевірено. \
             Сам нічого не пуш і PR не створюй: це зробить кнопка в панелі.{name} Відповідай блоком\n```{block}\nзаголовок\n\nопис у Markdown\n```",
        sk: "Napíš nadpis a popis pull requestu pre {what}: čo sa urobilo, prečo, ako sa to overilo. \
             Sám nič nepushuj a PR nevytváraj: urobí to tlačidlo v paneli.{name} Odpovedz blokom\n```{block}\nnadpis\n\npopis v Markdowne\n```",
    }
    pub fn whole_log(command: &str) {
        ru: " Весь журнал — `{command}`.",
        en: " The whole log: `{command}`.",
        uk: " Весь журнал — `{command}`.",
        sk: " Celý záznam: `{command}`.",
    }
    pub fn fix_request(name: &str, link: &str, more: &str, log: &str) {
        ru: "Проверка CI «{name}» упала ({link}). Конец журнала упавших шагов:{more}\n\n```text\n{log}\n```\n\n\
             Найди причину, исправь и закоммить; push сделает кнопка в панели.",
        en: "CI check «{name}» failed ({link}). The end of the failed steps' log:{more}\n\n```text\n{log}\n```\n\n\
             Find the cause, fix it and commit; the button in the pane pushes.",
        uk: "Перевірка CI «{name}» впала ({link}). Кінець журналу кроків, що впали:{more}\n\n```text\n{log}\n```\n\n\
             Знайди причину, виправ і закоміть; push зробить кнопка в панелі.",
        sk: "Kontrola CI «{name}» zlyhala ({link}). Koniec záznamu zlyhaných krokov:{more}\n\n```text\n{log}\n```\n\n\
             Nájdi príčinu, oprav ju a commitni; push urobí tlačidlo v paneli.",
    }
    pub fn fix_without_log(name: &str, link: &str, why: &str) {
        ru: "Проверка CI «{name}» упала ({link}). Журнал прочитать не вышло: {why}. Посмотри сам, найди причину и исправь.",
        en: "CI check «{name}» failed ({link}). Its log could not be read: {why}. Look yourself, find the cause and fix it.",
        uk: "Перевірка CI «{name}» впала ({link}). Журнал прочитати не вийшло: {why}. Подивись сам, знайди причину й виправ.",
        sk: "Kontrola CI «{name}» zlyhala ({link}). Záznam sa nepodarilo prečítať: {why}. Pozri sa sám, nájdi príčinu a oprav ju.",
    }
}

// Comments on the lines of «Изменения».
nova_words::phrases! {
    pub fn notes_ask() {
        ru: "Комментарии к изменениям — поправь, пожалуйста, по каждому:",
        en: "Comments on the changes — please address each:",
        uk: "Коментарі до змін — виправ, будь ласка, кожен:",
        sk: "Komentáre k zmenám — oprav, prosím, každý:",
    }
    pub fn note_hint() {
        ru: "Что поправить в этой строке?",
        en: "What to change on this line?",
        uk: "Що виправити в цьому рядку?",
        sk: "Čo zmeniť v tomto riadku?",
    }
    pub fn note_add() { ru: "Добавить", en: "Add", uk: "Додати", sk: "Pridať" }
    pub fn note_cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn note_on(line: u32) {
        ru: "Комментарий к строке {line}",
        en: "Comment on line {line}",
        uk: "Коментар до рядка {line}",
        sk: "Komentár k riadku {line}",
    }
    pub fn notes_send() { ru: "Отправить агенту", en: "Send to the agent", uk: "Надіслати агенту", sk: "Poslať agentovi" }
    pub fn notes_clear() { ru: "Сбросить", en: "Discard", uk: "Скинути", sk: "Zahodiť" }
    pub fn notes_wait() {
        ru: "Уйдут, когда агент закончит ход",
        en: "They go when the agent's turn ends",
        uk: "Підуть, коли агент закінчить хід",
        sk: "Odídu, keď agent dokončí ťah",
    }
}

const COMMENTS: nova_words::lang::Forms = nova_words::lang::Forms {
    ru: ["комментарий", "комментария", "комментариев"],
    en: ["comment", "comments"],
    uk: ["коментар", "коментарі", "коментарів"],
    sk: ["komentár", "komentáre", "komentárov"],
};

/// «2 комментария».
pub fn notes_count(n: usize) -> String {
    COMMENTS.count(n)
}

// «Влить», «Готов к ревью» and what goes by itself ([`crate::forge::autopilot`]).
nova_words::phrases! {
    pub fn cannot_merge_here() {
        ru: "Этот сервис не умеет вливать PR отсюда",
        en: "This forge cannot merge a PR from here",
        uk: "Цей сервіс не вміє зливати PR звідси",
        sk: "Táto služba nevie odtiaľto zlúčiť PR",
    }
    pub fn merging() { ru: "Вливаю…", en: "Merging…", uk: "Зливаю…", sk: "Zlučujem…" }
    pub fn marking_ready() {
        ru: "Отмечаю готовым к ревью…",
        en: "Marking ready for review…",
        uk: "Позначаю готовим до рев'ю…",
        sk: "Označujem ako pripravené na revíziu…",
    }
    pub fn merged_now(n: u64) { ru: "PR #{n} влит", en: "PR #{n} merged", uk: "PR #{n} злитий", sk: "PR #{n} zlúčený" }
    pub fn ready_now() { ru: "PR готов к ревью", en: "The PR is ready for review", uk: "PR готовий до рев'ю", sk: "PR je pripravené na revíziu" }
    pub fn merging_itself() {
        ru: "Проверки прошли — вливаю сам",
        en: "The checks passed: merging by itself",
        uk: "Перевірки пройшли — зливаю сам",
        sk: "Kontroly prešli — zlučujem sám",
    }
    pub fn review_to_agent() {
        ru: "Ревью PR — ответь на каждое замечание: поправь, что верно, и закоммить; с чем не согласен, скажи почему.",
        en: "The PR's review: answer each point; fix what is right and commit; say why where you disagree.",
        uk: "Рев'ю PR — дай відповідь на кожне зауваження: виправ, що слушно, і закоміть; з чим не згоден, скажи чому.",
        sk: "Revízia PR — odpovedz na každú pripomienku: oprav, čo je správne, a commitni; s čím nesúhlasíš, povedz prečo.",
    }
}

const WORDS_OF_REVIEW: nova_words::lang::Forms = nova_words::lang::Forms {
    ru: ["замечание", "замечания", "замечаний"],
    en: ["comment", "comments"],
    uk: ["зауваження", "зауваження", "зауважень"],
    sk: ["pripomienka", "pripomienky", "pripomienok"],
};

nova_words::phrases! {
    fn review_given_of(what: &str) {
        ru: "Агенту переданы {what} ревью",
        en: "{what} of the review given to the agent",
        uk: "Агенту передано {what} рев'ю",
        sk: "Agentovi odovzdané {what} revízie",
    }
}

/// «Агенту переданы 2 замечания ревью».
pub fn review_given(n: usize) -> String {
    review_given_of(&WORDS_OF_REVIEW.count(n))
}

// «Ревью» of the branch's changes ([`crate::changes::review`]).
nova_words::phrases! {
    pub fn found_bug() { ru: "Ошибка", en: "Bug", uk: "Помилка", sk: "Chyba" }
    pub fn found_risk() { ru: "Риск", en: "Risk", uk: "Ризик", sk: "Riziko" }
    pub fn found_nit() { ru: "Мелочь", en: "Nit", uk: "Дрібниця", sk: "Drobnosť" }
    pub fn review_folder() {
        ru: "изменений рабочей папки (`git diff HEAD` и новые файлы)",
        en: "the working folder's changes (`git diff HEAD` and new files)",
        uk: "змін робочої теки (`git diff HEAD` і нові файли)",
        sk: "zmien pracovného priečinka (`git diff HEAD` a nové súbory)",
    }
    pub fn review_branch(base: &str) {
        ru: "изменений ветки над `{base}` (`git diff {base}...HEAD`) и незакоммиченного",
        en: "the branch's changes over `{base}` (`git diff {base}...HEAD`) and what is not committed",
        uk: "змін гілки над `{base}` (`git diff {base}...HEAD`) і незакоміченого",
        sk: "zmien vetvy nad `{base}` (`git diff {base}...HEAD`) a necommitnutého",
    }
    pub fn review_request(what: &str, block: &str) {
        ru: "Сделай ревью {what}. Ищи ошибки и риски: неверную логику, пропущенные случаи, гонки, утечки, сломанные обещания; стиль — только если он \
            мешает понять. \
             Ничего не правь и не коммить. Коротко скажи, что смотрел, и ответь блоком — по строке на находку, путь от корня репозитория и номер \
             строки в новой версии файла:\n\
             ```{block}\nпуть:строка | bug|risk|nit | что не так и почему\n```\nЕсли находок нет, оставь блок пустым.",
        en: "Review {what}. Look for bugs and risks: wrong logic, missed cases, races, leaks, broken promises; style only where it gets in the way of reading. \
             Change and commit nothing. Say briefly what you looked at, and answer with a block, a line per finding, the path from the repository's \
             root and the line in the file's new version:\n\
             ```{block}\npath:line | bug|risk|nit | what is wrong and why\n```\nWith no findings, leave the block empty.",
        uk: "Зроби рев'ю {what}. Шукай помилки й ризики: хибну логіку, пропущені випадки, гонки, витоки, зламані обіцянки; стиль — лише якщо він \
            заважає зрозуміти. \
             Нічого не виправляй і не коміть. Коротко скажи, що дивився, і дай відповідь блоком — по рядку на знахідку, шлях від кореня репозиторію й \
             номер рядка в новій версії файлу:\n\
             ```{block}\nшлях:рядок | bug|risk|nit | що не так і чому\n```\nЯкщо знахідок немає, залиш блок порожнім.",
        sk: "Sprav revíziu {what}. Hľadaj chyby a riziká: zlú logiku, vynechané prípady, súbehy, úniky, porušené sľuby; štýl len vtedy, keď prekáža \
            porozumieť. \
             Nič neopravuj a necommituj. Stručne povedz, čo si pozeral, a odpovedz blokom — riadok na nález, cesta od koreňa repozitára a číslo \
             riadku v novej verzii súboru:\n\
             ```{block}\ncesta:riadok | bug|risk|nit | čo je zle a prečo\n```\nAk nálezy nie sú, nechaj blok prázdny.",
    }
}

const FINDINGS: nova_words::lang::Forms = nova_words::lang::Forms {
    ru: ["находка", "находки", "находок"],
    en: ["finding", "findings"],
    uk: ["знахідка", "знахідки", "знахідок"],
    sk: ["nález", "nálezy", "nálezov"],
};

nova_words::phrases! {
    fn review_found_of(what: &str) {
        ru: "Ревью: {what} — стоят под своими строками",
        en: "Review: {what}, under their lines",
        uk: "Рев'ю: {what} — стоять під своїми рядками",
        sk: "Revízia: {what} — sú pod svojimi riadkami",
    }
    pub fn review_missing() {
        ru: "Ревью не пришло: агент закончил ход без блока находок",
        en: "No review came: the agent ended its turn without the findings' block",
        uk: "Рев'ю не надійшло: агент завершив хід без блоку знахідок",
        sk: "Revízia neprišla: agent skončil ťah bez bloku nálezov",
    }
    pub fn review_clean() {
        ru: "Ревью: агент находок не нашёл",
        en: "Review: the agent found nothing",
        uk: "Рев'ю: агент знахідок не знайшов",
        sk: "Revízia: agent nič nenašiel",
    }
}

/// «Ревью: 3 находки — стоят под своими строками», or that there are none.
pub fn review_found(n: usize) -> String {
    if n == 0 {
        review_clean().into()
    } else {
        review_found_of(&FINDINGS.count(n))
    }
}
