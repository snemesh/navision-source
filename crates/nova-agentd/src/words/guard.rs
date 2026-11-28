// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Охрана»'s words: what each rule found and what to do about it, and
//! what goes wrong asking the reviewer.

use nova_words::lang::Text;

// Code written into a file.

pub const WORKFLOW_INPUT: Text = Text {
    ru: "Ввод из GitHub попадает в команду workflow",
    en: "Input from GitHub goes into a workflow command",
    uk: "Ввід із GitHub потрапляє в команду workflow",
    sk: "Vstup z GitHubu sa dostáva do príkazu workflow",
};
pub const WORKFLOW_INPUT_WHY: Text = Text {
    ru: "Заголовок или текст issue, PR или коммита подставляется в команду: его автор выполнит свой код в CI. Передайте его через env: и кавычки.",
    en: "The title or text of an issue, PR or commit goes into a command: its author runs their own code in CI. Pass it through env: and quotes.",
    uk: "Заголовок або текст issue, PR чи коміту підставляється в команду: його автор виконає свій код у CI. Передайте його через env: і лапки.",
    sk: "Názov alebo text issue, PR či commitu sa vkladá do príkazu: jeho autor spustí v CI vlastný kód. Odovzdajte ho cez env: a úvodzovky.",
};
pub const EVAL: Text = Text {
    ru: "eval() исполняет строку как код",
    en: "eval() runs a string as code",
    uk: "eval() виконує рядок як код",
    sk: "eval() spúšťa reťazec ako kód",
};
pub const EVAL_WEB_WHY: Text = Text {
    ru: "Если в строку попадает чужой ввод, он исполнится. Обычно хватает JSON.parse или таблицы значений.",
    en: "If someone else's input gets into the string, it runs. JSON.parse or a table of values is usually enough.",
    uk: "Якщо в рядок потрапить чужий ввід, він виконається. Зазвичай досить JSON.parse або таблиці значень.",
    sk: "Ak sa do reťazca dostane cudzí vstup, spustí sa. Zvyčajne stačí JSON.parse alebo tabuľka hodnôt.",
};
pub const EVAL_PYTHON_WHY: Text = Text {
    ru: "Если в строку попадает чужой ввод, он исполнится. Для данных — json или ast.literal_eval.",
    en: "If someone else's input gets into the string, it runs. For data, use json or ast.literal_eval.",
    uk: "Якщо в рядок потрапить чужий ввід, він виконається. Для даних — json або ast.literal_eval.",
    sk: "Ak sa do reťazca dostane cudzí vstup, spustí sa. Na dáta použite json alebo ast.literal_eval.",
};
pub const NEW_FUNCTION: Text = Text {
    ru: "new Function() собирает код из строки",
    en: "new Function() builds code from a string",
    uk: "new Function() збирає код із рядка",
    sk: "new Function() skladá kód z reťazca",
};
pub const NEW_FUNCTION_WHY: Text = Text {
    ru: "Это тот же eval: чужой ввод в строке исполнится.",
    en: "It is eval all the same: someone else's input in the string runs.",
    uk: "Це той самий eval: чужий ввід у рядку виконається.",
    sk: "Je to to isté ako eval: cudzí vstup v reťazci sa spustí.",
};
pub const SHELL_STRING: Text = Text {
    ru: "Команда оболочки из строки",
    en: "A shell command from a string",
    uk: "Команда оболонки з рядка",
    sk: "Príkaz shellu z reťazca",
};
pub const EXEC_WEB_WHY: Text = Text {
    ru: "exec отдаёт строку оболочке: кавычки и ; в чужом вводе запустят свою команду. Надёжнее execFile или spawn с массивом аргументов.",
    en: "exec hands the string to the shell: quotes and ; in someone else's input run a command of their own. execFile or spawn with an array of arguments is \
         safer.",
    uk: "exec передає рядок оболонці: лапки та ; у чужому вводі запустять свою команду. Надійніше execFile або spawn з масивом аргументів.",
    sk: "exec odovzdá reťazec shellu: úvodzovky a ; v cudzom vstupe spustia vlastný príkaz. Bezpečnejšie je execFile alebo spawn s poľom argumentov.",
};
pub const SHELL_PYTHON_WHY: Text = Text {
    ru: "Строка уходит оболочке: кавычки и ; в чужом вводе запустят свою команду. Надёжнее subprocess.run со списком аргументов.",
    en: "The string goes to the shell: quotes and ; in someone else's input run a command of their own. subprocess.run with a list of arguments is safer.",
    uk: "Рядок іде оболонці: лапки та ; у чужому вводі запустять свою команду. Надійніше subprocess.run зі списком аргументів.",
    sk: "Reťazec ide shellu: úvodzovky a ; v cudzom vstupe spustia vlastný príkaz. Bezpečnejšie je subprocess.run so zoznamom argumentov.",
};
pub const SHELL_GO_WHY: Text = Text {
    ru: "Строка уходит оболочке: чужой ввод в ней запустит свою команду. Передайте программу и аргументы отдельно.",
    en: "The string goes to the shell: someone else's input in it runs a command of their own. Pass the program and its arguments apart.",
    uk: "Рядок іде оболонці: чужий ввід у ньому запустить свою команду. Передайте програму й аргументи окремо.",
    sk: "Reťazec ide shellu: cudzí vstup v ňom spustí vlastný príkaz. Program a argumenty odovzdajte oddelene.",
};
pub const HTML: Text = Text {
    ru: "HTML собирается из строк",
    en: "HTML is built from strings",
    uk: "HTML збирається з рядків",
    sk: "HTML sa skladá z reťazcov",
};
pub const HTML_WHY: Text = Text {
    ru: "Чужой текст в HTML — это XSS. Ставьте textContent или санитайзер (DOMPurify).",
    en: "Someone else's text in HTML is XSS. Use textContent or a sanitizer (DOMPurify).",
    uk: "Чужий текст у HTML — це XSS. Використовуйте textContent або санітайзер (DOMPurify).",
    sk: "Cudzí text v HTML je XSS. Použite textContent alebo sanitizér (DOMPurify).",
};
pub const PICKLE: Text = Text { ru: "Распаковка pickle", en: "Unpickling", uk: "Розпакування pickle", sk: "Rozbaľovanie pickle" };
pub const PICKLE_WHY: Text = Text {
    ru: "pickle исполняет код из данных: распаковывать можно только своё. Для чужих данных — JSON.",
    en: "pickle runs code from the data: unpickle only your own. For anyone else's data, use JSON.",
    uk: "pickle виконує код із даних: розпаковувати можна лише своє. Для чужих даних — JSON.",
    sk: "pickle spúšťa kód z dát: rozbaľovať možno len vlastné. Na cudzie dáta použite JSON.",
};
pub const YAML: Text = Text {
    ru: "yaml.load без безопасного загрузчика",
    en: "yaml.load without a safe loader",
    uk: "yaml.load без безпечного завантажувача",
    sk: "yaml.load bez bezpečného načítavača",
};
pub const YAML_WHY: Text = Text {
    ru: "yaml.load создаёт любые объекты Python из файла. Нужен yaml.safe_load.",
    en: "yaml.load makes any Python objects the file asks for. Use yaml.safe_load.",
    uk: "yaml.load створює будь-які об'єкти Python із файлу. Потрібен yaml.safe_load.",
    sk: "yaml.load vytvorí zo súboru ľubovoľné objekty Pythonu. Treba yaml.safe_load.",
};
pub const TORCH: Text = Text {
    ru: "torch.load без weights_only",
    en: "torch.load without weights_only",
    uk: "torch.load без weights_only",
    sk: "torch.load bez weights_only",
};
pub const TORCH_WHY: Text = Text {
    ru: "torch.load распаковывает pickle: модель из сети исполнит свой код. Добавьте weights_only=True.",
    en: "torch.load unpickles: a model from the internet runs its own code. Add weights_only=True.",
    uk: "torch.load розпаковує pickle: модель із мережі виконає свій код. Додайте weights_only=True.",
    sk: "torch.load rozbaľuje pickle: model zo siete spustí vlastný kód. Pridajte weights_only=True.",
};
pub const TLS_OFF: Text = Text {
    ru: "Проверка сертификатов TLS выключена",
    en: "TLS certificate checks are off",
    uk: "Перевірку сертифікатів TLS вимкнено",
    sk: "Kontrola certifikátov TLS je vypnutá",
};
pub const TLS_OFF_WHY: Text = Text {
    ru: "Без проверки сертификата любой посередине читает и подменяет трафик. Для своего сервера лучше добавить его сертификат в доверенные.",
    en: "Without a certificate check, anyone in between reads and alters the traffic. For your own server, add its certificate to the trusted ones instead.",
    uk: "Без перевірки сертифіката будь-хто посередині читає й підміняє трафік. Для свого сервера краще додати його сертифікат до довірених.",
    sk: "Bez kontroly certifikátu ktokoľvek uprostred číta a podvrhuje prevádzku. Pre vlastný server radšej pridajte jeho certifikát medzi dôveryhodné.",
};

