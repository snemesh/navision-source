// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Проверить и закрыть» says (`hub/close_check`): what keeps a chat
//! from the archive, what was found of its work, and the task of the
//! subtask that finishes what is missing.

nova_words::phrases! {
    pub fn at_work(why: &str) {
        ru: "Сейчас работают: {why} — закрывать рано",
        en: "At work now: {why} — too early to close",
        uk: "Зараз працюють: {why} — закривати зарано",
        sk: "Teraz pracujú: {why} — na zatvorenie je skoro",
    }
    pub fn git_unknown(why: &str) {
        ru: "git не сказал, что лежит в папке задачи: {why}",
        en: "git could not tell what the task's folder holds: {why}",
        uk: "git не сказав, що лежить у папці задачі: {why}",
        sk: "git nepovedal, čo je v priečinku úlohy: {why}",
    }
    pub fn uncommitted(n: usize) {
        ru: "Не закоммичено файлов: {n}",
        en: "Files not committed: {n}",
        uk: "Не закомічено файлів: {n}",
        sk: "Necommitnuté súbory: {n}",
    }
    pub fn shared() {
        ru: "В рабочем дереве задачи сейчас работает другая сессия",
        en: "Another session works in the task's worktree now",
        uk: "У робочому дереві задачі зараз працює інша сесія",
        sk: "V pracovnom strome úlohy teraz pracuje iná relácia",
    }
    pub fn unpushed(branch: &str, n: usize) {
        ru: "Коммиты ветки {branch} не отправлены: {n}",
        en: "Commits of {branch} not pushed: {n}",
        uk: "Коміти гілки {branch} не надіслано: {n}",
        sk: "Commity vetvy {branch} nie sú odoslané: {n}",
    }
    pub fn pull_open(n: u32) {
        ru: "PR #{n} открыт: ещё не влит",
        en: "PR #{n} is open: not merged yet",
        uk: "PR #{n} відкритий: ще не влитий",
        sk: "PR #{n} je otvorený: ešte nie je zlúčený",
    }
    pub fn pull_closed(n: u32) {
        ru: "PR #{n} закрыт без вливания: бросить ли эту работу, решает пользователь",
        en: "PR #{n} was closed unmerged: whether that work is dropped is the user's call",
        uk: "PR #{n} закрито без влиття: чи кидати цю роботу, вирішує користувач",
        sk: "PR #{n} bol zatvorený bez zlúčenia: či sa práca zahodí, rozhodne používateľ",
    }
    pub fn pulls_unknown(branch: &str, why: &str) {
        ru: "Неизвестно, есть ли PR у ветки {branch}: {why}",
        en: "Whether {branch} has a pull request is unknown: {why}",
        uk: "Невідомо, чи є PR у гілки {branch}: {why}",
        sk: "Nevie sa, či má vetva {branch} PR: {why}",
    }
    pub fn not_merged(branch: &str) {
        ru: "Ветка {branch} отправлена, но не влита, и PR у неё нет",
        en: "{branch} is pushed but not merged, and it has no pull request",
        uk: "Гілку {branch} надіслано, але не влито, і PR у неї немає",
        sk: "Vetva {branch} je odoslaná, ale nezlúčená, a nemá PR",
    }
    pub fn not_installed(branch: &str, sha: &str) {
        ru: "Влитое не установлено: в установленной версии {sha} нет ветки {branch}",
        en: "What was merged is not installed: the installed {sha} lacks {branch}",
        uk: "Влите не встановлено: у встановленій версії {sha} немає гілки {branch}",
        sk: "Zlúčené nie je nainštalované: nainštalovaná {sha} nemá vetvu {branch}",
    }
    pub fn commits_unknown(cwd: &str) {
        ru: "Не понять, какие коммиты в {cwd} — работа задачи: она меняла файлы в общей папке или без своей ветки",
        en: "Which commits in {cwd} are the task's work is unknown: it changed files in a shared folder or with no branch of its own",
        uk: "Не зрозуміти, які коміти в {cwd} — робота задачі: вона змінювала файли у спільній папці або без своєї гілки",
        sk: "Nevie sa, ktoré commity v {cwd} sú prácou úlohy: menila súbory v spoločnom priečinku alebo bez vlastnej vetvy",
    }
    pub fn install_unknown(why: &str) {
        ru: "Не понять, что установлено: {why}",
        en: "What is installed is unknown: {why}",
        uk: "Не зрозуміти, що встановлено: {why}",
        sk: "Nevie sa, čo je nainštalované: {why}",
    }
    pub fn no_live_check() {
        ru: "Нет живой проверки последней версии работы: в истории задачи нет завершённого тест-сеанса \
            (test_start … test_finish, /check-live) после её последнего коммита",
        en: "The work's last version was not checked live: the task's history has no finished test session \
            (test_start … test_finish, /check-live) after its last commit",
        uk: "Немає живої перевірки останньої версії роботи: в історії задачі немає завершеного тест-сеансу \
            (test_start … test_finish, /check-live) після її останнього коміту",
        sk: "Posledná verzia práce nebola overená naživo: v histórii úlohy nie je dokončená testovacia relácia \
            (test_start … test_finish, /check-live) po jej poslednom commite",
    }
    pub fn live_bugs(n: usize, verdict: &str) {
        ru: "Живая проверка отметила баги ({n}): {verdict}",
        en: "The live check noted bugs ({n}): {verdict}",
        uk: "Жива перевірка позначила баги ({n}): {verdict}",
        sk: "Overenie naživo zaznamenalo chyby ({n}): {verdict}",
    }
    pub fn waits_for_answer(question: &str) {
        ru: "Ждёт ответа пользователя: {question}",
        en: "Waits for the user's answer: {question}",
        uk: "Чекає відповіді користувача: {question}",
        sk: "Čaká na odpoveď používateľa: {question}",
    }
    pub fn still_missing(missing: &str) {
        ru: "NovaOS проверила снова: закрывать пока нельзя — не хватает: {missing}",
        en: "NovaOS looked again: not to be closed yet — missing: {missing}",
        uk: "NovaOS перевірила знову: закривати поки не можна — бракує: {missing}",
        sk: "NovaOS overila znova: zatiaľ sa nedá zavrieť — chýba: {missing}",
    }
    pub fn no_code() {
        ru: "Изменений в коде нет: вливать и проверять нечего",
        en: "No change to code: nothing to merge or check",
        uk: "Змін у коді немає: вливати й перевіряти нічого",
        sk: "Žiadna zmena kódu: nie je čo zlúčiť ani overiť",
    }
    pub fn merged(branch: &str) {
        ru: "Ветка {branch} влита",
        en: "{branch} is merged",
        uk: "Гілку {branch} влито",
        sk: "Vetva {branch} je zlúčená",
    }
    pub fn pull_merged(n: u32) { ru: "PR #{n} влит", en: "PR #{n} is merged", uk: "PR #{n} влито", sk: "PR #{n} je zlúčený" }
    pub fn installed(sha: &str) {
        ru: "Установлено: версия {sha} содержит работу",
        en: "Installed: version {sha} holds the work",
        uk: "Встановлено: версія {sha} містить роботу",
        sk: "Nainštalované: verzia {sha} obsahuje prácu",
    }
    pub fn checked_live(verdict: &str) {
        ru: "Проверено вживую: {verdict}",
        en: "Checked live: {verdict}",
        uk: "Перевірено наживо: {verdict}",
        sk: "Overené naživo: {verdict}",
    }
    pub fn docs_only() {
        ru: "Только документы: живая проверка не нужна, их проверяет чтение человеком",
        en: "Documents only: no live check, a person's reading checks them",
        uk: "Лише документи: жива перевірка не потрібна, їх перевіряє читання людиною",
        sk: "Iba dokumenty: overenie naživo netreba, overí ich čítanie človekom",
    }
    pub fn left_to_person(what: &str) {
        ru: "Осталось за человеком: {what}",
        en: "Left to a person: {what}",
        uk: "Залишилося за людиною: {what}",
        sk: "Zostáva na človeku: {what}",
    }
    pub fn unchecked(what: &str) {
        ru: "Не проверено вживую: {what}",
        en: "Not checked live: {what}",
        uk: "Не перевірено наживо: {what}",
        sk: "Neoverené naživo: {what}",
    }
    pub fn for_person(what: &str) {
        ru: "За человеком: {what}",
        en: "For a person: {what}",
        uk: "За людиною: {what}",
        sk: "Na človeku: {what}",
    }
    pub fn no_report() {
        ru: "Подзадача ответила «✅» без строк «Не проверено:» и «За человеком:» — её слово не засчитано",
        en: "The subtask said «✅» without the «Not checked:» and «For a person:» lines — its word does not count",
        uk: "Підзадача відповіла «✅» без рядків «Не перевірено:» і «За людиною:» — її слово не зараховано",
        sk: "Podúloha odpovedala «✅» bez riadkov «Neoverené:» a «Na človeku:» — jej slovo sa nepočíta",
    }
    pub fn finish_task(title: &str, cwd: &str, missing: &str, found: &str) {
        ru: "Задача «{title}» в папке {cwd}. Пользователь нажал «Проверить и закрыть», и NovaOS сама проверила её работу: \
            закрыть пока нельзя.\n\nЧего не хватает:\n{missing}\n\nЧто уже есть:\n{found}\n\n\
            Доведи недостающее, что можешь, по правилам проекта (CLAUDE.md, README). Живая проверка — это проверка того, \
            что меняла сама работа, её сути, по её задаче: открыть файл или окно — не проверка. Если суть вживую проверить \
            нечем, не подменяй её: так и напиши. Останови песочницы и процессы этой работы, удали её временные файлы вне \
            сборки. Папку задачи, её рабочее дерево, ветку и сборку (target/) не трогай: их уберёт архив. Не делай того, что \
            решает человек: не вливай PR, не пушь в main, не устанавливай, не перезапускай NovaOS, не удаляй незакоммиченное и \
            неотправленное, не трогай чужую работу, не отвечай за пользователя на его вопросы и не принимай решения за него.\n\
            В конце коротко, по пункту на строку: что сделал — понятно, без жаргона. Последние две строки ответа — ровно \
            такие:\nНе проверено: <что из сути работы не проверено вживую, или «ничего»>\n\
            За человеком: <решения, проверки и ответы, которые остались человеку, или «ничего»>\n\
            Первая строка — «✅», только если обе эти строки — «ничего»; иначе «❌». NovaOS проверит работу снова сама и \
            уберёт задачу в архив, только если теперь всего хватает.",
        en: "Task «{title}» in folder {cwd}. The user pressed «Check and close», and NovaOS checked its work itself: it may \
            not be closed yet.\n\nWhat is missing:\n{missing}\n\nWhat is there:\n{found}\n\n\
            Finish what you can of what is missing, as the project says (CLAUDE.md, README). A live check checks what the \
            work itself changed, its point, by its task: opening a file or a window is no check. If its point cannot be \
            checked live, do not stand in for it: say so. Stop this work's sandboxes and processes and delete its temporary \
            files outside the build. Leave the task's folder, worktree, branch and build (target/) alone: the archive \
            removes them. Do nothing that is a person's decision: do not merge PRs, push to main, install, restart NovaOS, \
            delete anything uncommitted or unpushed, touch anyone else's work, answer the user's questions or decide for \
            them.\nEnd briefly, a line per point: what you did — plainly, no jargon. The last two lines of your answer are \
            exactly:\nNot checked: <what of the work's point was not checked live, or «nothing»>\n\
            For a person: <decisions, checks and answers left to a person, or «nothing»>\n\
            The first line is «✅» only when both say «nothing»; otherwise «❌». NovaOS checks the work again itself and \
            archives the task only if nothing is missing now.",
        uk: "Задача «{title}» у папці {cwd}. Користувач натиснув «Перевірити й закрити», і NovaOS сама перевірила її роботу: \
            закрити поки не можна.\n\nЧого бракує:\n{missing}\n\nЩо вже є:\n{found}\n\n\
            Доведи, що можеш, із того, чого бракує, за правилами проєкту (CLAUDE.md, README). Жива перевірка — це перевірка \
            того, що змінила сама робота, її суті: відкрити файл чи вікно — не перевірка. Якщо суть наживо перевірити нічим, \
            не підміняй її: так і напиши. Зупини пісочниці й процеси цієї роботи, видали її тимчасові файли поза збіркою. \
            Папку задачі, її робоче дерево, гілку й збірку (target/) не чіпай: їх прибере архів. Не роби того, що вирішує \
            людина: не вливай PR, не пуш у main, не встановлюй, не перезапускай NovaOS, не видаляй незакомічене й ненадіслане, \
            не чіпай чужу роботу, не відповідай за користувача й не вирішуй за нього.\n\
            Наприкінці коротко, по пункту на рядок: що зробив. Останні два рядки відповіді — саме такі:\n\
            Не перевірено: <що із суті роботи не перевірено наживо, або «нічого»>\n\
            За людиною: <рішення, перевірки й відповіді, що лишилися людині, або «нічого»>\n\
            Перший рядок — «✅», лише якщо обидва — «нічого»; інакше «❌». NovaOS перевірить роботу знову сама.",
        sk: "Úloha «{title}» v priečinku {cwd}. Používateľ stlačil «Overiť a zavrieť» a NovaOS jej prácu overila sama: zatiaľ \
            sa nedá zavrieť.\n\nČo chýba:\n{missing}\n\nČo už je:\n{found}\n\n\
            Dokonči, čo vieš, z toho, čo chýba, ako hovorí projekt (CLAUDE.md, README). Overenie naživo overuje to, čo práca \
            zmenila, jej podstatu: otvoriť súbor či okno nie je overenie. Ak podstatu naživo overiť nemožno, nenahrádzaj ju: \
            napíš to. Zastav pieskoviská a procesy tejto práce a zmaž jej dočasné súbory mimo zostavenia. Priečinok úlohy, \
            pracovný strom, vetvu a zostavenie (target/) nechaj tak. Nerob nič, o čom rozhoduje človek: nezlučuj PR, \
            nepushuj do main, neinštaluj, nereštartuj NovaOS, nemaž necommitnuté ani neodoslané, nesiahaj na cudziu prácu, \
            neodpovedaj ani nerozhoduj za používateľa.\nNa konci stručne, bod na riadok: čo si urobil. Posledné dva riadky \
            odpovede sú presne:\nNeoverené: <čo z podstaty práce nie je overené naživo, alebo «nič»>\n\
            Na človeku: <rozhodnutia, overenia a odpovede, ktoré zostali človeku, alebo «nič»>\n\
            Prvý riadok je «✅», len ak sú oba «nič»; inak «❌». NovaOS prácu overí znova sama.",
    }
}
