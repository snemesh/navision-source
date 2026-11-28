// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Освободить место» says: why something may go, why it stays.

use nova_words::lang::Forms;

const COMMITS: Forms = Forms {
    ru: ["коммит", "коммита", "коммитов"],
    en: ["commit", "commits"],
    uk: ["коміт", "коміти", "комітів"],
    sk: ["commit", "commity", "commitov"],
};

/// «1 коммит есть только здесь».
pub fn only_here(n: usize) -> String {
    only_here_of(&COMMITS.count(n))
}

/// «2 коммита, все на сервере или в основной ветке».
pub fn all_kept_elsewhere(n: usize) -> String {
    kept_elsewhere_of(&COMMITS.count(n))
}

/// «в ней работает программа nova-comp (pid 42)».
pub fn program(name: &str, pid: u32) -> String {
    program_of(name, &pid.to_string())
}

nova_words::phrases! {
    fn only_here_of(commits: &str) {
        ru: "{commits} есть только здесь",
        en: "{commits} only here",
        uk: "{commits} є тільки тут",
        sk: "{commits} len tu",
    }
    fn kept_elsewhere_of(commits: &str) {
        ru: "{commits}, все на сервере или в основной ветке",
        en: "{commits}, all on the server or in the main branch",
        uk: "{commits}, усі на сервері або в основній гілці",
        sk: "{commits}, všetky na serveri alebo v hlavnej vetve",
    }
    fn program_of(name: &str, pid: &str) {
        ru: "в ней работает программа {name} (pid {pid})",
        en: "program {name} (pid {pid}) works in it",
        uk: "у ній працює програма {name} (pid {pid})",
        sk: "pracuje v ňom program {name} (pid {pid})",
    }
    pub fn empty_tree() {
        ru: "закрытая задача: ни правок, ни новых коммитов",
        en: "a closed task: no changes, no new commits",
        uk: "закрита задача: ні правок, ні нових комітів",
        sk: "uzavretá úloha: žiadne zmeny ani nové commity",
    }
    pub fn branch_kept_elsewhere() {
        ru: "все коммиты ветки на сервере или в основной ветке",
        en: "all the branch's commits are on the server or in the main branch",
        uk: "усі коміти гілки на сервері або в основній гілці",
        sk: "všetky commity vetvy sú na serveri alebo v hlavnej vetve",
    }
    pub fn cargo_build() {
        ru: "сборка Cargo: соберётся заново",
        en: "a Cargo build: it is built again",
        uk: "збірка Cargo: збереться знову",
        sk: "zostava Cargo: zostaví sa znova",
    }
    pub fn target_in_git() {
        ru: "target/ не игнорируется git: в нём может быть работа",
        en: "git does not ignore target/: there may be work in it",
        uk: "git не ігнорує target/: у ньому може бути робота",
        sk: "git neignoruje target/: môže v ňom byť práca",
    }
    pub fn not_ours() {
        ru: "рабочее дерево сделано не Помощником",
        en: "the worktree was not made by Assistant",
        uk: "робоче дерево зроблене не Помічником",
        sk: "pracovný strom nevytvoril Asistent",
    }
    pub fn sandbox_stopped(name: &str) {
        ru: "копия NovaOS «{name}» остановлена",
        en: "NovaOS copy «{name}» is stopped",
        uk: "копія NovaOS «{name}» зупинена",
        sk: "kópia NovaOS «{name}» je zastavená",
    }
    pub fn sandbox_running(name: &str) {
        ru: "копия NovaOS «{name}» запущена",
        en: "NovaOS copy «{name}» is running",
        uk: "копія NovaOS «{name}» запущена",
        sk: "kópia NovaOS «{name}» beží",
    }
    pub fn sandbox_unknown(err: &str) {
        ru: "не узнать, запущена ли копия: {err}",
        en: "cannot tell whether the copy runs: {err}",
        uk: "не дізнатися, чи запущена копія: {err}",
        sk: "nedá sa zistiť, či kópia beží: {err}",
    }
    pub fn main_folder() { ru: "основная папка проекта", en: "the project's main folder", uk: "основна папка проєкту", sk: "hlavný priečinok projektu" }
    pub fn open_chat() {
        ru: "в ней работает открытый чат",
        en: "an open chat works in it",
        uk: "у ній працює відкритий чат",
        sk: "pracuje v ňom otvorený chat",
    }
    pub fn sealed() {
        ru: "отсюда NovaOS ставится или работает",
        en: "NovaOS is installed or runs from here",
        uk: "звідси NovaOS ставиться або працює",
        sk: "odtiaľto sa NovaOS inštaluje alebo beží",
    }
    pub fn gone() {
        ru: "больше не найдено: уже удалено или изменилось",
        en: "no longer found: already removed or changed",
        uk: "більше не знайдено: уже видалено або змінилося",
        sk: "už sa nenašlo: už odstránené alebo zmenené",
    }
    pub fn already() {
        ru: "уборка уже идёт: дождитесь её конца",
        en: "a clean-up already runs: wait for it to end",
        uk: "прибирання вже йде: дочекайтеся його кінця",
        sk: "upratovanie už beží: počkajte na jeho koniec",
    }
    pub fn settling() {
        ru: "в рабочей папке чата ещё идёт команда уборки: удалите, когда она кончится",
        en: "the chat's clean-up command still runs in its worktree: delete it once that ends",
        uk: "у робочій теці чату ще йде команда прибирання: видаліть, коли вона закінчиться",
        sk: "v pracovnom priečinku četu ešte beží príkaz upratovania: odstráňte ho, keď skončí",
    }
    pub fn being_erased() {
        ru: "чат удаляется навсегда: вернуть его уже нельзя",
        en: "the chat is being deleted for good: it cannot come back",
        uk: "чат видаляється назавжди: повернути його вже не можна",
        sk: "chat sa maže natrvalo: už sa nedá vrátiť",
    }
    pub fn reopened() {
        ru: "чат снова открыт: он не удалён",
        en: "the chat is open again: it was not deleted",
        uk: "чат знову відкрито: його не видалено",
        sk: "čet je znova otvorený: neodstránil sa",
    }
    pub fn not_this_kind() { ru: "не тот вид", en: "not this kind", uk: "не той вид", sk: "nie tento druh" }
}

#[cfg(test)]
mod tests {
    use nova_words::lang::{with, Lang};

    #[test]
    fn counts_agree_with_their_numbers() {
        assert_eq!(with(Lang::Ru, || super::only_here(3)), "3 коммита есть только здесь");
        assert_eq!(with(Lang::En, || super::all_kept_elsewhere(1)), "1 commit, all on the server or in the main branch");
        assert_eq!(with(Lang::Ru, || super::program("nova-comp", 42)), "в ней работает программа nova-comp (pid 42)");
    }
}