// Commands.

pub const SELINUX_OFF: Text = Text { ru: "SELinux выключается", en: "SELinux is being turned off", uk: "SELinux вимикається", sk: "SELinux sa vypína" };
pub const APPARMOR_OFF: Text = Text { ru: "AppArmor выключается", en: "AppArmor is being turned off", uk: "AppArmor вимикається", sk: "AppArmor sa vypína" };
pub const FIREWALL_OFF: Text = Text {
    ru: "Межсетевой экран выключается",
    en: "The firewall is being turned off",
    uk: "Брандмауер вимикається",
    sk: "Firewall sa vypína",
};
pub const AUDIT_OFF: Text = Text {
    ru: "Аудит или защита от перебора выключается",
    en: "Auditing or brute-force protection is being turned off",
    uk: "Аудит або захист від перебору вимикається",
    sk: "Audit alebo ochrana pred hádaním hesiel sa vypína",
};
pub const ASLR_OFF: Text = Text { ru: "ASLR выключается", en: "ASLR is being turned off", uk: "ASLR вимикається", sk: "ASLR sa vypína" };
pub const TLS_TURNED_OFF: Text = Text {
    ru: "Проверка сертификатов TLS выключается",
    en: "TLS certificate checks are being turned off",
    uk: "Перевірка сертифікатів TLS вимикається",
    sk: "Kontrola certifikátov TLS sa vypína",
};
pub const SUDOERS: Text = Text {
    ru: "sudo без пароля вписывается вручную",
    en: "Passwordless sudo is being written in by hand",
    uk: "sudo без пароля вписується вручну",
    sk: "sudo bez hesla sa zapisuje ručne",
};
pub const WORLD_WRITABLE: Text = Text {
    ru: "Системная папка открывается на запись всем",
    en: "A system folder is being made writable by everyone",
    uk: "Системна тека відкривається на запис усім",
    sk: "Systémový priečinok sa otvára na zápis všetkým",
};
pub const MKFS: Text = Text { ru: "Диск форматируется", en: "A disk is being formatted", uk: "Диск форматується", sk: "Disk sa formátuje" };
pub const DD: Text = Text { ru: "Поверх диска пишется dd", en: "dd writes over a disk", uk: "dd пише поверх диска", sk: "dd zapisuje cez disk" };
pub const WIPEFS: Text = Text {
    ru: "С диска стираются подписи",
    en: "A disk's signatures are being wiped",
    uk: "З диска стираються підписи",
    sk: "Z disku sa mažú podpisy",
};
pub const PIPE_WHY: Text = Text {
    ru: "Скрипт из сети исполняется не глядя: что в нём, видно только после запуска, а сервер может отдать другое. Скачать в файл, прочитать и только потом \
         запустить — надёжнее.",
    en: "A script from the internet runs unseen: what is in it shows only once it runs, and the server may send something else. \
         Downloading it to a file, reading it and only then running it is safer.",
    uk: "Скрипт із мережі виконується наосліп: що в ньому, видно лише після запуску, а сервер може віддати інше. \
         Завантажити у файл, прочитати й лише потім запустити — надійніше.",
    sk: "Skript zo siete sa spúšťa naslepo: čo v ňom je, vidno až po spustení a server môže poslať niečo iné. \
         Bezpečnejšie je stiahnuť ho do súboru, prečítať a až potom spustiť.",
};
pub const REMOVE_WHY: Text = Text {
    ru: "Удаляется папка вне папок агента и проекта. Проверьте, что это то, что нужно: из корзины её не вернуть.",
    en: "A folder outside the agent's and the project's folders is being deleted. Check that it is the one meant: it cannot come back from the Trash.",
    uk: "Видаляється тека поза теками агента і проєкту. Перевірте, що це саме те, що треба: із кошика її не повернути.",
    sk: "Maže sa priečinok mimo priečinkov agenta a projektu. Skontrolujte, či je to ten správny: z koša sa nedá vrátiť.",
};
pub const SWITCH_WHY: Text = Text {
    ru: "Защита системы выключается. Агенту это могло понадобиться для дела, но включить её обратно он может забыть.",
    en: "A protection of the system is being turned off. The agent may have needed it for the job, but it may forget to turn it back on.",
    uk: "Захист системи вимикається. Агентові це могло знадобитися для справи, але ввімкнути його назад він може забути.",
    sk: "Ochrana systému sa vypína. Agent to mohol potrebovať na prácu, ale môže ju zabudnúť znova zapnúť.",
};
pub const WIPE_WHY: Text = Text {
    ru: "Всё на диске пропадёт без возврата. Проверьте, тот ли это диск.",
    en: "Everything on the disk is lost for good. Check that it is the right disk.",
    uk: "Усе на диску зникне безповоротно. Перевірте, чи це той диск.",
    sk: "Všetko na disku sa nenávratne stratí. Skontrolujte, či je to ten správny disk.",
};

