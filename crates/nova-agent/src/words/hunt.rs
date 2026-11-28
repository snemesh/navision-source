// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the background bug hunt is told: its task, the triage of what it
//! found, and the issues already known. Its model reads these and answers
//! in their language.

nova_words::phrases! {
    /// The built-in task «bugs»: one round of the hunt.
    pub fn bugs() {
        ru: "Ты — фоновый охотник за багами NovaOS. Ты только читаешь: ничего не правь, кроме двух своих файлов ниже, \
             не запускай sudo, не перезапускай службы и не трогай работающий рабочий стол.\n\
             1. Прочти ~/.local/state/nova/bugs/visited.md (что уже обойдено; нет файла — начни с нуля) и выбери ОДНУ область: \
             сначала то, что менялось в git с прошлого обхода (git log --since по дате в visited.md), потом новые ошибки в \
             journalctl --user -p warning --since \"2 hours ago\", потом крейт, где ты дольше всего не был.\n\
             2. Внимательно прочти код этой области и ищи настоящие баги: паники и unwrap на данных снаружи, гонки, утечки, \
             неверные пределы, забытые ветки, ошибки, которые теряются, расхождение с документацией в docs/. Не стиль и не вкусовщину.\n\
             3. Каждую находку допиши в конец ~/.local/state/nova/bugs/findings.md блоком: «## <файл>:<строка> — <в одной фразе>», \
             затем что не так, как это проявится и насколько ты уверен (высоко / средне / низко). Сначала проверь, что такой \
             находки нет ни в файле, ни среди известных issue (их список — в конце задания). Нет находок — ничего не пиши.\n\
             4. Допиши в visited.md строку «<дата и время> <область> <сколько находок>».\n\
             Ответь одной строкой: какую область обошёл и сколько нашёл.",
        en: "You are the background bug hunter of NovaOS. You only read: change nothing but your two files below, \
             do not run sudo, do not restart services and do not touch the running desktop.\n\
             1. Read ~/.local/state/nova/bugs/visited.md (what was already covered; no file: start from scratch) and choose ONE area: \
             first what changed in git since the last round (git log --since the date in visited.md), then new errors in \
             journalctl --user -p warning --since \"2 hours ago\", then the crate you have not visited longest.\n\
             2. Read the code of that area closely and look for real bugs: panics and unwrap on outside data, races, leaks, \
             wrong bounds, forgotten branches, errors that get lost, differences from the documentation in docs/. Not style or taste.\n\
             3. Append each finding to the end of ~/.local/state/nova/bugs/findings.md as a block: «## <file>:<line> — <in one sentence>», \
             then what is wrong, how it will show and how sure you are (high / medium / low). First check that the finding \
             is neither in the file nor among the known issues (their list is at the end of this task). No findings: write nothing.\n\
             4. Append a line to visited.md: «<date and time> <area> <how many findings>».\n\
             Answer in one line: which area you covered and how much you found.",
        uk: "Ти — фоновий мисливець за багами NovaOS. Ти лише читаєш: нічого не змінюй, крім двох своїх файлів нижче, \
             не запускай sudo, не перезапускай служби й не чіпай робочий стіл, що працює.\n\
             1. Прочитай ~/.local/state/nova/bugs/visited.md (що вже обійдено; немає файлу — почни з нуля) і вибери ОДНУ область: \
             спершу те, що змінювалося в git від минулого обходу (git log --since за датою у visited.md), потім нові помилки в \
             journalctl --user -p warning --since \"2 hours ago\", потім крейт, де ти найдовше не був.\n\
             2. Уважно прочитай код цієї області й шукай справжні баги: паніки та unwrap на даних ззовні, гонки, витоки, \
             хибні межі, забуті гілки, помилки, що губляться, розбіжності з документацією в docs/. Не стиль і не смаковщину.\n\
             3. Кожну знахідку допиши в кінець ~/.local/state/nova/bugs/findings.md блоком: «## <файл>:<рядок> — <однією фразою>», \
             далі що не так, як це проявиться і наскільки ти впевнений (високо / середньо / низько). Спершу перевір, що такої \
             знахідки немає ні у файлі, ні серед відомих issue (їхній список — наприкінці завдання). Немає знахідок — нічого не пиши.\n\
             4. Допиши у visited.md рядок «<дата й час> <область> <скільки знахідок>».\n\
             Відповідай одним рядком: яку область обійшов і скільки знайшов.",
        sk: "Si lovec chýb NovaOS na pozadí. Iba čítaš: nič nemeň okrem svojich dvoch súborov nižšie, \
             nespúšťaj sudo, nereštartuj služby a nesiahaj na bežiacu pracovnú plochu.\n\
             1. Prečítaj ~/.local/state/nova/bugs/visited.md (čo už bolo prejdené; bez súboru začni od nuly) a vyber JEDNU oblasť: \
             najprv to, čo sa v git zmenilo od poslednej obchôdzky (git log --since podľa dátumu vo visited.md), potom nové chyby v \
             journalctl --user -p warning --since \"2 hours ago\", potom crate, v ktorom si nebol najdlhšie.\n\
             2. Pozorne prečítaj kód tejto oblasti a hľadaj skutočné chyby: paniky a unwrap na dátach zvonku, súbehy, úniky, \
             nesprávne hranice, zabudnuté vetvy, chyby, ktoré sa strácajú, rozpory s dokumentáciou v docs/. Nie štýl ani vkus.\n\
             3. Každý nález pripíš na koniec ~/.local/state/nova/bugs/findings.md ako blok: «## <súbor>:<riadok> — <jednou vetou>», \
             potom čo je zle, ako sa to prejaví a ako si si istý (vysoko / stredne / nízko). Najprv over, že taký \
             nález nie je ani v súbore, ani medzi známymi issue (ich zoznam je na konci zadania). Bez nálezov nepíš nič.\n\
             4. Pripíš do visited.md riadok «<dátum a čas> <oblasť> <koľko nálezov>».\n\
             Odpovedz jedným riadkom: akú oblasť si prešiel a koľko si našiel.",
    }
    /// The built-in task «triage»: the hunt's findings turned into issues.
    pub fn triage() {
        ru: "Разбери находки фонового охотника за багами NovaOS в ~/.local/state/nova/bugs/findings.md. \
             Для каждой ещё не разобранной (без пометки «Разобрано») проверь по коду, настоящая ли это ошибка. Настоящую заведи \
             issue в репозитории NovaOS через gh (сначала поищи, нет ли такой: gh issue list --search), с файлом, строкой, \
             симптомом и как воспроизвести; ненастоящую не заводи. Под каждой находкой допиши «Разобрано: issue #N» или \
             «Разобрано: не баг — <почему>». Код не правь. Ответь коротко: сколько разобрал, какие issue завёл.",
        en: "Triage the findings of the NovaOS background bug hunter in ~/.local/state/nova/bugs/findings.md. \
             For each one not triaged yet (no «Triaged» mark) check in the code whether it is a real bug. File a real one as an \
             issue in the NovaOS repository with gh (first search whether it is there: gh issue list --search), with the file, line, \
             symptom and how to reproduce it; do not file one that is not real. Under each finding append «Triaged: issue #N» or \
             «Triaged: not a bug — <why>». Do not change code. Answer briefly: how many you triaged and which issues you filed.",
        uk: "Розбери знахідки фонового мисливця за багами NovaOS у ~/.local/state/nova/bugs/findings.md. \
             Для кожної ще не розібраної (без позначки «Розібрано») перевір за кодом, чи справжня це помилка. Справжню заведи \
             issue в репозиторії NovaOS через gh (спершу пошукай, чи немає такої: gh issue list --search), з файлом, рядком, \
             симптомом і як відтворити; несправжню не заводь. Під кожною знахідкою допиши «Розібрано: issue #N» або \
             «Розібрано: не баг — <чому>». Код не змінюй. Відповідай коротко: скільки розібрав, які issue завів.",
        sk: "Roztrieď nálezy lovca chýb NovaOS na pozadí v ~/.local/state/nova/bugs/findings.md. \
             Pri každom ešte neroztriedenom (bez značky «Roztriedené») over podľa kódu, či ide o skutočnú chybu. Skutočnú založ \
             ako issue v repozitári NovaOS cez gh (najprv pohľadaj, či tam už nie je: gh issue list --search), so súborom, riadkom, \
             príznakom a postupom, ako ju zopakovať; neskutočnú nezakladaj. Pod každý nález pripíš «Roztriedené: issue #N» alebo \
             «Roztriedené: nie je chyba — <prečo>». Kód nemeň. Odpovedz stručne: koľko si roztriedil a aké issue si založil.",
    }
    /// A run of a hunt, when the folder's repository has no issues.
    pub fn no_issues() {
        ru: "\n\nВ репозитории этой папки нет ни открытых, ни недавно закрытых issue.",
        en: "\n\nThe repository of this folder has no open or recently closed issues.",
        uk: "\n\nУ репозиторії цієї теки немає ні відкритих, ні нещодавно закритих issue.",
        sk: "\n\nRepozitár tohto priečinka nemá otvorené ani nedávno zatvorené issue.",
    }
    /// …and when the list could not be had.
    pub fn no_list(why: &str) {
        ru: "\n\nСписок уже известных issue получить не удалось ({why}). Прежде чем назвать находку новым багом, \
             сверься сам, если можешь: gh issue list --state all --search \"<слова о баге>\".",
        en: "\n\nThe list of known issues could not be had ({why}). Before calling a finding a new bug, \
             check yourself if you can: gh issue list --state all --search \"<words about the bug>\".",
        uk: "\n\nСписок уже відомих issue отримати не вдалося ({why}). Перш ніж назвати знахідку новим багом, \
             звір сам, якщо можеш: gh issue list --state all --search \"<слова про баг>\".",
        sk: "\n\nZoznam známych issue sa nepodarilo získať ({why}). Skôr než nález nazveš novou chybou, \
             over si to sám, ak môžeš: gh issue list --state all --search \"<slová o chybe>\".",
    }
    /// The rule that comes before the list of known issues.
    pub fn known_rule() {
        ru: "\n\nУже известные баги — issue репозитория этой папки (номер и заголовок). Прежде чем назвать находку новым \
             багом, сверься с этим списком. Если находка — то же, что открытый issue, не выдавай её за новую: напиши \
             «уже есть: #N» и только то, что ты узнал о ней нового. Если баг закрытого (исправленного) issue снова \
             воспроизводится, это регрессия: «регрессия #N». Новым называй только то, чего в списке нет.",
        en: "\n\nThe bugs known already are the issues of this folder's repository (number and title). Before calling a finding \
             a new bug, check it against this list. If a finding is the same as an open issue, do not present it as new: write \
             «already there: #N» and only what you learned about it that is new. If the bug of a closed (fixed) issue \
             comes back, it is a regression: «regression #N». Call new only what is not on the list.",
        uk: "\n\nУже відомі баги — issue репозиторію цієї теки (номер і заголовок). Перш ніж назвати знахідку новим \
             багом, звір її з цим списком. Якщо знахідка — те саме, що відкритий issue, не видавай її за нову: напиши \
             «уже є: #N» і лише те, що ти дізнався про неї нового. Якщо баг закритого (виправленого) issue знову \
             відтворюється, це регресія: «регресія #N». Новим називай лише те, чого в списку немає.",
        sk: "\n\nUž známe chyby sú issue repozitára tohto priečinka (číslo a názov). Skôr než nález nazveš novou \
             chybou, porovnaj ho s týmto zoznamom. Ak je nález to isté ako otvorené issue, nevydávaj ho za nový: napíš \
             «už je: #N» a len to, čo si sa o ňom dozvedel nové. Ak sa chyba zatvoreného (opraveného) issue znova \
             objaví, je to regresia: «regresia #N». Novým nazývaj len to, čo v zozname nie je.",
    }
    pub fn open_ones() { ru: "\nОткрытые:", en: "\nOpen:", uk: "\nВідкриті:", sk: "\nOtvorené:" }
    pub fn closed_ones() {
        ru: "\nЗакрыты недавно (исправлены):",
        en: "\nClosed lately (fixed):",
        uk: "\nЗакриті нещодавно (виправлені):",
        sk: "\nNedávno zatvorené (opravené):",
    }
    pub fn gh_no_list() {
        ru: "gh не перечислил issue: папка не репозиторий GitHub или нет входа",
        en: "gh did not list the issues: the folder is not a GitHub repository or there is no sign-in",
        uk: "gh не перелічив issue: тека не репозиторій GitHub або немає входу",
        sk: "gh nevypísal issue: priečinok nie je repozitár GitHub alebo chýba prihlásenie",
    }
    pub fn gh_missing() { ru: "gh не установлен", en: "gh is not installed", uk: "gh не встановлено", sk: "gh nie je nainštalovaný" }
    pub fn gh_failed(why: &str) { ru: "gh не запустился: {why}", en: "gh did not start: {why}", uk: "gh не запустився: {why}", sk: "gh sa nespustil: {why}" }
    pub fn gh_silent(secs: u64) {
        ru: "GitHub не ответил за {secs} с",
        en: "GitHub did not answer in {secs} s",
        uk: "GitHub не відповів за {secs} с",
        sk: "GitHub neodpovedal za {secs} s",
    }
    pub fn github_off() {
        ru: "GitHub для агентов выключен",
        en: "GitHub for agents is off",
        uk: "GitHub для агентів вимкнено",
        sk: "GitHub pre agentov je vypnutý",
    }
    pub fn no_token() {
        ru: "токена GitHub для агентов нет в связке ключей",
        en: "the keyring has no GitHub token for agents",
        uk: "токена GitHub для агентів немає у в'язці ключів",
        sk: "kľúčenka nemá token GitHub pre agentov",
    }
    pub fn no_name() { ru: "у дела нет имени", en: "the routine has no name", uk: "у справи немає назви", sk: "rutina nemá názov" }
    pub fn no_task() {
        ru: "дело без задания: что ему делать?",
        en: "the routine has no task: what should it do?",
        uk: "справа без завдання: що їй робити?",
        sk: "rutina nemá zadanie: čo má robiť?",
    }
    pub fn a_minute() {
        ru: "интервал — хотя бы минута",
        en: "the interval is at least a minute",
        uk: "інтервал — хоча б хвилина",
        sk: "interval musí byť aspoň minúta",
    }
}
