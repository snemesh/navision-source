// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Архивировать завершённые», a review subtask and «Проверить и закрыть» say.

use nova_agent::finished::Verdict;
use nova_words::lang::Forms;

const TASKS: Forms = Forms { ru: ["задача", "задачи", "задач"], en: ["task", "tasks"], uk: ["задача", "задачі", "задач"], sk: ["úloha", "úlohy", "úloh"] };

/// «3 задачи».
pub fn tasks(n: usize) -> String {
    format!("{n} {}", TASKS.of(n))
}

/// Why a resting task stays out of the archive, in a few words.
pub fn why_kept(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Open => why_open().into(),
        Verdict::Repeats => why_repeats().into(),
        Verdict::WillResume => why_resumes().into(),
        Verdict::Uncommitted { files } => why_uncommitted(*files),
        Verdict::Unpushed { branch, commits } => why_unpushed(*commits, branch),
        Verdict::Unmerged { branch, .. } => why_unmerged(branch),
        Verdict::PullOpen { number, .. } => why_pull_open(*number),
        Verdict::PullClosed { number, .. } => why_pull_closed(*number),
        Verdict::OpenGoal => why_goal().into(),
        Verdict::Subtask { id } => why_subtask(*id),
        Verdict::Shared => why_shared().into(),
        Verdict::NotIsolated { .. } => why_not_isolated().into(),
        Verdict::Unclear { why } => why_unclear(why),
        // A safe one is never kept; a newer service's reason is its own.
        _ => why_unknown().into(),
    }
}