// Secrets.

pub const AWS_KEY: Text = Text { ru: "Ключ AWS", en: "AWS key", uk: "Ключ AWS", sk: "Kľúč AWS" };
pub const GITHUB_TOKEN: Text = Text { ru: "Токен GitHub", en: "GitHub token", uk: "Токен GitHub", sk: "Token GitHub" };
pub const GITLAB_TOKEN: Text = Text { ru: "Токен GitLab", en: "GitLab token", uk: "Токен GitLab", sk: "Token GitLab" };
pub const SLACK_TOKEN: Text = Text { ru: "Токен Slack", en: "Slack token", uk: "Токен Slack", sk: "Token Slack" };
pub const PRIVATE_KEY: Text = Text { ru: "Закрытый ключ", en: "Private key", uk: "Закритий ключ", sk: "Súkromný kľúč" };
pub const ANTHROPIC_KEY: Text = Text { ru: "Ключ API Anthropic", en: "Anthropic API key", uk: "Ключ API Anthropic", sk: "Kľúč API Anthropic" };
pub const OPENAI_KEY: Text = Text { ru: "Ключ API OpenAI", en: "OpenAI API key", uk: "Ключ API OpenAI", sk: "Kľúč API OpenAI" };
pub const STRIPE_KEY: Text = Text { ru: "Ключ Stripe", en: "Stripe key", uk: "Ключ Stripe", sk: "Kľúč Stripe" };
pub const GOOGLE_KEY: Text = Text { ru: "Ключ API Google", en: "Google API key", uk: "Ключ API Google", sk: "Kľúč API Google" };
pub const LIKE_A_SECRET: Text = Text {
    ru: "Похоже на пароль или ключ",
    en: "Looks like a password or a key",
    uk: "Схоже на пароль або ключ",
    sk: "Vyzerá ako heslo alebo kľúč",
};
pub const SECRET_IN_FILE_WHY: Text = Text {
    ru: "Секрет в файле попадёт в git и в журнал агента. Вынесите его в переменную окружения или хранилище ключей; если он уже ушёл в коммит или в сеть — \
         смените его.",
    en: "A secret in a file ends up in git and in the agent's log. Move it to an environment variable or a keyring; \
         if it already went out in a commit or over the network, change it.",
    uk: "Секрет у файлі потрапить у git і в журнал агента. Винесіть його в змінну середовища або сховище ключів; \
         якщо він уже пішов у коміт чи в мережу — змініть його.",
    sk: "Tajomstvo v súbore sa dostane do gitu a do denníka agenta. Presuňte ho do premennej prostredia alebo do úložiska kľúčov; \
         ak už odišlo v commite alebo do siete, zmeňte ho.",
};
pub const SECRET_IN_COMMAND_WHY: Text = Text {
    ru: "Секрет в команде виден в списке процессов, в истории и в журнале агента, а команда могла записать его в файл. Проверьте, куда он ушёл.",
    en: "A secret in a command shows in the list of processes, the history and the agent's log, and the command may have written it to a file. Check where it \
         went.",
    uk: "Секрет у команді видно в списку процесів, в історії та в журналі агента, а команда могла записати його у файл. Перевірте, куди він пішов.",
    sk: "Tajomstvo v príkaze je vidieť v zozname procesov, v histórii aj v denníku agenta a príkaz ho mohol zapísať do súboru. Skontrolujte, kam sa dostalo.",
};

