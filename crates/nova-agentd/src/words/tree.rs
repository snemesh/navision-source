// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a session's worktree says: why one was not made or removed, and
//! what keeps one from going.

use nova_words::lang::Forms;

const FILES: Forms = Forms { ru: ["файл", "файла", "файлов"], en: ["file", "files"], uk: ["файл", "файли", "файлів"], sk: ["súbor", "súbory", "súborov"] };
const COMMITS: Forms = Forms {
    ru: ["коммит", "коммита", "коммитов"],
    en: ["commit", "commits"],
    uk: ["коміт", "коміти", "комітів"],
    sk: ["commit", "commity", "commitov"],
};

/// «3 файла с изменениями».
pub fn changed_files(n: usize) -> String {
    changed(&FILES.count(n))
}

/// «2 коммита на ветке nova/7».
pub fn commits_on(n: usize, branch: &str) -> String {
    on_branch(&COMMITS.count(n), branch)
}

/// «2 коммита на ветке nova/s3, не отправлено: 1 коммит».
pub fn not_pushed(why: &str, n: usize) -> String {
    unpushed_of(why, &COMMITS.count(n))
}

type Shown<'a> = &'a dyn std::fmt::Display;

nova_words::phrases! {
    pub fn offer_changed() {
        ru: "Состав проекта или состояние задач изменились. Откройте отчёт ещё раз",
        en: "Project membership or task state changed. Reopen the report",
        uk: "Склад проєкту або стан завдань змінилися. Відкрийте звіт ще раз",
        sk: "Zloženie projektu alebo stav úloh sa zmenili. Otvorte prehľad znova",
    }
    pub fn build_not_removed(path: Shown<'_>, err: Shown<'_>) {
        ru: "Сборка {path} не удалена: {err}",
        en: "The build {path} was not removed: {err}",
        uk: "Збірку {path} не видалено: {err}",
        sk: "Zostavenie {path} sa neodstránilo: {err}",
    }
    fn changed(files: &str) { ru: "{files} с изменениями", en: "{files} with changes", uk: "{files} зі змінами", sk: "{files} so zmenami" }
    fn on_branch(commits: &str, branch: &str) {
        ru: "{commits} на ветке {branch}",
        en: "{commits} on branch {branch}",
        uk: "{commits} на гілці {branch}",
        sk: "{commits} na vetve {branch}",
    }

    pub fn git_did_not_start(err: Shown<'_>) {
        ru: "git не запустился: {err}",
        en: "git did not start: {err}",
        uk: "git не запустився: {err}",
        sk: "git sa nespustil: {err}",
    }
    pub fn git_failed() { ru: "git завершился с ошибкой", en: "git ended with an error", uk: "git завершився з помилкою", sk: "git skončil chybou" }
    pub fn no_commits() {
        ru: "в репозитории ещё нет коммитов: рабочему дереву не от чего начаться",
        en: "the repository has no commits yet: the worktree has nothing to start from",
        uk: "у репозиторії ще немає комітів: робочому дереву нема від чого почати",
        sk: "repozitár ešte nemá commity: pracovný strom nemá z čoho začať",
    }
    pub fn cannot_create(path: Shown<'_>, err: Shown<'_>) {
        ru: "не создать {path}: {err}",
        en: "cannot create {path}: {err}",
        uk: "не створити {path}: {err}",
        sk: "nedá sa vytvoriť {path}: {err}",
    }
    pub fn cannot_mark(err: Shown<'_>) {
        ru: "не записать начало рабочего дерева: {err}",
        en: "cannot write down where the worktree starts: {err}",
        uk: "не записати початок робочого дерева: {err}",
        sk: "nedá sa zapísať začiatok pracovného stromu: {err}",
    }
    pub fn cannot_open(path: Shown<'_>, err: Shown<'_>) {
        ru: "не открыть {path}: {err}",
        en: "cannot open {path}: {err}",
        uk: "не відкрити {path}: {err}",
        sk: "nedá sa otvoriť {path}: {err}",
    }
    pub fn cannot_append(path: Shown<'_>, err: Shown<'_>) {
        ru: "не дописать {path}: {err}",
        en: "cannot append to {path}: {err}",
        uk: "не дописати {path}: {err}",
        sk: "nedá sa dopísať {path}: {err}",
    }
    pub fn changes_unchecked(err: Shown<'_>) {
        ru: "не удалось проверить изменения: {err}",
        en: "the changes could not be checked: {err}",
        uk: "не вдалося перевірити зміни: {err}",
        sk: "zmeny sa nepodarilo skontrolovať: {err}",
    }
    pub fn other_branch() { ru: "в нём другая ветка", en: "another branch is checked out in it", uk: "у ньому інша гілка", sk: "je v ňom iná vetva" }
    pub fn start_unknown() {
        ru: "не найдено, от чего оно началось",
        en: "what it started from is not found",
        uk: "не знайдено, від чого воно почалося",
        sk: "nenašlo sa, z čoho začal",
    }
    pub fn commits_uncounted(err: Shown<'_>) {
        ru: "не удалось сосчитать коммиты: {err}",
        en: "the commits could not be counted: {err}",
        uk: "не вдалося порахувати коміти: {err}",
        sk: "commity sa nepodarilo spočítať: {err}",
    }
    pub fn too_late() {
        ru: "рабочее дерево выбирают до первого сообщения",
        en: "a worktree is chosen before the first message",
        uk: "робоче дерево вибирають до першого повідомлення",
        sk: "pracovný strom sa vyberá pred prvou správou",
    }
    pub fn preparing() {
        ru: "рабочее дерево уже готовится",
        en: "the worktree is already being prepared",
        uk: "робоче дерево вже готується",
        sk: "pracovný strom sa už pripravuje",
    }
    pub fn no_thread(err: Shown<'_>) {
        ru: "не удалось запустить поток для рабочего дерева: {err}",
        en: "no thread could start for the worktree: {err}",
        uk: "не вдалося запустити потік для робочого дерева: {err}",
        sk: "vlákno pre pracovný strom sa nepodarilo spustiť: {err}",
    }
    pub fn closed_meanwhile(id: u64) {
        ru: "сессию {id} закрыли, пока готовилось её рабочее дерево",
        en: "session {id} was closed while its worktree was being prepared",
        uk: "сесію {id} закрили, поки готувалося її робоче дерево",
        sk: "relácia {id} bola zatvorená, kým sa pripravoval jej pracovný strom",
    }
    pub fn still_preparing() {
        ru: "рабочее дерево сессии ещё готовится",
        en: "the session's worktree is still being prepared",
        uk: "робоче дерево сесії ще готується",
        sk: "pracovný strom relácie sa ešte pripravuje",
    }
    pub fn being_removed(cwd: &str) {
        ru: "рабочее дерево {cwd} сейчас удаляется",
        en: "the worktree {cwd} is being removed now",
        uk: "робоче дерево {cwd} зараз видаляється",
        sk: "pracovný strom {cwd} sa práve odstraňuje",
    }
    pub fn not_ours(path: &str) {
        ru: "{path} — не рабочее дерево Помощника",
        en: "{path} is not a worktree of Assistant",
        uk: "{path} — не робоче дерево Помічника",
        sk: "{path} nie je pracovný strom Asistenta",
    }
    pub fn in_use() {
        ru: "в этом рабочем дереве идёт сессия: закройте её сначала",
        en: "a session runs in this worktree: close it first",
        uk: "у цьому робочому дереві йде сесія: спершу закрийте її",
        sk: "v tomto pracovnom strome beží relácia: najprv ju zatvorte",
    }
    pub fn made_by_others(path: Shown<'_>) {
        ru: "{path} сделано не Помощником: его не трогаем",
        en: "{path} was not made by Assistant: it is left alone",
        uk: "{path} зроблено не Помічником: його не чіпаємо",
        sk: "{path} nevytvoril Asistent: nechávame ho tak",
    }
    pub fn not_removed(err: Shown<'_>) {
        ru: "не удалось удалить: {err}",
        en: "could not remove it: {err}",
        uk: "не вдалося видалити: {err}",
        sk: "nepodarilo sa odstrániť: {err}",
    }
    pub fn thread_failed(err: Shown<'_>) {
        ru: "не удалось запустить поток: {err}",
        en: "the thread could not start: {err}",
        uk: "не вдалося запустити потік: {err}",
        sk: "vlákno sa nepodarilo spustiť: {err}",
    }
    pub fn not_in_git() {
        ru: "папка не в git-репозитории: рабочее дерево не из чего сделать",
        en: "the folder is not in a git repository: there is nothing to make a worktree from",
        uk: "тека не в git-репозиторії: робоче дерево нема з чого зробити",
        sk: "priečinok nie je v git repozitári: pracovný strom nie je z čoho vytvoriť",
    }
    pub fn not_made(why: &str) {
        ru: "рабочее дерево не создано: {why}",
        en: "the worktree was not made: {why}",
        uk: "робоче дерево не створено: {why}",
        sk: "pracovný strom sa nevytvoril: {why}",
    }
    fn unpushed_of(why: &str, commits: &str) {
        ru: "{why}, не отправлено: {commits}",
        en: "{why}, not pushed: {commits}",
        uk: "{why}, не надіслано: {commits}",
        sk: "{why}, neodoslané: {commits}",
    }
    pub fn removed() { ru: "Рабочее дерево удалено", en: "The worktree is removed", uk: "Робоче дерево видалено", sk: "Pracovný strom je odstránený" }
    pub fn removed_branch_kept(branch: &str) {
        ru: "Рабочее дерево удалено, ветка {branch} оставлена: все её коммиты отправлены",
        en: "The worktree is removed, branch {branch} is kept: all its commits are pushed",
        uk: "Робоче дерево видалено, гілку {branch} залишено: усі її коміти надіслано",
        sk: "Pracovný strom je odstránený, vetva {branch} zostáva: všetky jej commity sú odoslané",
    }
    pub fn kept_because(why: &str) {
        ru: "Рабочее дерево оставлено: {why}",
        en: "The worktree is kept: {why}",
        uk: "Робоче дерево залишено: {why}",
        sk: "Pracovný strom zostáva: {why}",
    }
    pub fn command_did_not_start(err: Shown<'_>) {
        ru: "команда не запустилась: {err}",
        en: "the command did not start: {err}",
        uk: "команда не запустилася: {err}",
        sk: "príkaz sa nespustil: {err}",
    }
    pub fn exit_code(code: i32) { ru: "код {code}", en: "code {code}", uk: "код {code}", sk: "kód {code}" }
    pub fn killed() { ru: "прервана сигналом", en: "killed by a signal", uk: "перервана сигналом", sk: "prerušený signálom" }
    pub fn archive_failed(command: &str, how: &str, said: &str) {
        ru: "При архиве «{command}» не удалось ({how}): {said}",
        en: "On archive, «{command}» failed ({how}): {said}",
        uk: "Під час архівації «{command}» не вдалося ({how}): {said}",
        sk: "Pri archivácii «{command}» zlyhal ({how}): {said}",
    }
    /// The first line of a failed command's card: its output follows.
    pub fn archive_failed_head(command: &str, how: &str) {
        ru: "При архиве «{command}» не удалось ({how})",
        en: "On archive, «{command}» failed ({how})",
        uk: "Під час архівації «{command}» не вдалося ({how})",
        sk: "Pri archivácii «{command}» zlyhal ({how})",
    }
    /// What a notice calls a chat that has no name yet.
    pub fn chat_on(branch: &str) {
        ru: "Чат на ветке {branch}",
        en: "Chat on branch {branch}",
        uk: "Чат на гілці {branch}",
        sk: "Chat na vetve {branch}",
    }
    pub fn restored_from_branch(branch: &str) {
        ru: "Рабочее дерево возвращено из ветки {branch} с её коммитами",
        en: "The worktree is back from branch {branch}, with its commits",
        uk: "Робоче дерево повернуто з гілки {branch} з її комітами",
        sk: "Pracovný strom je späť z vetvy {branch} aj s jej commitmi",
    }
    pub fn restored_fresh(branch: &str, from: &str) {
        ru: "Рабочее дерево создано заново от {from}, ветка {branch}: когда чат ушёл в архив, в нём ничего не было",
        en: "The worktree is made again from {from}, branch {branch}: it held nothing when the chat was archived",
        uk: "Робоче дерево створено заново від {from}, гілка {branch}: коли чат пішов в архів, у ньому нічого не було",
        sk: "Pracovný strom je vytvorený znova z {from}, vetva {branch}: keď išiel chat do archívu, nebolo v ňom nič",
    }
    pub fn stale_start(start: &str, why: &str) {
        ru: "Рабочее дерево начато от {start}, как при прошлом обновлении: git fetch не удался ({why}). На удалённом могут быть новые коммиты",
        en: "The worktree starts from {start} as last fetched: git fetch failed ({why}). The remote may have newer commits",
        uk: "Робоче дерево почато від {start}, як під час минулого оновлення: git fetch не вдався ({why}). На віддаленому можуть бути нові коміти",
        sk: "Pracovný strom začína od {start} z posledného stiahnutia: git fetch zlyhal ({why}). Vzdialený repozitár môže mať novšie commity",
    }
    pub fn not_restored(why: &str, folder: Shown<'_>) {
        ru: "Рабочее дерево чата удалено при архиве и не вернулось ({why}). Чат продолжится в папке {folder}, новым разговором агента",
        en: "The chat's worktree was removed on archive and did not come back ({why}). The chat goes on in {folder}, in a new agent conversation",
        uk: "Робоче дерево чату видалено під час архівації, і воно не повернулося ({why}). Чат продовжиться в теці {folder}, новою розмовою агента",
        sk: "Pracovný strom chatu sa pri archivácii odstránil a nevrátil sa ({why}). Chat pokračuje v priečinku {folder}, novým rozhovorom agenta",
    }
    pub fn no_folder(agent: &str, folder: &str) {
        ru: "{agent} не запустился: нет папки чата {folder}",
        en: "cannot start {agent}: the chat's folder {folder} does not exist",
        uk: "{agent} не запустився: немає теки чату {folder}",
        sk: "{agent} sa nespustil: priečinok chatu {folder} neexistuje",
    }
    pub fn open_there(id: u64) {
        ru: "здесь работает открытый чат {id}",
        en: "open chat {id} works here",
        uk: "тут працює відкритий чат {id}",
        sk: "pracuje tu otvorený chat {id}",
    }
    pub fn not_leased(path: Shown<'_>) {
        ru: "{path} не удалён: служба не разрешала его трогать",
        en: "{path} is not removed: the service gave no leave to touch it",
        uk: "{path} не видалено: служба не дозволяла його чіпати",
        sk: "{path} sa neodstránil: služba nedovolila naň siahnuť",
    }
    pub fn tidying() {
        ru: "в нём ещё идёт команда уборки при архиве",
        en: "the clean-up command on archive still runs in it",
        uk: "у ньому ще йде команда прибирання під час архівації",
        sk: "ešte v ňom beží príkaz upratovania pri archivácii",
    }
    pub fn service_stopping() {
        ru: "служба Помощника останавливается: ничего не удалено",
        en: "the assistant's service is stopping: nothing is removed",
        uk: "служба Помічника зупиняється: нічого не видалено",
        sk: "služba Asistenta sa zastavuje: nič sa neodstránilo",
    }
    pub fn reopened() {
        ru: "чат вернули из архива",
        en: "the chat is back from the archive",
        uk: "чат повернули з архіву",
        sk: "chat sa vrátil z archívu",
    }
    pub fn stopped_reopened() {
        ru: "остановлено: чат вернули из архива",
        en: "stopped: the chat is back from the archive",
        uk: "зупинено: чат повернули з архіву",
        sk: "zastavené: chat sa vrátil z archívu",
    }
}
