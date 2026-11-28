// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the sidebar and the project page say: sessions, groups and
//! their archive, history, and a project's folders, roles and menu.

nova_words::phrases! {
    pub fn on_profile(about: &str, profile: &str) {
        ru: "{about} · профиль {profile}",
        en: "{about} · profile {profile}",
        uk: "{about} · профіль {profile}",
        sk: "{about} · profil {profile}",
    }
    pub fn checking_agents() {
        ru: "Проверяю, какие агенты вошли…",
        en: "Checking which agents are signed in…",
        uk: "Перевіряю, які агенти ввійшли…",
        sk: "Overujem, ktorí agenti sú prihlásení…",
    }
    pub fn archived() { ru: "в архиве", en: "archived", uk: "в архіві", sk: "v archíve" }
    pub fn move_up() { ru: "Переместить выше", en: "Move up", uk: "Перемістити вище", sk: "Posunúť vyššie" }
    pub fn move_down() { ru: "Переместить ниже", en: "Move down", uk: "Перемістити нижче", sk: "Posunúť nižšie" }
    pub fn archive() { ru: "В архив", en: "Archive", uk: "В архів", sk: "Do archívu" }
    pub fn archive_n(count: usize) { ru: "Архив · {count}", en: "Archive · {count}", uk: "Архів · {count}", sk: "Archív · {count}" }
    pub fn restore() { ru: "Вернуть", en: "Restore", uk: "Повернути", sk: "Vrátiť" }
    pub fn group_menu(title: &str) {
        ru: "Меню группы «{title}»",
        en: "The menu of group «{title}»",
        uk: "Меню групи «{title}»",
        sk: "Ponuka skupiny «{title}»",
    }
    pub fn dispatcher_named(title: &str) {
        ru: "Диспетчер проекта «{title}»",
        en: "The Dispatcher of project «{title}»",
        uk: "Диспетчер проєкту «{title}»",
        sk: "Dispečer projektu «{title}»",
    }
    pub fn move_named_up(title: &str) {
        ru: "Переместить «{title}» выше",
        en: "Move «{title}» up",
        uk: "Перемістити «{title}» вище",
        sk: "Posunúť «{title}» vyššie",
    }
    pub fn move_named_down(title: &str) {
        ru: "Переместить «{title}» ниже",
        en: "Move «{title}» down",
        uk: "Перемістити «{title}» нижче",
        sk: "Posunúť «{title}» nižšie",
    }
    pub fn archive_named(title: &str) { ru: "«{title}» в архив", en: "Archive «{title}»", uk: "«{title}» в архів", sk: "«{title}» do archívu" }
    pub fn restore_named(title: &str) {
        ru: "Вернуть «{title}» из архива",
        en: "Restore «{title}» from the archive",
        uk: "Повернути «{title}» з архіву",
        sk: "Vrátiť «{title}» z archívu",
    }
    pub fn history() { ru: "История", en: "History", uk: "Історія", sk: "História" }
    pub fn now() { ru: "сейчас", en: "now", uk: "зараз", sk: "teraz" }
    pub fn minutes(n: i64) { ru: "{n} мин", en: "{n} min", uk: "{n} хв", sk: "{n} min" }
    pub fn hours(n: i64) { ru: "{n} ч", en: "{n} h", uk: "{n} год", sk: "{n} h" }
    pub fn days(n: i64) { ru: "{n} дн", en: "{n} d", uk: "{n} дн", sk: "{n} d" }
    pub fn weeks(n: i64) { ru: "{n} нед", en: "{n} wk", uk: "{n} тиж", sk: "{n} týž" }
    pub fn resume(title: &str, from: &str) {
        ru: "Продолжить: {title} ({from})",
        en: "Continue: {title} ({from})",
        uk: "Продовжити: {title} ({from})",
        sk: "Pokračovať: {title} ({from})",
    }
    pub fn read_gone(title: &str, from: &str) {
        ru: "Читать: {title} ({from}), папки больше нет",
        en: "Read: {title} ({from}), its folder is gone",
        uk: "Читати: {title} ({from}), теки більше немає",
        sk: "Čítať: {title} ({from}), priečinok už neexistuje",
    }
    pub fn remove_tree(path: &str) {
        ru: "Удалить рабочее дерево {path}",
        en: "Remove the worktree {path}",
        uk: "Видалити робоче дерево {path}",
        sk: "Odstrániť pracovný strom {path}",
    }
    pub fn nothing_found() { ru: "Ничего не найдено", en: "Nothing found", uk: "Нічого не знайдено", sk: "Nič sa nenašlo" }
    pub fn no_sessions() { ru: "Сессий пока нет", en: "No sessions yet", uk: "Сесій поки немає", sk: "Zatiaľ žiadne relácie" }
    pub fn projects_caps() { ru: "ПРОЕКТЫ", en: "PROJECTS", uk: "ПРОЄКТИ", sk: "PROJEKTY" }
    pub fn new_session() { ru: "Новая сессия", en: "New session", uk: "Нова сесія", sk: "Nová relácia" }
    pub fn dispatcher_of(project: &str) { ru: "Диспетчер · {project}", en: "Dispatcher · {project}", uk: "Диспетчер · {project}", sk: "Dispečer · {project}" }
    pub fn search() { ru: "Поиск", en: "Search", uk: "Пошук", sk: "Hľadať" }
    pub fn tasks() { ru: "Задачи", en: "Tasks", uk: "Задачі", sk: "Úlohy" }
    pub fn new_task_in_project() { ru: "Новая задача в проекте", en: "New task in the project", uk: "Нова задача в проєкті", sk: "Nová úloha v projekte" }
    pub fn project_dispatcher() { ru: "Диспетчер проекта", en: "The project's Dispatcher", uk: "Диспетчер проєкту", sk: "Dispečer projektu" }
    pub fn project_status() { ru: "Статус проекта", en: "Project status", uk: "Статус проєкту", sk: "Stav projektu" }
    pub fn edit_project() { ru: "Изменить проект…", en: "Edit the project…", uk: "Змінити проєкт…", sk: "Upraviť projekt…" }
    pub fn about_project() {
        ru: "Папки, инструкции и агенты ролей. Вы говорите с Диспетчером проекта, он ставит задачи, а задачи берут подзадачи. Инструкции получает каждый \
             агент проекта.",
        en: "Folders, instructions and the roles' agents. You talk to the project's Dispatcher, it starts tasks, and tasks take subtasks. Every agent of the \
             project gets the instructions.",
        uk: "Теки, інструкції та агенти ролей. Ви говорите з Диспетчером проєкту, він ставить задачі, а задачі беруть підзадачі. Інструкції отримує кожен \
             агент проєкту.",
        sk: "Priečinky, pokyny a agenti rolí. Hovoríte s Dispečerom projektu, ten spúšťa úlohy a úlohy si berú podúlohy. Pokyny dostane každý agent projektu.",
    }
    pub fn new_project() { ru: "Новый проект", en: "New project", uk: "Новий проєкт", sk: "Nový projekt" }
    pub fn project_named(name: &str) { ru: "Проект «{name}»", en: "Project «{name}»", uk: "Проєкт «{name}»", sk: "Projekt «{name}»" }
    pub fn project() { ru: "Проект", en: "Project", uk: "Проєкт", sk: "Projekt" }
    pub fn save() { ru: "Сохранить", en: "Save", uk: "Зберегти", sk: "Uložiť" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn folders() { ru: "Папки", en: "Folders", uk: "Теки", sk: "Priečinky" }
    pub fn folders_sub() {
        ru: "первая — главная: там работают Диспетчер и задачи",
        en: "the first is the main one: the Dispatcher and the tasks work there",
        uk: "перша — головна: там працюють Диспетчер і задачі",
        sk: "prvý je hlavný: tam pracujú Dispečer a úlohy",
    }
    pub fn instructions_sub() {
        ru: "каждому агенту проекта",
        en: "for every agent of the project",
        uk: "кожному агентові проєкту",
        sk: "každému agentovi projektu",
    }
    pub fn roles() { ru: "Роли", en: "Roles", uk: "Ролі", sk: "Roly" }
    pub fn on_archive() { ru: "При архиве чата", en: "When a chat is archived", uk: "Під час архівації чату", sk: "Pri archivácii chatu" }
    pub fn on_archive_sub() { ru: "в его рабочем дереве", en: "in its worktree", uk: "у його робочому дереві", sk: "v jeho pracovnom strome" }
    pub fn remove_pushed() {
        ru: "Удалять рабочее дерево, если все коммиты отправлены",
        en: "Remove the worktree when all its commits are pushed",
        uk: "Видаляти робоче дерево, якщо всі коміти надіслано",
        sk: "Odstrániť pracovný strom, keď sú všetky commity odoslané",
    }
    pub fn on_archive_about() {
        ru: "Вывод команды остаётся в чате в архиве. Дерево без изменений удаляется всегда, \
             с правками или неотправленными коммитами — остаётся.",
        en: "The command's output stays in the archived chat. A worktree with no changes is always removed, \
             one with edits or unpushed commits stays.",
        uk: "Вивід команди лишається в чаті в архіві. Дерево без змін видаляється завжди, \
             з правками чи ненадісланими комітами — лишається.",
        sk: "Výstup príkazu zostáva v archivovanom chate. Strom bez zmien sa odstráni vždy, \
             s úpravami alebo neodoslanými commitmi zostáva.",
    }
    pub fn roles_sub() { ru: "агент · модель · усилие", en: "agent · model · effort", uk: "агент · модель · зусилля", sk: "agent · model · úsilie" }
    pub fn no_folders() {
        ru: "Папок пока нет: добавьте главную",
        en: "No folders yet: add the main one",
        uk: "Тек поки немає: додайте головну",
        sk: "Zatiaľ žiadne priečinky: pridajte hlavný",
    }
    pub fn main_folder() { ru: "главная", en: "main", uk: "головна", sk: "hlavný" }
    pub fn add_folder() { ru: "Добавить папку…", en: "Add a folder…", uk: "Додати теку…", sk: "Pridať priečinok…" }
    pub fn delete_ask(name: &str) {
        ru: "Удалить «{name}»? Его Диспетчер уйдёт в архив, чаты и задачи останутся и будут работать с ролями системы.",
        en: "Delete «{name}»? Its dispatcher goes to the archive; its chats and tasks stay and work with the system's roles.",
        uk: "Видалити «{name}»? Його Диспетчер піде в архів, чати й задачі лишаться й працюватимуть із ролями системи.",
        sk: "Odstrániť «{name}»? Jeho dispečer pôjde do archívu, čety a úlohy zostanú a budú pracovať s rolami systému.",
    }
    pub fn delete() { ru: "Удалить", en: "Delete", uk: "Видалити", sk: "Odstrániť" }
    pub fn keep() { ru: "Оставить", en: "Keep", uk: "Залишити", sk: "Ponechať" }
    pub fn delete_project() { ru: "Удалить проект…", en: "Delete the project…", uk: "Видалити проєкт…", sk: "Odstrániť projekt…" }
    pub fn rename() { ru: "Переименовать", en: "Rename", uk: "Перейменувати", sk: "Premenovať" }
    pub fn open_folder() { ru: "Открыть папку", en: "Open the folder", uk: "Відкрити теку", sk: "Otvoriť priečinok" }
    pub fn copy_title() { ru: "Скопировать название", en: "Copy the name", uk: "Скопіювати назву", sk: "Kopírovať názov" }
    pub fn copy_path() { ru: "Скопировать путь", en: "Copy the path", uk: "Скопіювати шлях", sk: "Kopírovať cestu" }
    pub fn open_beside() { ru: "Открыть рядом", en: "Open beside", uk: "Відкрити поруч", sk: "Otvoriť vedľa" }
    pub fn chat_menu() { ru: "Меню чата", en: "Chat menu", uk: "Меню чату", sk: "Ponuka chatu" }
    pub fn name_hint() { ru: "Название чата", en: "The chat's name", uk: "Назва чату", sk: "Názov chatu" }
}