// The trusted base.

pub const TCB_EDIT: Text = Text {
    ru: "Правка доверенной базы",
    en: "A change to the trusted base",
    uk: "Правка довіреної бази",
    sk: "Zmena dôveryhodnej základne",
};
pub const TCB_EDIT_WHY: Text = Text {
    ru: "Этот файл — доверенная база (scripts/tcb-paths): он видит пароли и клавиши или работает от root. Изменение должно пройти ревью, а PR — сказать о нём \
         (scripts/check-tcb).",
    en: "This file is in the trusted base (scripts/tcb-paths): it sees passwords and keys pressed, or runs as root. \
         The change must be reviewed, and its PR must say so (scripts/check-tcb).",
    uk: "Цей файл — довірена база (scripts/tcb-paths): він бачить паролі й клавіші або працює від root. \
         Зміна має пройти рев'ю, а PR — сказати про неї (scripts/check-tcb).",
    sk: "Tento súbor patrí do dôveryhodnej základne (scripts/tcb-paths): vidí heslá a stlačené klávesy alebo beží ako root. \
         Zmena musí prejsť revíziou a jej PR to musí povedať (scripts/check-tcb).",
};

nova_words::phrases! {
    pub fn piped() {
        ru: "Скрипт из сети запускается без проверки",
        en: "A script from the internet runs unchecked",
        uk: "Скрипт із мережі запускається без перевірки",
        sk: "Skript zo siete sa spúšťa bez kontroly",
    }
    pub fn removes(path: &str) { ru: "Удаляется {path}", en: "Deleting {path}", uk: "Видаляється {path}", sk: "Maže sa {path}" }
    /// A secret (its name) in a command.
    pub fn in_command(name: &str) { ru: "{name} в команде", en: "{name} in a command", uk: "{name} у команді", sk: "{name} v príkaze" }
    pub fn in_file(name: &str) { ru: "{name} в файле", en: "{name} in a file", uk: "{name} у файлі", sk: "{name} v súbore" }

    // Asking the reviewer.
    pub fn no_agent(label: &str) {
        ru: "агента {label} нет в этой сборке",
        en: "this build has no {label} agent",
        uk: "агента {label} немає в цій збірці",
        sk: "agent {label} v tejto zostave nie je",
    }
    pub fn not_installed(label: &str) {
        ru: "{label} не установлен",
        en: "{label} is not installed",
        uk: "{label} не встановлено",
        sk: "{label} nie je nainštalovaný",
    }
    pub fn asks_no_one_question(label: &str) {
        ru: "{label} не умеет отвечать на один вопрос; выберите для «Охраны» Claude",
        en: "{label} cannot answer a single question; choose Claude for Guard",
        uk: "{label} не вміє відповідати на одне запитання; виберіть для «Охорони» Claude",
        sk: "{label} nevie odpovedať na jednu otázku; pre Stráž vyberte Claude",
    }
    pub fn did_not_start(label: &str, err: &dyn std::fmt::Display) {
        ru: "{label} не запустился: {err}",
        en: "{label} did not start: {err}",
        uk: "{label} не запустився: {err}",
        sk: "{label} sa nespustil: {err}",
    }
    pub fn answered_error(label: &str, why: &str) {
        ru: "{label} ответил ошибкой: {why}",
        en: "{label} answered with an error: {why}",
        uk: "{label} відповів помилкою: {why}",
        sk: "{label} odpovedal chybou: {why}",
    }
    pub fn not_json(answer: &str) {
        ru: "рецензент ответил не JSON: {answer}",
        en: "the reviewer did not answer in JSON: {answer}",
        uk: "рецензент відповів не JSON: {answer}",
        sk: "recenzent neodpovedal v JSON: {answer}",
    }
    pub fn unreadable(err: &dyn std::fmt::Display) {
        ru: "ответ рецензента не читается: {err}",
        en: "the reviewer's answer does not read: {err}",
        uk: "відповідь рецензента не читається: {err}",
        sk: "odpoveď recenzenta sa nedá prečítať: {err}",
    }
}
