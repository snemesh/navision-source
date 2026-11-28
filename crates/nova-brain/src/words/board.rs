// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the «Доска проекта» page says ([`crate::board`]).

nova_words::phrases! {
    /// The page's title, the sidebar's row and the project menu's item.
    pub fn title() { ru: "Доска проекта", en: "Project board", uk: "Дошка проєкту", sk: "Tabuľa projektu" }
    /// The title row while the page is shown.
    pub fn titled(project: &str) {
        ru: "Доска проекта «{project}»",
        en: "Project board «{project}»",
        uk: "Дошка проєкту «{project}»",
        sk: "Tabuľa projektu «{project}»",
    }
    pub fn to_dispatcher() { ru: "Чат с Диспетчером", en: "Chat with the dispatcher", uk: "Чат із Диспетчером", sk: "Chat s dispečerom" }
    pub fn goal_label() { ru: "Цель проекта", en: "Project goal", uk: "Мета проєкту", sk: "Cieľ projektu" }
    pub fn goal_hint() {
        ru: "Что строим и зачем — одной фразой",
        en: "What we build and why, in one sentence",
        uk: "Що будуємо і навіщо — одним реченням",
        sk: "Čo staviame a prečo, jednou vetou",
    }
    pub fn no_goal() { ru: "Напишите цель проекта", en: "Write the project's goal", uk: "Напишіть мету проєкту", sk: "Napíšte cieľ projektu" }
    pub fn edit_goal() { ru: "Изменить цель проекта", en: "Change the project's goal", uk: "Змінити мету проєкту", sk: "Zmeniť cieľ projektu" }
    /// «Готово 1 из 5».
    pub fn done_of(done: u32, all: u32) { ru: "Готово {done} из {all}", en: "{done} of {all} done", uk: "Готово {done} з {all}", sk: "Hotovo {done} z {all}" }
    pub fn plan() { ru: "План", en: "Plan", uk: "План", sk: "Plán" }
    pub fn add_work() { ru: "Добавить работу", en: "Add work", uk: "Додати роботу", sk: "Pridať prácu" }
    pub fn no_works() {
        ru: "Работ пока нет. Диспетчер разложит работу проекта сам, или добавьте свою.",
        en: "No work yet. The dispatcher breaks the project's work down itself, or add your own.",
        uk: "Робіт поки немає. Диспетчер розкладе роботу проєкту сам, або додайте свою.",
        sk: "Zatiaľ žiadna práca. Dispečer si prácu projektu rozloží sám, alebo pridajte vlastnú.",
    }
    pub fn no_open_works() {
        ru: "Все работы завершены. Диспетчер разложит новую сам, или добавьте свою.",
        en: "All work is finished. The dispatcher lays out new work itself, or add your own.",
        uk: "Усі роботи завершено. Диспетчер розкладе нову сам, або додайте свою.",
        sk: "Všetka práca je dokončená. Dispečer si novú rozloží sám, alebo pridajte vlastnú.",
    }
    pub fn show_ended(n: usize) { ru: "Показать завершённые ({n})", en: "Show finished ({n})", uk: "Показати завершені ({n})", sk: "Zobraziť dokončené ({n})" }
    pub fn hide_ended() { ru: "Скрыть завершённые", en: "Hide finished", uk: "Сховати завершені", sk: "Skryť dokončené" }
    pub fn notes() { ru: "Заметки", en: "Notes", uk: "Нотатки", sk: "Poznámky" }
    pub fn notes_sub() {
        ru: "Их читают Диспетчер и задачи проекта.",
        en: "The dispatcher and the project's tasks read them.",
        uk: "Їх читають Диспетчер і задачі проєкту.",
        sk: "Čítajú ich dispečer a úlohy projektu.",
    }
    pub fn note_hint() {
        ru: "Напишите заметку для Диспетчера и задач…",
        en: "Write a note for the dispatcher and the tasks…",
        uk: "Напишіть нотатку для Диспетчера і задач…",
        sk: "Napíšte poznámku pre dispečera a úlohy…",
    }
    /// Before the kind's chips: «Это: решение · договорённость · находка».
    pub fn it_is() { ru: "Это", en: "It is a", uk: "Це", sk: "Je to" }
    /// Before the works' chips: «для: всех · w2 · w3».
    pub fn for_works() { ru: "для", en: "for", uk: "для", sk: "pre" }
    pub fn for_all() { ru: "всех", en: "all", uk: "всіх", sk: "všetkých" }
    pub fn write() { ru: "Записать", en: "Write", uk: "Записати", sk: "Zapísať" }
    pub fn decision() { ru: "решение", en: "decision", uk: "рішення", sk: "rozhodnutie" }
    pub fn contract() { ru: "договорённость", en: "agreement", uk: "домовленість", sk: "dohoda" }
    pub fn finding() { ru: "находка", en: "finding", uk: "знахідка", sk: "nález" }
    pub fn decision_help() {
        ru: "Решение — что решили и почему.",
        en: "A decision: what was decided and why.",
        uk: "Рішення — що вирішили і чому.",
        sk: "Rozhodnutie: čo sa rozhodlo a prečo.",
    }
    pub fn contract_help() {
        ru: "Договорённость — что обещано соседним работам.",
        en: "An agreement: what is promised to the works beside it.",
        uk: "Домовленість — що обіцяно сусіднім роботам.",
        sk: "Dohoda: čo je sľúbené susedným prácam.",
    }
    pub fn finding_help() {
        ru: "Находка — что нашли в чужой работе.",
        en: "A finding: what was found in another work.",
        uk: "Знахідка — що знайшли в чужій роботі.",
        sk: "Nález: čo sa našlo v inej práci.",
    }
    /// A decision for nobody in particular.
    pub fn sees_all_quiet() {
        ru: "Диспетчер прочтёт её со следующей новостью, задачи — на доске.",
        en: "The dispatcher reads it with its next news, the tasks on the board.",
        uk: "Диспетчер прочитає її з наступною новиною, задачі — на дошці.",
        sk: "Dispečer si ju prečíta s ďalšou správou, úlohy na tabuli.",
    }
    /// An agreement or a finding for nobody in particular.
    pub fn sees_all() {
        ru: "Диспетчер узнает сразу, задачи прочтут её на доске.",
        en: "The dispatcher hears at once, the tasks read it on the board.",
        uk: "Диспетчер дізнається одразу, задачі прочитають її на дошці.",
        sk: "Dispečer sa to dozvie hneď, úlohy si ju prečítajú na tabuli.",
    }
    /// A decision for works whose `tasks` are named.
    pub fn sees_quiet(tasks: &str) {
        ru: "Диспетчер и {tasks} прочтут её со следующей новостью.",
        en: "The dispatcher and {tasks} read it with their next news.",
        uk: "Диспетчер і {tasks} прочитають її з наступною новиною.",
        sk: "Dispečer a {tasks} si ju prečítajú s ďalšou správou.",
    }
    /// An agreement or a finding for works whose `tasks` are named.
    pub fn sees(tasks: &str) {
        ru: "Диспетчер узнает сразу, {tasks} — когда закончат текущий шаг.",
        en: "The dispatcher hears at once, {tasks} when they finish the step they are on.",
        uk: "Диспетчер дізнається одразу, {tasks} — коли закінчать поточний крок.",
        sk: "Dispečer sa to dozvie hneď, {tasks} keď dokončia aktuálny krok.",
    }
    /// Joins the tasks a note goes to: «A» и «B».
    pub fn and() { ru: " и ", en: " and ", uk: " і ", sk: " a " }
    pub fn remove() { ru: "Убрать", en: "Remove", uk: "Прибрати", sk: "Odstrániť" }
    pub fn remove_note(author: &str) {
        ru: "Убрать заметку: {author}",
        en: "Remove the note: {author}",
        uk: "Прибрати нотатку: {author}",
        sk: "Odstrániť poznámku: {author}",
    }
    pub fn why_remove() {
        ru: "Почему заметка больше не нужна?",
        en: "Why is the note no longer needed?",
        uk: "Чому нотатка більше не потрібна?",
        sk: "Prečo už poznámka nie je potrebná?",
    }
    pub fn why_remove_hint() {
        ru: "Например: сделано, или записано в базе знаний",
        en: "For example: done, or written in the knowledge base",
        uk: "Наприклад: зроблено, або записано в базі знань",
        sk: "Napríklad: hotové, alebo zapísané v databáze znalostí",
    }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn save() { ru: "Сохранить", en: "Save", uk: "Зберегти", sk: "Uložiť" }
    pub fn add_to_plan() { ru: "Добавить в план", en: "Add to the plan", uk: "Додати в план", sk: "Pridať do plánu" }
    pub fn close() { ru: "Закрыть", en: "Close", uk: "Закрити", sk: "Zavrieť" }
    pub fn new_work() { ru: "Новая работа", en: "New work", uk: "Нова робота", sk: "Nová práca" }
    pub fn work_title() { ru: "Название", en: "Title", uk: "Назва", sk: "Názov" }
    pub fn work_title_hint() {
        ru: "Например: экран входа",
        en: "For example: the sign-in screen",
        uk: "Наприклад: екран входу",
        sk: "Napríklad: prihlasovacia obrazovka",
    }
    pub fn work_why() { ru: "Зачем она", en: "What it is for", uk: "Навіщо вона", sk: "Na čo je" }
    pub fn work_done() { ru: "Готово, когда", en: "Done when", uk: "Готово, коли", sk: "Hotovo, keď" }
    pub fn work_goal_locked() {
        ru: "Зачем она и когда готово",
        en: "What it is for and when it is done",
        uk: "Навіщо вона і коли готово",
        sk: "Na čo je a kedy je hotová",
    }
    pub fn goal_is_tasks() {
        ru: "Работа уже идёт: это меняет Диспетчер. Напишите ему в чат.",
        en: "The work is under way: the dispatcher changes this. Tell it in its chat.",
        uk: "Робота вже йде: це змінює Диспетчер. Напишіть йому в чат.",
        sk: "Práca už beží: toto mení dispečer. Napíšte mu do chatu.",
    }
    pub fn work_owns() {
        ru: "Какие папки и файлы правит",
        en: "Which folders and files it changes",
        uk: "Які теки і файли править",
        sk: "Ktoré priečinky a súbory mení",
    }
    pub fn owns_help() {
        ru: "Через запятую. Так задачи не правят одно и то же.",
        en: "Separated by commas. So tasks do not change the same files.",
        uk: "Через кому. Так задачі не правлять одне й те саме.",
        sk: "Oddelené čiarkou. Úlohy tak nemenia to isté.",
    }
    /// Another open work owns the same: «w2 тоже правит scripts/».
    pub fn overlap(work: &str, path: &str) {
        ru: "{work} тоже правит {path}. Две задачи в одной папке мешают друг другу — сузьте до своих файлов.",
        en: "{work} changes {path} too. Two tasks in one folder get in each other's way: narrow it to your own files.",
        uk: "{work} теж править {path}. Дві задачі в одній теці заважають одна одній — звузьте до своїх файлів.",
        sk: "{work} mení aj {path}. Dve úlohy v jednom priečinku si prekážajú: zúžte to na vlastné súbory.",
    }
    pub fn after() { ru: "Начинать после", en: "Start after", uk: "Починати після", sk: "Začať po" }
    pub fn nothing_before() { ru: "Других работ нет", en: "No other works", uk: "Інших робіт немає", sk: "Žiadne iné práce" }
    pub fn drop_work() { ru: "Убрать из плана…", en: "Take off the plan…", uk: "Прибрати з плану…", sk: "Odstrániť z plánu…" }
    pub fn why_drop() {
        ru: "Почему работа больше не нужна?",
        en: "Why is the work no longer needed?",
        uk: "Чому робота більше не потрібна?",
        sk: "Prečo už práca nie je potrebná?",
    }
    pub fn drop_yes() { ru: "Убрать из плана", en: "Take off the plan", uk: "Прибрати з плану", sk: "Odstrániť z plánu" }
    pub fn told_dispatcher() {
        ru: "Диспетчер узнает о вашей правке.",
        en: "The dispatcher hears of your change.",
        uk: "Диспетчер дізнається про вашу правку.",
        sk: "Dispečer sa o vašej úprave dozvie.",
    }
    pub fn open_task() { ru: "Открыть задачу", en: "Open the task", uk: "Відкрити задачу", sk: "Otvoriť úlohu" }
    pub fn answer() { ru: "Ответить", en: "Answer", uk: "Відповісти", sk: "Odpovedať" }
    pub fn you() { ru: "Вы", en: "You", uk: "Ви", sk: "Vy" }
    pub fn dispatcher() { ru: "Диспетчер", en: "Dispatcher", uk: "Диспетчер", sk: "Dispečer" }
    /// A note's author by its session's name.
    pub fn task_named(title: &str) { ru: "Задача «{title}»", en: "Task «{title}»", uk: "Задача «{title}»", sk: "Úloha «{title}»" }
    pub fn task_gone(id: u64) { ru: "Задача {id}", en: "Task {id}", uk: "Задача {id}", sk: "Úloha {id}" }
    // Where a work stands, as its row says it.
    pub fn stand_done() { ru: "Готово", en: "Done", uk: "Готово", sk: "Hotovo" }
    pub fn stand_doing(task: &str) { ru: "Делает {task}", en: "{task} does it", uk: "Робить {task}", sk: "Robí {task}" }
    pub fn stand_waits() { ru: "Ждёт вашего ответа", en: "Waits for your answer", uk: "Чекає вашої відповіді", sk: "Čaká na vašu odpoveď" }
    pub fn stand_rests() { ru: "Стоит, не готово", en: "Stopped, not done", uk: "Стоїть, не готово", sk: "Stojí, nie je hotové" }
    pub fn stand_ready() { ru: "Можно начинать", en: "May start", uk: "Можна починати", sk: "Možno začať" }
    pub fn stand_after(works: &str) { ru: "Начнётся после {works}", en: "Starts after {works}", uk: "Почнеться після {works}", sk: "Začne po {works}" }
    pub fn stand_dropped() { ru: "Убрана из плана", en: "Taken off the plan", uk: "Прибрана з плану", sk: "Odstránená z plánu" }
    pub fn stand_gone() {
        ru: "Задачи больше нет, цель не достигнута — начать снова или снять",
        en: "Its task is gone, its goal not reached — start it again or drop it",
        uk: "Задачі більше немає, мети не досягнуто — почати знову або зняти",
        sk: "Úloha už neexistuje, cieľ nedosiahnutý — začať znova alebo zrušiť",
    }
    // The panel's line of where a work stands, and who does it.
    pub fn line_doing(task: &str) { ru: "Делает задача «{task}».", en: "Task «{task}» does it.", uk: "Робить задача «{task}».", sk: "Robí ju úloha «{task}»." }
    pub fn line_waits(task: &str) {
        ru: "Задача «{task}» ждёт вашего ответа.",
        en: "Task «{task}» waits for your answer.",
        uk: "Задача «{task}» чекає вашої відповіді.",
        sk: "Úloha «{task}» čaká na vašu odpoveď.",
    }
    pub fn line_rests(task: &str) {
        ru: "Задача «{task}» стоит, работа не готова.",
        en: "Task «{task}» has stopped; the work is not done.",
        uk: "Задача «{task}» стоїть, робота не готова.",
        sk: "Úloha «{task}» stojí, práca nie je hotová.",
    }
    pub fn line_done(task: &str) {
        ru: "Готово. Делала задача «{task}».",
        en: "Done. Task «{task}» did it.",
        uk: "Готово. Робила задача «{task}».",
        sk: "Hotovo. Urobila ju úloha «{task}».",
    }
    pub fn line_ready() {
        ru: "Ещё не начата. Можно начинать — задачу поставит Диспетчер.",
        en: "Not started. It may start: the dispatcher sets a task on it.",
        uk: "Ще не почата. Можна починати — задачу поставить Диспетчер.",
        sk: "Ešte nezačatá. Možno začať: úlohu zadá dispečer.",
    }
    pub fn line_after(works: &str) {
        ru: "Ещё не начата. Начнётся после {works} — задачу поставит Диспетчер.",
        en: "Not started. It starts after {works}: the dispatcher sets a task on it.",
        uk: "Ще не почата. Почнеться після {works} — задачу поставить Диспетчер.",
        sk: "Ešte nezačatá. Začne po {works}: úlohu zadá dispečer.",
    }
    // What the user must fix before a write, and what the service said.
    pub fn name_the_work() { ru: "Назовите работу.", en: "Give the work a title.", uk: "Назвіть роботу.", sk: "Pomenujte prácu." }
    pub fn say_why() { ru: "Скажите, почему.", en: "Say why.", uk: "Скажіть, чому.", sk: "Povedzte prečo." }
    pub fn not_saved(why: &str) { ru: "Не сохранено: {why}", en: "Not saved: {why}", uk: "Не збережено: {why}", sk: "Neuložené: {why}" }
    pub fn not_read(why: &str) {
        ru: "Доска не прочитана: {why}",
        en: "The board was not read: {why}",
        uk: "Дошку не прочитано: {why}",
        sk: "Tabuľa sa neprečítala: {why}",
    }
    pub fn reading() { ru: "Читаю доску…", en: "Reading the board…", uk: "Читаю дошку…", sk: "Čítam tabuľu…" }
    /// The service is older than the window and knows no boards.
    pub fn old_service() {
        ru: "Служба помощника старше окна и не знает доски: перезапустите её",
        en: "The assistant's service is older than the window and knows no boards: restart it",
        uk: "Служба помічника старша за вікно і не знає дошки: перезапустіть її",
        sk: "Služba asistenta je staršia ako okno a tabule nepozná: reštartujte ju",
    }
}

/// «w2 и w3», «w2, w3 и w4».
pub fn works(ids: &[String]) -> String {
    match ids {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{}{}{last}", rest.join(", "), and()),
    }
}

#[cfg(test)]
mod tests {
    use nova_words::lang::{with, Lang};

    #[test]
    fn works_are_listed_as_a_person_says_them() {
        let ids = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        with(Lang::Ru, || {
            assert_eq!(super::works(&ids(&["w2"])), "w2");
            assert_eq!(super::works(&ids(&["w2", "w3", "w4"])), "w2, w3 и w4");
            assert_eq!(super::stand_after(&super::works(&ids(&["w2", "w3"]))), "Начнётся после w2 и w3");
        });
        with(Lang::En, || assert_eq!(super::done_of(1, 5), "1 of 5 done"));
    }
}