nova_words::phrases! {
    /// The service is older than the window and does not know the request.
    pub fn old_service() {
        ru: "Служба старше окна: перезапустите NovaOS, и пункт заработает",
        en: "The service is older than the window: restart NovaOS and this will work",
        uk: "Служба старша за вікно: перезапустіть NovaOS, і пункт запрацює",
        sk: "Služba je staršia ako okno: reštartujte NovaOS a položka bude fungovať",
    }
    /// A project's menu item.
    pub fn menu_finished() { ru: "Архивировать завершённые…", en: "Archive finished…", uk: "Архівувати завершені…", sk: "Archivovať dokončené…" }
    /// A chat's menu item.
    pub fn menu_review() {
        ru: "Подзадача (ревизия, только чтение)",
        en: "Subtask (review, read-only)",
        uk: "Підзадача (ревізія, лише читання)",
        sk: "Podúloha (revízia, iba čítanie)",
    }
    /// A chat's menu item: check that its work is over, tidy, and archive it.
    pub fn menu_close_check() { ru: "Проверить и закрыть", en: "Check and close", uk: "Перевірити й закрити", sk: "Overiť a zavrieť" }
    /// The menu's title while the scan runs.
    pub fn reading() { ru: "Смотрю, что завершено…", en: "Looking for finished tasks…", uk: "Дивлюся, що завершено…", sk: "Hľadám dokončené úlohy…" }
    pub fn archiving() { ru: "Архивирую…", en: "Archiving…", uk: "Архівую…", sk: "Archivujem…" }
    pub fn unconfirmed(count: &str) {
        ru: "Архив не подтверждён: {count}", en: "Archive unconfirmed: {count}",
        uk: "Архів не підтверджено: {count}", sk: "Archivácia nepotvrdená: {count}",
    }
    /// The service could not say.
    pub fn failed(err: &str) { ru: "Не получилось: {err}", en: "Did not work: {err}", uk: "Не вийшло: {err}", sk: "Nepodarilo sa: {err}" }
    /// A project has no finished tasks.
    pub fn no_finished() { ru: "Завершённых задач нет", en: "No finished tasks", uk: "Завершених задач немає", sk: "Žiadne dokončené úlohy" }
    /// Tasks rest, but none may go without losing work or cutting it short.
    pub fn nothing_safe() {
        ru: "Без потерь архивировать пока нечего",
        en: "Nothing to archive without losing work yet",
        uk: "Без втрат архівувати поки нічого",
        sk: "Bez straty práce zatiaľ nie je čo archivovať",
    }
    /// The head of the resting tasks held back.
    pub fn kept_head(count: &str) { ru: "Остаются: {count}", en: "Staying: {count}", uk: "Лишаються: {count}", sk: "Zostávajú: {count}" }
    /// One task held back: why first, so a long title is what the menu cuts.
    pub fn kept_row(title: &str, why: &str) { ru: "{why} — {title}", en: "{why} — {title}", uk: "{why} — {title}", sk: "{why} — {title}" }
    pub fn why_open() { ru: "Открыта у вас", en: "Open in your window", uk: "Відкрита у вас", sk: "Máte ju otvorenú" }
    pub fn why_repeats() { ru: "Повторяется по расписанию", en: "Repeats on a schedule", uk: "Повторюється за розкладом", sk: "Opakuje sa podľa plánu" }
    pub fn why_resumes() {
        ru: "Продолжит сама после лимита",
        en: "Goes on by itself after the limit",
        uk: "Продовжить сама після ліміту",
        sk: "Po limite pokračuje sama",
    }
    pub fn why_uncommitted(n: usize) {
        ru: "Не закоммичено файлов: {n}",
        en: "Files not committed: {n}",
        uk: "Не закомічено файлів: {n}",
        sk: "Necommitnuté súbory: {n}",
    }
    pub fn why_unpushed(n: usize, branch: &str) {
        ru: "Не отправлено коммитов: {n} в {branch}",
        en: "Commits not pushed: {n} on {branch}",
        uk: "Не надіслано комітів: {n} у {branch}",
        sk: "Neodoslané commity: {n} v {branch}",
    }
    pub fn why_unmerged(branch: &str) {
        ru: "{branch} отправлена, но не влита",
        en: "{branch} is pushed but not merged",
        uk: "{branch} надіслана, але не влита",
        sk: "{branch} je odoslaná, ale nezlúčená",
    }
    pub fn why_pull_open(n: u32) { ru: "PR #{n} ещё открыт", en: "PR #{n} is still open", uk: "PR #{n} ще відкритий", sk: "PR #{n} je ešte otvorený" }
    pub fn why_pull_closed(n: u32) {
        ru: "PR #{n} закрыт без вливания",
        en: "PR #{n} was closed unmerged",
        uk: "PR #{n} закрито без злиття",
        sk: "PR #{n} bol zatvorený bez zlúčenia",
    }
    pub fn why_goal() { ru: "Цель ещё не закрыта", en: "Goal still open", uk: "Мету ще не закрито", sk: "Cieľ je stále otvorený" }
    pub fn why_subtask(id: u64) {
        ru: "Остаётся подзадача #{id}", en: "Subtask #{id} stays open", uk: "Залишається підзадача #{id}", sk: "Podúloha #{id} zostáva otvorená",
    }
    pub fn why_shared() {
        ru: "В её папке работает другая задача",
        en: "Another task works in its folder",
        uk: "У її теці працює інша задача",
        sk: "V jej priečinku pracuje iná úloha",
    }
    pub fn why_not_isolated() {
        ru: "Работает не в своём дереве",
        en: "Works outside a worktree of its own",
        uk: "Працює не у своєму дереві",
        sk: "Nepracuje vo vlastnom strome",
    }
    pub fn why_unclear(why: &str) {
        ru: "Git не ответил: {why}",
        en: "Git could not tell: {why}",
        uk: "Git не відповів: {why}",
        sk: "Git nevedel povedať: {why}",
    }
    pub fn why_unknown() { ru: "Её держит служба", en: "The service holds it", uk: "Її тримає служба", sk: "Služba ju drží" }
    /// The finished tasks' head.
    pub fn finished_head(count: &str, size: &str) {
        ru: "Можно архивировать: {count}, до {size}",
        en: "Ready to archive: {count}, up to {size}",
        uk: "Можна архівувати: {count}, до {size}",
        sk: "Možno archivovať: {count}, najviac {size}",
    }
    /// One finished task.
    pub fn finished_row(title: &str, size: &str) { ru: "{title} · {size}", en: "{title} · {size}", uk: "{title} · {size}", sk: "{title} · {size}" }
    /// More finished tasks than listed.
    pub fn and_more(n: usize) { ru: "и ещё {n}", en: "and {n} more", uk: "і ще {n}", sk: "a ďalších {n}" }
    /// The button.
    pub fn archive_all(count: &str) { ru: "Архивировать: {count}", en: "Archive {count}", uk: "Архівувати: {count}", sk: "Archivovať: {count}" }
    /// After it archived.
    pub fn archived(count: &str) { ru: "В архиве: {count}", en: "Archived: {count}", uk: "В архіві: {count}", sk: "V archíve: {count}" }
    /// What a review subtask is asked to do (the agent reads this).
    pub fn review_task() {
        ru: "Проведи ревизию этой сессии: прочитай, что в ней изменено (git diff и журнал изменений), найди ошибки, \
            пропуски и риски. Только чтение: ничего не меняй. В конце дай короткий отчёт — что хорошо, что исправить, что \
            проверить.",
        en: "Review this session: read what it changed (git diff and its history), look for mistakes, gaps and risks. \
            Read-only: change nothing. End with a short report — what is good, what to fix, what to check.",
        uk: "Проведи ревізію цієї сесії: прочитай, що в ній змінено (git diff та журнал змін), знайди помилки, пропуски та \
            ризики. Лише читання: нічого не змінюй. Наприкінці дай короткий звіт — що добре, що виправити, що перевірити.",
        sk: "Preveď revíziu tejto relácie: prečítaj, čo sa v nej zmenilo (git diff a história), nájdi chyby, medzery a \
            riziká. Iba čítanie: nič nemeň. Na konci daj krátku správu — čo je dobré, čo opraviť, čo overiť."
    }
    pub fn close_checking() {
        ru: "Проверяю, можно ли закрыть…",
        en: "Checking whether it may be closed…",
        uk: "Перевіряю, чи можна закрити…",
        sk: "Overujem, či sa dá zavrieť…",
    }
    pub fn close_archived(found: &str) {
        ru: "Закрыто и убрано в архив: {found}",
        en: "Closed and archived: {found}",
        uk: "Закрито й прибрано в архів: {found}",
        sk: "Zatvorené a archivované: {found}",
    }
    pub fn close_finishing(missing: &str) {
        ru: "Закрыть пока нельзя — не хватает: {missing}. Подзадача доводит и объяснит, что осталось",
        en: "Not closed yet — missing: {missing}. A subtask finishes it and tells what is left",
        uk: "Закрити поки не можна — бракує: {missing}. Підзадача доводить і пояснить, що лишилося",
        sk: "Zatiaľ sa nedá zavrieť — chýba: {missing}. Podúloha to dokončí a vysvetlí, čo zostáva",
    }
    pub fn close_kept(missing: &str) {
        ru: "Закрыть пока нельзя: {missing}",
        en: "Not closed yet: {missing}",
        uk: "Закрити поки не можна: {missing}",
        sk: "Zatiaľ sa nedá zavrieť: {missing}",
    }
}
